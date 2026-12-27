//! Event-driven AppKit + Metal backdrop backend for macOS (`arm64` and Intel
//! `x86_64`).
//!
//! Installs a dedicated `NSView` + `CAMetalLayer` below GPUI's `CAMetalLayer`
//! (`NSWindowBelow`), sets GPUI's layer to non-opaque once our backdrop has
//! rendered, and only redraws on wallpaper change or window resize (zero 120
//! FPS spin loop, ~0% idle CPU/GPU).

#[macro_use]
pub(crate) mod objc;
mod metal;
mod snow;
mod view;

use std::{
   ffi::c_void,
   ptr,
   sync::{
      Arc,
      Condvar,
      Mutex,
      OnceLock,
      PoisonError,
   },
   time::{
      Duration,
      Instant,
   },
};

use anyhow::Result;
use phencord_common::BackdropConfig;
pub(crate) use snow::{
   is_discord_in_front,
   prefers_less_motion,
};

use self::{
   metal::{
      MetalContext,
      draw_once,
      init_metal,
      upload_texture,
   },
   objc::{
      _dispatch_main_q,
      AutoreleasePool,
      OwnedId,
      dispatch_sync_f,
   },
   view::{
      WindowProbe,
      sync_backdrop_view_on_main,
   },
};
use crate::{
   Placement,
   host_window,
   picture::DecodedImage,
   wallpaper::Wallpaper,
};

struct SharedJob {
   wallpaper:   Option<Arc<Wallpaper>>,
   config:      BackdropConfig,
   generation:  u64,
   enabled:     bool,
   /// The account window has just been named, and the wallpaper is not there.
   has_to_move: bool,
}

struct WorkerState {
   mu: Mutex<SharedJob>,
   cv: Condvar,
}

static WORKER: OnceLock<Arc<WorkerState>> = OnceLock::new();

fn worker_state() -> Arc<WorkerState> {
   WORKER
      .get_or_init(|| {
         let state = Arc::new(WorkerState {
            mu: Mutex::new(SharedJob {
               wallpaper:   None,
               config:      BackdropConfig::default(),
               generation:  0,
               enabled:     false,
               has_to_move: false,
            }),
            cv: Condvar::new(),
         });
         let clone = Arc::clone(&state);
         let _ = std::thread::Builder::new()
            .name("phencord-backdrop-metal".to_owned())
            .spawn(move || render_worker(clone));
         state
      })
      .clone()
}

pub fn update(wallpaper: Wallpaper, config: BackdropConfig) -> Result<()> {
   if !config.dim.is_finite() || !config.blur.is_finite() || !config.surface_opacity.is_finite() {
      anyhow::bail!("backdrop config contains non-finite float value");
   }
   let st = worker_state();
   let mut g = st.mu.lock().unwrap_or_else(PoisonError::into_inner);
   g.wallpaper = Some(Arc::new(wallpaper));
   g.config = config;
   g.enabled = true;
   g.generation = g.generation.wrapping_add(1);
   st.cv.notify_all();
   Ok(())
}

pub fn disable() {
   if let Some(st) = WORKER.get() {
      let mut g = st.mu.lock().unwrap_or_else(PoisonError::into_inner);
      g.enabled = false;
      g.wallpaper = None;
      g.generation = g.generation.wrapping_add(1);
      st.cv.notify_all();
   }
   crate::set_drawn(false);
}

pub(crate) fn shown_picture() -> Option<(Arc<DecodedImage>, BackdropConfig)> {
   let (wallpaper, config) = {
      let shared = WORKER
         .get()?
         .mu
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let wallpaper = shared.wallpaper.clone().filter(|_| shared.enabled)?;
      (wallpaper, shared.config.clone())
   };
   Some((wallpaper.picture()?, config))
}

pub(crate) fn show_through(switch: &mut dyn FnMut(bool)) -> Placement {
   let placement = view::show_through(switch);
   if let (Placement::OnItsWay, Some(st)) = (placement, WORKER.get()) {
      st.mu
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .has_to_move = true;
      st.cv.notify_all();
   }
   placement
}

