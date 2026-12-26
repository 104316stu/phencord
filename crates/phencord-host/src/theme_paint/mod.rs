//! Phase 2 Sunbird painted-part hooks (`::icon`, `::image`, `::box`, `::text`)
//! via `Window::paint_svg`, `Window::paint_image`, `Window::paint_quad`, and
//! `Window::paint_glyph`.
//!
//! Each surface attaches its inline hook lazily only while the active
//! `ElementRules` use that surface. Enabled on macOS arm64 (all 4 hooks),
//! Windows x64 (`paint_svg`, `paint_image`, `paint_quad`), and Linux x64 (all
//! 4 hooks), matching verified Discord Phoenix `2.0.101686` Mach-O/PE/ELF
//! disassembly and live-lab runs; Intel macOS remains disabled. Any panic or
//! hook-install failure trips [`POISONED`], disables element rules for the rest
//! of the run, reports the error via `phencord_common::health`, and forwards
//! straight to the originals.

#![cfg_attr(
   all(target_os = "macos", target_arch = "x86_64"),
   allow(dead_code, unused_imports)
)]

pub(crate) mod backdrop;
#[cfg(test)] mod backdrop_tests;
pub(crate) mod gray;
mod quad;
#[cfg(test)] mod tests;
mod window;

#[cfg(not(test))] use std::sync::OnceLock;
use std::{
   cell::RefCell,
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::{
      Arc,
      Mutex,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
};

use phencord_common::health::{
   self,
   HookState,
};
use phencord_hook::{
   HookError,
   InlineHook,
};
use phencord_sigscan::ThemePaintSigs;
use phencord_themes::{
   ElementRules,
   PathNode,
};
use quad::{
   PaintSyms,
   Surface,
};
#[cfg(test)] use window::read_rem_size;
use window::{
   RestoreOpacityGuard,
   resolve_rem,
   with_paint_path,
};

use crate::ui_tap::IdPath;

type PaintSvgFn = unsafe extern "C-unwind" fn(
   *mut c_void,
   *const [f32; 4],
   *const u8,
   *const u8,
   usize,
   *const [f32; 6],
   *const c_void,
   *const [f32; 4],
   *mut c_void,
) -> usize;
type PaintImageFn = unsafe extern "C-unwind" fn(
   *mut c_void,
   *const [f32; 4],
   *const [f32; 4],
   *const [f32; 4],
   *const c_void,
   usize,
   u8,
) -> usize;
type PaintQuadFn = unsafe extern "C-unwind" fn(*mut c_void, *const u8);
#[cfg(any(test, not(target_os = "windows")))]
type PaintGlyphFn =
   unsafe extern "C-unwind" fn(*mut c_void, f32, f32, usize, u32, f32, *const [f32; 4]) -> usize;

impl Surface {
   fn spec(self) -> (&'static str, &'static AtomicBool, &'static AtomicUsize) {
      match self {
         Self::Svg => ("paint_svg", &ACTIVE_SVG, &ORIG_PAINT_SVG),
         Self::Image => ("paint_image", &ACTIVE_IMAGE, &ORIG_PAINT_IMAGE),
         Self::Quad => ("paint_quad", &ACTIVE_QUAD, &ORIG_PAINT_QUAD),
         Self::Glyph => ("paint_glyph", &ACTIVE_GLYPH, &ORIG_PAINT_GLYPH),
      }
   }

   fn target(self, s: &PaintSyms) -> Option<(usize, usize)> {
      let (addr, detour) = match self {
         Self::Svg => (s.paint_svg?, paint_svg_detour as *const ()),
         Self::Image => (s.paint_image?, paint_image_detour as *const ()),
         Self::Quad => (s.paint_quad?, paint_quad_detour as *const ()),
         #[cfg(target_os = "windows")]
         Self::Glyph => return None,
         #[cfg(not(target_os = "windows"))]
         Self::Glyph => (s.paint_glyph?, paint_glyph_detour as *const ()),
      };
      Some((addr, detour as usize))
   }
}

#[cfg(not(test))]
static SYMS: OnceLock<PaintSyms> = OnceLock::new();
#[cfg(test)]
static SYMS: RwLock<Option<PaintSyms>> = RwLock::new(None);
static SYNC_LOCK: Mutex<()> = Mutex::new(());

#[cfg(not(test))]
fn store_syms(syms: PaintSyms) {
   let _ = SYMS.set(syms);
}

#[cfg(test)]
fn store_syms(syms: PaintSyms) {
   *SYMS.write().unwrap_or_else(PoisonError::into_inner) = Some(syms);
}

#[cfg(not(test))]
fn current_syms() -> Option<PaintSyms> {
   SYMS.get().copied()
}

#[cfg(test)]
fn current_syms() -> Option<PaintSyms> {
   *SYMS.read().unwrap_or_else(PoisonError::into_inner)
}

static ACTIVE_SVG: AtomicBool = AtomicBool::new(false);
static ACTIVE_IMAGE: AtomicBool = AtomicBool::new(false);
static ACTIVE_QUAD: AtomicBool = AtomicBool::new(false);
static ACTIVE_GLYPH: AtomicBool = AtomicBool::new(false);

static ORIG_PAINT_SVG: AtomicUsize = AtomicUsize::new(0);
static ORIG_PAINT_IMAGE: AtomicUsize = AtomicUsize::new(0);
static ORIG_PAINT_QUAD: AtomicUsize = AtomicUsize::new(0);
static ORIG_PAINT_GLYPH: AtomicUsize = AtomicUsize::new(0);

static ATTACH_DEFERRED: AtomicBool = AtomicBool::new(false);
static POISONED: AtomicBool = AtomicBool::new(false);
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
static WARNED_INTEL: AtomicBool = AtomicBool::new(false);

static RULES: RwLock<Option<Arc<ElementRules>>> = RwLock::new(None);
static RULES_GEN: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct LocalRules {
   gen:   u64,
   rules: Option<Arc<ElementRules>>,
}

thread_local! {
   static LOCAL_RULES: RefCell<LocalRules> = RefCell::new(LocalRules::default());
}

/// Stores the resolved Phase 2 paint hook addresses and `Window` offsets.
/// Attaches zero hooks.
pub(crate) fn init(base: usize, paint: &ThemePaintSigs, window_id_stack_off: usize) {
   if base == 0 || window_id_stack_off == 0 || !paint.any_found() {
      log::info!("theme_paint: paint hooks unavailable in this Discord build");
      return;
   }
   store_syms(PaintSyms::from_sigs(base, paint, window_id_stack_off));
}

/// Returns `true` when `Window::paint_glyph` is actively handling `::text` and
/// derived container `color` rules so `ui_tap::hook::after_text` skips
/// double-tinting text.
#[cfg(test)]
pub(crate) fn paint_glyph_active() -> bool {
   ACTIVE_GLYPH.load(Ordering::Acquire) && !POISONED.load(Ordering::Acquire)
}

/// Returns `true` when `paint_glyph` either actively owns text tinting or is
/// deferred awaiting Discord's UI thread on a supported target with a resolved
/// symbol, preventing `ui_tap` from falling back to `div_layout`/`text_model`.
pub(crate) fn paint_glyph_handled() -> bool {
   if is_poisoned() {
      return false;
   }
   if ACTIVE_GLYPH.load(Ordering::Acquire) {
      return true;
   }
   cfg!(not(target_os = "windows"))
      && cfg!(not(all(target_os = "macos", target_arch = "x86_64")))
      && ATTACH_DEFERRED.load(Ordering::Acquire)
      && current_syms().and_then(|s| s.paint_glyph).is_some()
      && RULES
         .read()
         .unwrap_or_else(PoisonError::into_inner)
         .as_ref()
         .is_some_and(|r| r.needs_paint_glyph_hook())
}

/// Returns `true` after the circuit breaker disabled painted element rules.
pub(crate) fn is_poisoned() -> bool {
   POISONED.load(Ordering::Acquire)
}

fn store_rules(rules: Option<Arc<ElementRules>>) -> bool {
   let mut slot = RULES.write().unwrap_or_else(PoisonError::into_inner);
   let changed = match (slot.as_ref(), rules.as_ref()) {
      (None, None) => false,
      (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
      _ => true,
   };
   *slot = rules;
   if changed {
      RULES_GEN.fetch_add(1, Ordering::Release);
   }
   changed
}

fn clear_active_flags() -> bool {
   let mut changed = false;
   for surface in Surface::ALL {
      changed |= surface.spec().1.swap(false, Ordering::AcqRel);
   }
   changed
}

fn clear_state() -> bool {
   ATTACH_DEFERRED.store(false, Ordering::Release);
   clear_active_flags() | store_rules(None)
}

fn trip_breaker(reason: &str) {
   ATTACH_DEFERRED.store(false, Ordering::Release);
   if !POISONED.swap(true, Ordering::AcqRel) {
      log::error!("theme_paint: disabling element rules: {reason}");
      health::set_subsystem("element_rules", HookState::Failed, reason.to_owned());
   }
   clear_active_flags();
}

/// Lazily attaches only the paint hook(s) required by `rules`. Unused surfaces
/// attach zero hooks and clear their active flag. Returns `true` when rules,
/// active flags, or attached hooks changed.
pub(crate) fn sync(rules: Option<Arc<ElementRules>>) -> bool {
   let _guard = SYNC_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   sync_locked(rules)
}

/// The `paint_quad` hook as the wallpaper finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuadHook {
   Attached,
   /// A thread of Discord stood in the function. Nothing is broken, the next
   /// try will do.
   Busy,
   /// This build has no such function, or the hook failed.
   Missing,
}

/// Attaches the `paint_quad` hook for the wallpaper. Runs on Discord's UI
/// thread.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub(crate) fn attach_for_backdrop() -> QuadHook {
   let _guard = SYNC_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   attach_for_backdrop_with(|addr, detour, slot| {
      // SAFETY: `addr` is verified by sigscan; trampoline is published before
      // patching.
      unsafe { InlineHook::attach_into(addr, detour, slot) }.map(|h| {
         let _ = h.leak();
      })
   })
}

