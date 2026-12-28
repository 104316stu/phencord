//! Snow in front of the wallpaper on Windows.
//!
//! Uses DirectComposition layers (`snow_layers.rs`) so DWM animates every flake
//! with zero per-frame work in Discord's process. If DirectComposition cannot
//! initialize or loses the graphics device twice, falls back to 30 Hz CPU
//! painting with one full-window `BitBlt` per frame.

use std::{
   cell::RefCell,
   ffi::c_void,
   fmt::Display,
   ptr,
   time::{
      Duration,
      Instant,
   },
};

use super::{
   LOCAL,
   LocalState,
   snow_layers::{
      SceneKey,
      SnowLayers,
   },
   win32::{
      BitBlt,
      Bitmap,
      CreateCompatibleDC,
      DeleteDC,
      GdiFlush,
      GetCurrentProcessId,
      GetDC,
      GetForegroundWindow,
      GetObjectW,
      GetWindowThreadProcessId,
      KillTimer,
      ReleaseDC,
      SRCCOPY,
      SelectObject,
      SetTimer,
      SystemParametersInfoW,
      window_dpi,
   },
};
use crate::snow::Painted;

pub(super) const TIMER_ID: usize = 2;
/// 30 Hz timer used strictly by the GDI fallback path.
const FALLBACK_TIMER_MS: u32 = 33;
/// After a longer gap on the fallback path, flakes continue where they were.
const LONGEST_STEP: Duration = Duration::from_millis(100);

enum Backend<L = SnowLayers> {
   Idle,
   Layers(L),
   Fallback,
}

impl<L> Backend<L> {
   /// Releases active layers when snow is off or hidden, preserving `Fallback`.
   fn release_layers(&mut self) {
      if matches!(self, Self::Layers(_)) {
         *self = Self::Idle;
      }
   }

   /// Advances the DirectComposition backend, retrying creation once on device
   /// loss before permanently switching to `Fallback`. Returns `true` when the
   /// caller should run the 30 Hz GDI fallback path.
   fn sync_with<E: Display>(
      &mut self,
      retried_device_loss: &mut bool,
      mut create: impl FnMut() -> Result<L, E>,
      sync: impl FnOnce(&mut L) -> Result<(), E>,
   ) -> bool {
      match self {
         Self::Idle => {
            match create() {
               Ok(layers) => {
                  *self = Self::Layers(layers);
                  false
               },
               Err(err) => {
                  log::warn!(
                     "backdrop(windows): DirectComposition snow unavailable, falling back to 30 \
                      Hz GDI: {err}"
                  );
                  *self = Self::Fallback;
                  true
               },
            }
         },
         Self::Layers(layers) => {
            if let Err(err) = sync(layers) {
               *self = Self::Idle;
               if !*retried_device_loss {
                  *retried_device_loss = true;
                  match create() {
                     Ok(rebuilt) => {
                        log::info!(
                           "backdrop(windows): DirectComposition snow recovered after device loss \
                            ({err})"
                        );
                        *self = Self::Layers(rebuilt);
                        return false;
                     },
                     Err(rebuild_err) => {
                        log::warn!(
                           "backdrop(windows): DirectComposition snow rebuild failed ({rebuild_err} \
                            after {err}), falling back to 30 Hz GDI"
                        );
                     },
                  }
               } else {
                  log::warn!(
                     "backdrop(windows): DirectComposition snow lost again ({err}), falling back \
                      to 30 Hz GDI"
                  );
               }
               *self = Self::Fallback;
               true
            } else {
               false
            }
         },
         Self::Fallback => true,
      }
   }
}

struct Snow {
   backend:             Backend,
   retried_device_loss: bool,
   painted:             Painted,
   /// Seconds it has been snowing on the fallback path.
   time:                f64,
   /// The last fallback step, `None` while the fallback timer is stopped.
   last:                Option<Instant>,
}

thread_local! {
   static SNOW: RefCell<Snow> = RefCell::new(Snow {
      backend:             Backend::Idle,
      retried_device_loss: false,
      painted:             Painted::default(),
      time:                0.0,
      last:                None,
   });
}

/// "Animation effects" in the system's settings, from any thread.
pub(crate) fn prefers_less_motion() -> bool {
   const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
   let mut animates = 1i32;
   // SAFETY: Windows writes one `BOOL`.
   let known = unsafe {
      SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animates).cast(), 0)
   };
   known != 0 && animates == 0
}

/// The bitmap is a new one, without snow in it.
pub(super) fn forget_picture() {
   SNOW.with_borrow_mut(|snow| snow.painted.forget());
}