fn render_worker(state: Arc<WorkerState>) {
   // SAFETY: Initializes an owned Metal device/queue/pipeline inside its own
   // autorelease pool.
   let Some(mut metal) = (unsafe { init_metal() }) else {
      crate::set_drawn(false);
      return;
   };

   let mut last_size = (0u32, 0u32);
   let mut last_layer = LastLayer(0);
   let mut last_drawn_gen = 0u64;
   let mut last_attempted_gen = 0u64;
   let mut needs_backoff = false;

   loop {
      // SAFETY: Drains autoreleased ObjC/Metal objects allocated during this
      // render iteration.
      let _pool = unsafe { AutoreleasePool::new() };

      let (enabled, wallpaper, cfg, gen) = {
         let guard = state.mu.lock().unwrap_or_else(PoisonError::into_inner);
         let retrying_same = needs_backoff && guard.generation == last_attempted_gen;
         let is_idle = guard.generation == last_drawn_gen || retrying_same;
         let mut guard = if is_idle && !guard.has_to_move {
            let wait_dur = if retrying_same {
               Duration::from_millis(250)
            } else if guard.enabled {
               Duration::from_millis(500)
            } else {
               Duration::from_secs(60)
            };
            state
               .cv
               .wait_timeout(guard, wait_dur)
               .unwrap_or_else(PoisonError::into_inner)
               .0
         } else {
            guard
         };
         guard.has_to_move = false;
         (
            guard.enabled,
            guard.wallpaper.clone(),
            guard.config.clone(),
            guard.generation,
         )
      };
      needs_backoff = false;

      let mut probe = WindowProbe {
         device:    metal.device,
         enable:    enabled,
         wallpaper: wallpaper.clone(),
         fit:       cfg.fit,
         snow:      cfg.snow,
         layer:     ptr::null_mut(),
         window:    0,
         width_px:  0,
         height_px: 0,
         created:   false,
      };
      // SAFETY: Runs on a background thread with `state.mu` released; `&mut
      // probe` remains valid on the stack until `dispatch_sync_f` returns.
      unsafe {
         dispatch_sync_f(
            &_dispatch_main_q as *const c_void,
            (&mut probe as *mut WindowProbe).cast(),
            sync_backdrop_view_on_main,
         );
      }
      // Take ownership of the retained CAMetalLayer so it is always released
      // even on early paths.
      let layer_guard = OwnedId(probe.layer);

      let Some(wallpaper) = wallpaper.filter(|_| enabled) else {
         crate::set_drawn(false);
         metal.forget_texture();
         last_drawn_gen = gen;
         last_size = (0, 0);
         last_layer = LastLayer(0);
         drop(layer_guard);
         continue;
      };

      let size = (probe.width_px, probe.height_px);
      let layer_ptr = layer_guard.get() as usize;
      if layer_guard.is_null() && last_layer.0 != 0 {
         // The window is hidden. AppKit may also list a closed one like that,
         // so let the callback see whether it is still the account window.
         crate::set_drawn_behind_new_window();
      }
      let in_new_window = last_layer.is_in_new_window(layer_ptr, probe.created);
      let needs_draw =
         !layer_guard.is_null() && (in_new_window || gen != last_drawn_gen || size != last_size);
      // SAFETY: `layer_guard` retains a valid `CAMetalLayer`, `metal` is
      // initialized, and `_pool` is active.
      let is_drawn = needs_draw
         && has_texture(&mut metal, &wallpaper, gen)
         && unsafe { draw_once(&metal, layer_guard.get(), size.0, size.1, &cfg) };
      if is_drawn {
         host_window::host().arrived(probe.window);
         if in_new_window {
            crate::set_drawn_behind_new_window();
         } else {
            crate::set_drawn(true);
         }
         last_drawn_gen = gen;
         last_size = size;
         last_layer = LastLayer(layer_ptr);
      } else if last_drawn_gen != gen || needs_draw {
         last_attempted_gen = gen;
         needs_backoff = true;
      }
      drop(layer_guard);
      let now = Instant::now();
      metal.rest(now);
      wallpaper.rest(now);
   }
}

/// Whether the graphics card has the `wallpaper`, it gets it if need be. Must
/// run inside of an autorelease pool.
fn has_texture(metal: &mut MetalContext, wallpaper: &Wallpaper, gen: u64) -> bool {
   if metal.uploaded_gen != gen {
      let Some(picture) = wallpaper.picture() else {
         return false;
      };
      // SAFETY: `metal` belongs to the calling worker thread, which holds a
      // pool.
      if !unsafe { upload_texture(metal, &picture) } {
         return false;
      }
      metal.uploaded_gen = gen;
   }
   metal.used = Instant::now();
   true
}

/// Address of the layer the last frame went to, `0` for none. Every window gets
/// a layer of its own, so another layer is another window.
struct LastLayer(usize);

impl LastLayer {
   /// Whether the window of `layer` has not had a frame yet. A layer that was
   /// just `created` may have the address of the one of a closed window, and it
   /// stays new until a frame got there.
   fn is_in_new_window(&mut self, layer: usize, created: bool) -> bool {
      if created || layer == 0 {
         self.0 = 0;
      }
      layer != self.0
   }
}

#[cfg(test)]
mod tests {
   use super::{
      metal::{
         build_uniforms,
         init_metal,
         upload_texture,
      },
      objc::AutoreleasePool,
      *,
   };
   use crate::{
      picture::png_of,
      wallpaper::KEPT_FOR,
   };