fn attach_for_backdrop_with(
   attach: impl FnOnce(usize, usize, &AtomicUsize) -> Result<(), HookError>,
) -> QuadHook {
   if cfg!(all(target_os = "macos", target_arch = "x86_64")) || is_poisoned() {
      return QuadHook::Missing;
   }
   if ORIG_PAINT_QUAD.load(Ordering::Acquire) != 0 {
      return QuadHook::Attached;
   }
   let Some((addr, detour)) = current_syms().and_then(|s| Surface::Quad.target(&s)) else {
      return QuadHook::Missing;
   };
   match attach(addr, detour, &ORIG_PAINT_QUAD) {
      Ok(()) => {
         log::info!("theme_paint: attached paint_quad hook for the wallpaper");
         QuadHook::Attached
      },
      Err(HookError::Busy { .. }) => {
         log::warn!("theme_paint: paint_quad busy, will retry");
         QuadHook::Busy
      },
      Err(err) => {
         trip_breaker(&format!("paint_quad hook failed: {err}"));
         QuadHook::Missing
      },
   }
}

/// Returns `true` when paint hook installation is waiting for Discord's UI
/// thread.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn has_deferred() -> bool {
   ATTACH_DEFERRED.load(Ordering::Acquire)
}

/// Retries paint hook attachment deferred from off Discord's UI thread.
/// Returns `true` when rules, active flags, or attached hooks changed.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub(crate) fn on_ui_thread() -> bool {
   if !ATTACH_DEFERRED.load(Ordering::Acquire) {
      return false;
   }
   let _guard = SYNC_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   if !ATTACH_DEFERRED.swap(false, Ordering::AcqRel) {
      return false;
   }
   let rules = RULES.read().unwrap_or_else(PoisonError::into_inner).clone();
   sync_locked(rules)
}