/// Releases DirectComposition resources and stops any fallback timer on window
/// teardown.
///
/// # Safety
/// Must be called on the backdrop worker thread for its `hwnd`.
pub(super) unsafe fn shutdown(hwnd: *mut c_void) {
   let had_timer = SNOW.with_borrow_mut(|snow| {
      snow.backend.release_layers();
      snow.painted.forget();
      snow.last.take().is_some()
   });
   if had_timer && !hwnd.is_null() {
      // SAFETY: `hwnd` belongs to the calling thread.
      unsafe { KillTimer(hwnd, TIMER_ID) };
   }
}

/// Syncs snow visibility, geometry, DPI, and foreground pause/resume.
///
/// # Safety
/// On the backdrop's thread for its live `hwnd`, without a borrow of `LOCAL`.
pub(super) unsafe fn follow(hwnd: *mut c_void, is_wanted: bool) {
   let size = LOCAL.with_borrow(LocalState::window_size);
   // SAFETY: `hwnd` is live on the calling thread.
   let dpi = unsafe { window_dpi(hwnd) };
   let key = size.map(|(width_px, height_px)| {
      SceneKey {
         width_px,
         height_px,
         dpi,
      }
   });
   let Some(key) = key.filter(|key| is_wanted && key.is_valid()) else {
      let had_timer = SNOW.with_borrow_mut(|snow| {
         snow.backend.release_layers();
         snow.last.take().is_some()
      });
      if had_timer {
         // SAFETY: `hwnd` belongs to the calling thread.
         unsafe { KillTimer(hwnd, TIMER_ID) };
      }
      return;
   };

   let in_front = is_discord_in_front();
   let use_fallback = SNOW.with_borrow_mut(|snow| {
      snow.backend.sync_with(
         &mut snow.retried_device_loss,
         // SAFETY: `hwnd` is live on this worker thread.
         || unsafe { SnowLayers::create(hwnd, key, in_front) },
         // SAFETY: `hwnd` is live on this worker thread.
         |layers| unsafe { layers.sync(hwnd, key, in_front) },
      )
   });

   if use_fallback {
      // SAFETY: `hwnd` belongs to this worker thread.
      unsafe { follow_fallback(hwnd, in_front) };
   }
}

/// # Safety
/// On the backdrop worker thread for its live `hwnd`.
unsafe fn follow_fallback(hwnd: *mut c_void, falls: bool) {
   let fell = SNOW.with_borrow_mut(|snow| {
      let fell = snow.last.is_some();
      if fell != falls {
         snow.last = falls.then(Instant::now);
      }
      fell
   });
   // SAFETY: `hwnd` belongs to this thread.
   unsafe {
      if falls && !fell {
         SetTimer(hwnd, TIMER_ID, FALLBACK_TIMER_MS, ptr::null());
      } else if fell && !falls {
         KillTimer(hwnd, TIMER_ID);
      }
   }
}

pub(crate) fn is_discord_in_front() -> bool {
   let mut process = 0;
   // SAFETY: no preconditions, a null window leaves `process` as it is.
   unsafe {
      GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
      process == GetCurrentProcessId()
   }
}

/// Moves the flakes on the 30 Hz GDI fallback path and blits the full frame in
/// one `BitBlt` call.
///
/// # Safety
/// On the backdrop's thread for its live `hwnd`, without a borrow of `LOCAL`.
pub(super) unsafe fn step(hwnd: *mut c_void) {
   let is_fallback = SNOW.with_borrow(|snow| matches!(snow.backend, Backend::Fallback));
   if !is_fallback {
      // SAFETY: `hwnd` belongs to the calling thread.
      unsafe { KillTimer(hwnd, TIMER_ID) };
      return;
   }
   if !is_discord_in_front() {
      // SAFETY: the caller's promise.
      unsafe { follow_fallback(hwnd, false) };
      return;
   }
   let (bitmap, width, height, has_window_size) = LOCAL.with_borrow(|local| {
      (
         local.bitmap,
         local.bmp_w as usize,
         local.bmp_h as usize,
         local.window_size() == Some((local.bmp_w, local.bmp_h)),
      )
   });
   // The picture for a window that is wider than 3840 pixels is a smaller one,
   // and for a moment it is that of the last size. Windows stretches them, and
   // a part of one would not fit in there.
   if bitmap.is_null() || !has_window_size {
      return;
   }
   let mut info = Bitmap::default();
   // SAFETY: `bitmap` is ours, and Windows fills in no more than the size says.
   let known = unsafe {
      GetObjectW(
         bitmap,
         std::mem::size_of::<Bitmap>() as i32,
         (&raw mut info).cast(),
      )
   };
   if known == 0
      || info.bits.is_null()
      || info.bits_per_pixel != 32
      || (info.width as usize, info.height as usize) != (width, height)
   {
      return;
   }
   // SAFETY: a 32 bit DIB section has `width * height * 4` bytes at `bits` as
   // long as `bitmap` lives, and only this thread knows it. It is in no device
   // context now, and `GdiFlush` has finished what was to be drawn.
   let picture = unsafe {
      GdiFlush();
      std::slice::from_raw_parts_mut(info.bits.cast::<u8>(), width * height * 4)
   };
   // SAFETY: `hwnd` is live.
   let scale = unsafe { window_dpi(hwnd) } as f32 / 96.0;
   let has_changes = SNOW.with_borrow_mut(|snow| {
      let now = Instant::now();
      if let Some(last) = snow.last.replace(now) {
         snow.time += (now - last).min(LONGEST_STEP).as_secs_f64();
      }
      !snow
         .painted
         .fall(picture, width, snow.time, scale)
         .is_empty()
   });
   if !has_changes {
      return;
   }
   // SAFETY: the window and the bitmap are ours, both contexts are given back.
   unsafe {
      let window = GetDC(hwnd);
      if window.is_null() {
         return;
      }
      let memory = CreateCompatibleDC(window);
      if !memory.is_null() {
         let old = SelectObject(memory, bitmap);
         let _ = BitBlt(
            window,
            0,
            0,
            width as i32,
            height as i32,
            memory,
            0,
            0,
            SRCCOPY,
         );
         SelectObject(memory, old);
         DeleteDC(memory);
      }
      ReleaseDC(hwnd, window);
   }
}