   #[test]
   fn metal_shader_compiles_and_uploads_texture_on_gpu() {
      // SAFETY: Initializes an owned Metal context for this test (dropped at
      // end of scope).
      let Some(mut ctx) = (unsafe { init_metal() }) else {
         if std::env::var_os("CI").is_some() {
            // Headless CI macOS VMs may not expose a Metal GPU device.
            return;
         }
         panic!("Metal device and shader pipeline should initialize");
      };
      // SAFETY: Balances autorelease pool push/pop on the test thread.
      let _pool = unsafe { AutoreleasePool::new() };
      let img = DecodedImage {
         width:  32,
         height: 32,
         rgba:   vec![128u8; 32 * 32 * 4],
      };
      // SAFETY: `ctx` is validly initialized and `_pool` is active on this
      // thread.
      assert!(unsafe { upload_texture(&mut ctx, &img) });
      assert_eq!(ctx.tex_size, (32, 32));

      // Invalid dimensions and truncated buffers must be rejected cleanly.
      let zero = DecodedImage {
         width:  0,
         height: 32,
         rgba:   vec![0u8; 128],
      };
      // SAFETY: `upload_texture` validates dimensions before dereferencing
      // `img.rgba`.
      assert!(!unsafe { upload_texture(&mut ctx, &zero) });

      let truncated = DecodedImage {
         width:  32,
         height: 32,
         rgba:   vec![0u8; 16],
      };
      // SAFETY: `upload_texture` checks `img.rgba.len() >= min_bytes` before
      // Metal FFI calls.
      assert!(!unsafe { upload_texture(&mut ctx, &truncated) });
   }

   #[test]
   fn the_graphics_card_gets_a_forgotten_wallpaper_again() {
      // SAFETY: an owned Metal context, dropped at the end of the test.
      let Some(mut metal) = (unsafe { init_metal() }) else {
         assert!(std::env::var_os("CI").is_some(), "this Mac has Metal");
         return;
      };
      // SAFETY: pushed and popped on the thread of the test.
      let _pool = unsafe { AutoreleasePool::new() };
      let name = format!("phencord-texture-{}.png", std::process::id());
      let path = std::env::temp_dir().join(name);
      std::fs::write(&path, png_of(&[9; 4 * 4 * 3], [4, 3]).unwrap()).unwrap();
      let wallpaper = Wallpaper::load(&path).unwrap();
      assert!(has_texture(&mut metal, &wallpaper, 7));
      let later = Instant::now() + KEPT_FOR;
      metal.rest(later);
      wallpaper.rest(later);
      assert!(!metal.has_texture());

      assert!(has_texture(&mut metal, &wallpaper, 7), "the window grows");
      assert_eq!(metal.tex_size, (4, 3));
      // The screen sleeps, and it is tried again and again. What is there
      // already does not come from the file each time.
      std::fs::remove_file(&path).unwrap();
      wallpaper.rest(Instant::now() + KEPT_FOR);
      metal.used -= KEPT_FOR;
      assert!(has_texture(&mut metal, &wallpaper, 7));
      metal.rest(Instant::now());
      assert!(metal.has_texture());
      assert!(!has_texture(&mut metal, &wallpaper, 8), "another wallpaper");
   }

   #[test]
   fn a_new_layer_at_the_old_address_is_a_new_window() {
      let mut last = LastLayer(0);
      assert!(last.is_in_new_window(0xA0, true));
      last = LastLayer(0xA0);
      assert!(!last.is_in_new_window(0xA0, false));
      assert!(last.is_in_new_window(0xB0, false));

      // The window was closed and the next one opened between two looks.
      assert!(last.is_in_new_window(0xA0, true));
      // Its first frame failed, the second one is still the first to get there.
      assert!(last.is_in_new_window(0xA0, false));
      last = LastLayer(0xA0);
      assert!(!last.is_in_new_window(0xA0, false));

      // The window was hidden for a while.
      assert!(!last.is_in_new_window(0, false));
      assert!(last.is_in_new_window(0xA0, false));
   }

   #[test]
   fn uniforms_reject_non_finite_values() {
      let mut cfg = BackdropConfig::default();
      assert!(build_uniforms(100, 100, (32, 32), &cfg).is_some());

      cfg.blur = f32::NAN;
      assert!(build_uniforms(100, 100, (32, 32), &cfg).is_none());

      cfg.blur = 8.0;
      cfg.dim = f32::INFINITY;
      assert!(build_uniforms(100, 100, (32, 32), &cfg).is_none());

      cfg.dim = 0.5;
      cfg.surface_opacity = f32::NEG_INFINITY;
      assert!(build_uniforms(100, 100, (32, 32), &cfg).is_none());
   }
}