fn sync_locked(rules: Option<Arc<ElementRules>>) -> bool {
   #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
   {
      let changed = clear_state();
      if rules.is_some() && !WARNED_INTEL.swap(true, Ordering::AcqRel) {
         log::warn!("theme_paint: element rules are disabled on Intel macOS");
      }
      changed
   }
   #[cfg(not(all(target_os = "macos", target_arch = "x86_64")))]
   sync_with(
      rules,
      current_syms(),
      crate::native_input::off_ui_thread(),
      |_, a, d, s| {
         // SAFETY: `a` is verified by sigscan; trampoline is published before
         // patching.
         unsafe { InlineHook::attach_into(a, d, s) }
            .map(|h| {
               let _ = h.leak();
            })
            .map_err(|err| err.to_string())
      },
   )
}

fn sync_with(
   rules: Option<Arc<ElementRules>>,
   syms: Option<PaintSyms>,
   off_ui_thread: bool,
   mut attach: impl FnMut(Surface, usize, usize, &AtomicUsize) -> Result<(), String>,
) -> bool {
   let (Some(active_rules), Some(syms)) =
      (rules.filter(|_| !POISONED.load(Ordering::Acquire)), syms)
   else {
      return clear_state();
   };
   if !Surface::ALL.iter().any(|s| s.needed(&active_rules)) {
      return clear_state();
   }
   let mut changed = false;
   let mut any_was_active = false;
   for surface in Surface::ALL {
      let active_flag = surface.spec().1;
      if active_flag.load(Ordering::Acquire) {
         any_was_active = true;
      }
      if !surface.needed(&active_rules) {
         changed |= active_flag.swap(false, Ordering::AcqRel);
      }
   }
   // Publish rules before flipping any surface active flag to `true`.
   let rules_changed = store_rules(Some(Arc::clone(&active_rules)));

   let mut deferred = false;
   let mut any_now_active = false;
   for surface in Surface::ALL {
      let (name, active_flag, orig_slot) = surface.spec();
      if !surface.needed(&active_rules) {
         continue;
      }
      if orig_slot.load(Ordering::Acquire) == 0 {
         let Some((addr, detour)) = surface.target(&syms) else {
            log::warn!("theme_paint: {name} locator missing, surface stays inactive");
            changed |= active_flag.swap(false, Ordering::AcqRel);
            continue;
         };
         if off_ui_thread {
            changed |= active_flag.swap(false, Ordering::AcqRel);
            deferred = true;
            continue;
         }
         if let Err(err) = attach(surface, addr, detour, orig_slot) {
            trip_breaker(&format!("{name} hook failed: {err}"));
            store_rules(None);
            return true;
         }
         changed = true;
         log::info!("theme_paint: attached {name} hook");
      }
      if orig_slot.load(Ordering::Acquire) != 0 {
         changed |= !active_flag.swap(true, Ordering::AcqRel);
         any_now_active = true;
      }
   }
   changed |= rules_changed && (any_was_active || any_now_active);
   ATTACH_DEFERRED.store(deferred, Ordering::Release);
   if deferred {
      log::info!("theme_paint: deferring paint hook attach until Discord's UI thread");
      crate::ui_tap::post_ui_thread();
   }
   changed
}