#[cfg(test)]
mod tests {
   use std::cell::Cell;

   use super::*;

   struct FakeLayer<'a>(&'a Cell<usize>);
   impl Drop for FakeLayer<'_> {
      fn drop(&mut self) {
         self.0.set(self.0.get() + 1);
      }
   }

   #[test]
   fn backend_releases_layers_retries_device_loss_once_and_falls_back() {
      let drops = Cell::new(0usize);
      let mut backend: Backend<FakeLayer<'_>> = Backend::Idle;
      let mut retried = false;

      // 1. Initial creation succeeds and stays active.
      assert!(!backend.sync_with(
         &mut retried,
         || Ok::<_, &str>(FakeLayer(&drops)),
         |_| Ok(()),
      ));
      assert!(matches!(backend, Backend::Layers(_)));
      assert_eq!(drops.get(), 0);

      // 2. Hiding / disabling releases layers immediately.
      backend.release_layers();
      assert!(matches!(backend, Backend::Idle));
      assert_eq!(drops.get(), 1);

      // 3. Re-enabling creates fresh layers, then first device loss drops old
      //    layers and rebuilds once.
      assert!(!backend.sync_with(
         &mut retried,
         || Ok::<_, &str>(FakeLayer(&drops)),
         |_| Ok(()),
      ));
      let mut rebuilds = 0;
      let fallback = backend.sync_with(
         &mut retried,
         || {
            rebuilds += 1;
            Ok(FakeLayer(&drops))
         },
         |_| Err("DXGI_ERROR_DEVICE_REMOVED"),
      );
      assert!(!fallback, "first device loss must rebuild once");
      assert_eq!(rebuilds, 1);
      assert_eq!(drops.get(), 2, "lost layers must be dropped before rebuild");
      assert!(retried);

      // 4. Second device loss falls back permanently without rebuilding again.
      let fallback = backend.sync_with(
         &mut retried,
         || {
            rebuilds += 1;
            Ok(FakeLayer(&drops))
         },
         |_| Err("DXGI_ERROR_DEVICE_REMOVED"),
      );
      assert!(fallback, "second device loss must fall back");
      assert_eq!(rebuilds, 1, "must not retry a second time");
      assert!(matches!(backend, Backend::Fallback));
      assert_eq!(drops.get(), 3);

      // 5. Fallback sticks even after release_layers() and never retries COM.
      backend.release_layers();
      assert!(matches!(backend, Backend::Fallback));
      assert!(backend.sync_with(
         &mut retried,
         || {
            rebuilds += 1;
            Ok::<_, &str>(FakeLayer(&drops))
         },
         |_| Ok(()),
      ));
      assert_eq!(rebuilds, 1);

      // 6. Failed first rebuild after device loss also falls back cleanly.
      let mut b2: Backend<FakeLayer<'_>> = Backend::Layers(FakeLayer(&drops));
      let mut retried2 = false;
      let fallback2 = b2.sync_with(
         &mut retried2,
         || Err::<FakeLayer<'_>, _>("D3D11CreateDevice failed"),
         |_| Err("CheckDeviceState false"),
      );
      assert!(fallback2);
      assert!(retried2);
      assert!(matches!(b2, Backend::Fallback));
      assert_eq!(drops.get(), 4);
   }
}