fn with_local_rules<R>(f: impl FnOnce(&ElementRules) -> R) -> Option<R> {
   let gen = RULES_GEN.load(Ordering::Acquire);
   LOCAL_RULES.with_borrow_mut(|cache| {
      if cache.gen != gen {
         cache.rules = RULES.read().unwrap_or_else(PoisonError::into_inner).clone();
         cache.gen = gen;
      }
      cache.rules.as_deref().map(f)
   })
}

/// Runs rule matching under the panic circuit breaker for one live paint call.
unsafe fn match_at_window<R>(
   window: *const c_void,
   panic_msg: &'static str,
   skip_colored_pseudo: bool,
   f: impl FnOnce(&PaintSyms, &ElementRules, &[PathNode<'_>]) -> Option<R>,
) -> Option<R> {
   match catch_unwind(AssertUnwindSafe(|| {
      let syms = current_syms()?;
      // SAFETY: `window` is a live `gpui::Window` with verified
      // `window_id_stack_off`.
      unsafe {
         with_paint_path(
            window,
            syms.window_id_stack_off,
            skip_colored_pseudo,
            |path| with_local_rules(|rules| f(&syms, rules, path)).flatten(),
         )
         .flatten()
      }
   })) {
      Ok(res) => res,
      Err(_) => {
         trip_breaker(panic_msg);
         None
      },
   }
}

#[inline]
fn surface_enabled(flag: &AtomicBool, window: *const c_void, ptr_ok: bool) -> bool {
   flag.load(Ordering::Relaxed) && !POISONED.load(Ordering::Relaxed) && !window.is_null() && ptr_ok
}

unsafe fn color_override(
   s: Surface,
   win: *mut c_void,
   color: *const [f32; 4],
   pick: fn(&ElementRules, &[PathNode<'_>]) -> Option<phencord_themes::Color>,
) -> Option<[f32; 4]> {
   if !surface_enabled(s.spec().1, win, !color.is_null()) {
      return None;
   }
   // SAFETY: `win` stays live during the detour call.
   unsafe {
      match_at_window(win, s.spec().0, s == Surface::Glyph, |_, r, p| {
         pick(r, p).map(|c| c.to_hsla_f32())
      })
   }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn paint_svg_detour(
   window: *mut c_void,
   bounds: *const [f32; 4],
   path: *const u8,
   data_ptr: *const u8,
   data_len: usize,
   transform: *const [f32; 6],
   tile: *const c_void,
   color: *const [f32; 4],
   app: *mut c_void,
) -> usize {
   // SAFETY: `ORIG_PAINT_SVG` holds the trampoline published before patching.
   let orig: PaintSvgFn = unsafe { std::mem::transmute(ORIG_PAINT_SVG.load(Ordering::Acquire)) };
   // SAFETY: `window` stays live during this detour call.
   let ov = unsafe { color_override(Surface::Svg, window, color, ElementRules::match_icon_color) };
   let color_ptr = ov.as_ref().map_or(color, |c| c as *const _);
   // SAFETY: `paint_svg` takes ownership of `path: SharedString` and drops it
   // on exit, so `orig` must be called strictly once with the original `path`
   // pointer. `color_ptr` forwards either caller `*color` or stack-local copy.
   unsafe {
      orig(
         window, bounds, path, data_ptr, data_len, transform, tile, color_ptr, app,
      )
   }
}

/// Whether this picture is in a deleted message, see [`gray`].
///
/// # Safety
/// `window` must be null or a live `gpui::Window`, the others null or readable.
unsafe fn is_gray(
   window: *const c_void,
   bounds: *const [f32; 4],
   corner_radii: *const [f32; 4],
) -> bool {
   if !gray::any()
      || !crate::plugin_bus::keeps_deleted()
      || window.is_null()
      || bounds.is_null()
      || corner_radii.is_null()
   {
      return false;
   }
   catch_unwind(|| {
      let off = current_syms()?.window_id_stack_off;
      // SAFETY: Upheld by the caller; `off` was verified by sigscan and the
      // path is only read during this call.
      let (bounds, corners, path) = unsafe {
         (
            bounds.read_unaligned(),
            corner_radii.read_unaligned(),
            IdPath::from_window_stack(window.cast(), off)?,
         )
      };
      // SAFETY: As above, and `i` is below the length.
      let ids = (0..path.len()).filter_map(|i| unsafe { path.get(i) });
      let ids = ids.map(|id| (id.name, id.number));
      Some(gray::is_gray(bounds, corners, ids, crate::actions::mouse))
   })
   .ok()
   .flatten()
   .unwrap_or(false)
}

/// Hooks the painting of pictures for [`gray`], if no theme did it before. For
/// the UI thread.
pub(crate) fn hook_pictures() {
   let _guard = SYNC_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   if ORIG_PAINT_IMAGE.load(Ordering::Acquire) != 0
      || POISONED.load(Ordering::Acquire)
      || crate::native_input::off_ui_thread()
   {
      return;
   }
   let target = current_syms().and_then(|syms| Surface::Image.target(&syms));
   let Some((addr, detour)) = target else {
      log::warn!("theme_paint: paint_image not found, deleted pictures keep their colours");
      return;
   };
   // SAFETY: `addr` was verified by sigscan; the trampoline is published before
   // the function is patched.
   match unsafe { InlineHook::attach_into(addr, detour, &ORIG_PAINT_IMAGE) } {
      Ok(hook) => {
         let _ = hook.leak();
         log::info!("theme_paint: attached paint_image hook for deleted messages");
      },
      Err(err) => log::warn!("theme_paint: paint_image hook failed: {err}"),
   }
}

unsafe extern "C-unwind" fn paint_image_detour(
   window: *mut c_void,
   bounds: *const [f32; 4],
   image_bounds: *const [f32; 4],
   corner_radii: *const [f32; 4],
   data: *const c_void,
   frame_index: usize,
   grayscale: u8,
) -> usize {
   // SAFETY: `ORIG_PAINT_IMAGE` holds the trampoline published before patching.
   let orig: PaintImageFn =
      unsafe { std::mem::transmute(ORIG_PAINT_IMAGE.load(Ordering::Acquire)) };
   let mut _guard = None;
   let mut radii_override = None;
   if surface_enabled(&ACTIVE_IMAGE, window, true) {
      // SAFETY: `window` and non-null `corner_radii` stay live during this
      // call.
      let matched = unsafe {
         match_at_window(window, "paint_image detour panicked", false, |s, r, p| {
            let st = r.match_image_style(p)?;
            let mut out = None;
            if !st.corner_radii.is_empty() && !corner_radii.is_null() {
               let mut copy = corner_radii.read_unaligned();
               let rem = resolve_rem(window, s, quad::radii_has_rem(&st.corner_radii));
               out = quad::apply_corner_radii(&mut copy, &st.corner_radii, rem).then_some(copy);
            }
            Some((out, st.opacity, s.window_opacity_off))
         })
      };
      if let Some((radii, opacity, off)) = matched {
         // SAFETY: restores `element_opacity` on drop, including unwinds.
         _guard = unsafe { RestoreOpacityGuard::apply(window, off, opacity) };
         radii_override = radii;
      }
   }
   let r_ptr = radii_override.as_ref().map_or(corner_radii, |r| r as _);
   // SAFETY: `window`, `bounds` and `corner_radii` stay live during this call.
   let grayscale = grayscale | u8::from(unsafe { is_gray(window, bounds, corner_radii) });
   // SAFETY: forwards either caller pointer or stack-local copy.
   unsafe {
      orig(
         window,
         bounds,
         image_bounds,
         r_ptr,
         data,
         frame_index,
         grayscale,
      )
   }
}

/// The rectangle as it is painted over a wallpaper, `None` to paint it as it
/// is. A panic takes the wallpaper away for good.
///
/// # Safety
/// `window` must be a live `gpui::Window` and `quad_ptr` a live `PaintQuad`.
unsafe fn see_through(
   window: *const c_void,
   quad_ptr: *const u8,
) -> Option<quad::AlignedPaintQuad> {
   catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: forwarded contract; a byte array has no alignment.
      let painted = unsafe { &*quad_ptr.cast::<[u8; quad::PAINT_QUAD_SIZE]>() };
      backdrop::let_through(painted, backdrop::opacity(), backdrop::panel(), || {
         // SAFETY: forwarded contract, `window_id_stack_off` is verified by
         // sigscan.
         current_syms().map_or(backdrop::Place::Above, |s| unsafe {
            window::place(window, s.window_id_stack_off)
         })
      })
      .map(quad::AlignedPaintQuad)
   }))
   .unwrap_or_else(|_| {
      backdrop::show_in(0);
      trip_breaker("backdrop paint panicked");
      crate::window_backdrop::give_up();
      None
   })
}

unsafe extern "C-unwind" fn paint_quad_detour(window: *mut c_void, quad_ptr: *const u8) {
   // SAFETY: `ORIG_PAINT_QUAD` holds the trampoline published before patching.
   let orig: PaintQuadFn = unsafe { std::mem::transmute(ORIG_PAINT_QUAD.load(Ordering::Acquire)) };
   let mut _guard = None;
   let mut quad_override = None;
   if surface_enabled(&ACTIVE_QUAD, window, !quad_ptr.is_null()) {
      // SAFETY: `window` and `quad_ptr` (`0x8c` B) stay live during this call.
      let matched = unsafe {
         match_at_window(window, "paint_quad detour panicked", false, |s, r, p| {
            let st = r.match_box_style(p)?;
            let raw = quad_ptr
               .cast::<[u8; quad::PAINT_QUAD_SIZE]>()
               .read_unaligned();
            let mut copy = quad::AlignedPaintQuad(raw);
            let rem = resolve_rem(window, s, quad::box_has_rem(&st));
            let changed = quad::apply_box_style(&mut copy.0, &st, rem);
            Some((changed.then_some(copy), st.opacity, s.window_opacity_off))
         })
      };
      if let Some((copy, opacity, off)) = matched {
         // SAFETY: restores `element_opacity` on drop, including unwinds.
         _guard = unsafe { RestoreOpacityGuard::apply(window, off, opacity) };
         quad_override = copy;
      }
   }
   if backdrop::is_shown_in(window as usize) && !quad_ptr.is_null() {
      let painted = quad_override.as_ref().map_or(quad_ptr, |q| q.0.as_ptr());
      // SAFETY: `painted` is the caller's `PaintQuad` or the copy of it above,
      // both `0x8c` B and live here; `window` stays live during this call.
      if let Some(copy) = unsafe { see_through(window, painted) } {
         quad_override = Some(copy);
      }
   }
   let out_ptr = quad_override.as_ref().map_or(quad_ptr, |q| q.0.as_ptr());
   // SAFETY: forwards either caller pointer or 4-byte-aligned stack-local copy.
   unsafe { orig(window, out_ptr) };
}

#[cfg(any(test, not(target_os = "windows")))]
unsafe extern "C-unwind" fn paint_glyph_detour(
   window: *mut c_void,
   origin_x: f32,
   origin_y: f32,
   font_id: usize,
   glyph_id: u32,
   font_size: f32,
   color: *const [f32; 4],
) -> usize {
   // SAFETY: `ORIG_PAINT_GLYPH` holds the trampoline published before patching.
   let orig: PaintGlyphFn =
      unsafe { std::mem::transmute(ORIG_PAINT_GLYPH.load(Ordering::Acquire)) };
   // SAFETY: `window` stays live during this detour call.
   let ov = unsafe {
      color_override(
         Surface::Glyph,
         window,
         color,
         ElementRules::match_glyph_color,
      )
   };
   let color_ptr = ov.as_ref().map_or(color, |c| c as *const _);
   // SAFETY: forwards either caller `*color` or stack-local copy.
   unsafe {
      orig(
         window, origin_x, origin_y, font_id, glyph_id, font_size, color_ptr,
      )
   }
}
