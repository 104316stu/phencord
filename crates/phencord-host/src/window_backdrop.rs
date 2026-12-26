//! Makes Discord's own window see-through while a wallpaper lies behind it.
//!
//! The window decides what color its frames are wiped with, and by default
//! that color is opaque: a layer or a window that allows transparency from
//! outside changes nothing. GPUI has a switch for it,
//! `PlatformWindow::set_background_appearance`, which this module calls on
//! Discord's UI thread. `theme_paint::backdrop` then lets the wallpaper through
//! the backgrounds. Both need the same window, so they are switched together.
//! It has to be the one the wallpaper lies behind, too, and not a call in a
//! window of its own: `phencord_backdrop::show_through` sees to that.
//!
//! On Windows Discord also keeps a layer of one solid color under everything it
//! draws, so that an edge does not flash while the window grows. Its in-game
//! overlay needs to be see-through too, and the switch Discord has for that
//! takes the layer away here as well.

use std::{
   ffi::c_void,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicUsize,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_backdrop::Placement;
use phencord_common::health::{
   self,
   HookState,
};
use phencord_sigscan::ScanReport;

use crate::{
   actions::AccountWindows,
   theme_paint::{
      self,
      QuadHook,
      backdrop,
   },
};

/// `gpui::WindowBackgroundAppearance`, passed as one byte.
const OPAQUE: u8 = 0;
const TRANSPARENT: u8 = 1;

/// How far around `Window::invalidator` the platform's window is looked for.
/// Today it is the field right after it.
const SEARCH_RADIUS: usize = 0x100;

/// Pause between tries while the window cannot be switched yet.
const RETRY_PAUSE: Duration = Duration::from_millis(500);

type SetBackgroundFn = unsafe extern "C" fn(*const c_void, u8);
type HideBaseLayerFn = unsafe extern "C" fn(*mut c_void, bool);
type ShowThroughFn = fn(*mut c_void, &mut dyn FnMut(bool)) -> Placement;

#[derive(Clone, Copy, Debug)]
struct Syms {
   /// Method table of the platform's window.
   table:           usize,
   set_background:  usize,
   invalidator_off: usize,
   /// `Window::refreshing`, a field far behind the ones looked at.
   refreshing_off:  Option<usize>,
   base_layer:      Option<BaseLayer>,
   /// [`phencord_backdrop::show_through`].
   show_through:    ShowThroughFn,
}

/// The solid layer Discord for Windows keeps under the contents of a window.
#[derive(Clone, Copy, Debug)]
struct BaseLayer {
   /// Where the state behind the platform's window keeps the `HWND`.
   hwnd_off: usize,
   hide:     usize,
   /// Whether a handle is a window of the calling thread.
   is_ours:  fn(*mut c_void) -> bool,
}

static SYMS: OnceLock<Syms> = OnceLock::new();
static WANTED: AtomicBool = AtomicBool::new(false);
/// The wallpaper waits for the one window it can show in, or for its hook.
static WAITING: AtomicBool = AtomicBool::new(false);
static NEXT_TRY: Mutex<Option<Instant>> = Mutex::new(None);
/// The `gpui::Window` that is see-through now, `0` for none. `backdrop` forgets
/// it as soon as the painting fails, and it has to become opaque all the same.
static SEE_THROUGH: AtomicUsize = AtomicUsize::new(0);

/// Stores the addresses. Changes nothing in Discord.
pub(crate) fn init(base: usize, report: &ScanReport) {
   let (Ok(gpui), Ok(settings)) = (&report.gpui, &report.settings) else {
      return;
   };
   let (Some(table), Some(set_background), Some(invalidator_off)) = (
      gpui.window_background.window_vtable_rva,
      gpui.window_background.set_background_rva,
      settings
         .window_invalidator_off
         .filter(|off| *off >= SEARCH_RADIUS),
   ) else {
      return;
   };
   let base_layer = gpui
      .window_background
      .hwnd_off
      .zip(gpui.window_background.hide_base_layer_rva)
      .map(|(hwnd_off, hide)| {
         BaseLayer {
            hwnd_off: hwnd_off as usize,
            hide:     base.wrapping_add(hide as usize),
            is_ours:  is_window_of_this_thread,
         }
      });
   let _ = SYMS.set(Syms {
      table: base.wrapping_add(table as usize),
      set_background: base.wrapping_add(set_background as usize),
      invalidator_off,
      refreshing_off: settings.window_refreshing_off,
      base_layer,
      show_through: phencord_backdrop::show_through,
   });
}

/// Makes the window see-through or opaque again and paints it anew. Called from
/// any thread whenever the wallpaper, its opacity or the window behind which it
/// lies changes.
pub(crate) fn sync(wanted: bool) {
   if !WANTED.swap(wanted, Ordering::AcqRel) && !wanted {
      return;
   }
   if !post(true) && wanted {
      health::set_subsystem(
         "backdrop",
         HookState::Failed,
         "the wallpaper cannot show on this platform",
      );
   }
}

/// Makes the window opaque after the backgrounds could not be painted. Called
/// in the middle of a frame, so it happens after that one.
pub(crate) fn give_up() {
   if WANTED.load(Ordering::Acquire) {
      post(true);
   }
}

/// Tries again while the window cannot be switched yet, at most once per
/// [`RETRY_PAUSE`]. Runs on the UI thread with every read of the theme.
pub(crate) fn on_theme_read() {
   if !WAITING.load(Ordering::Relaxed) {
      return;
   }
   let due = is_due(
      &mut NEXT_TRY.lock().unwrap_or_else(PoisonError::into_inner),
      Instant::now(),
   );
   if due {
      post(false);
   }
}

fn is_due(next_try: &mut Option<Instant>, now: Instant) -> bool {
   if next_try.is_some_and(|at| now < at) {
      return false;
   }
   *next_try = Some(now + RETRY_PAUSE);
   true
}

/// `repaint` paints the windows anew even when the same one stays see-through.
fn post(repaint: bool) -> bool {
   crate::actions::update_account_windows(move |windows| {
      let before = backdrop::shown_in();
      let hook = theme_paint::attach_for_backdrop;
      // SAFETY: runs on Discord's UI thread; the windows are open now.
      let outcome = unsafe { apply(SYMS.get(), WANTED.load(Ordering::Acquire), windows, hook) };
      WAITING.store(outcome.can_change(), Ordering::Release);
      if let Some((state, detail)) = outcome.health() {
         health::set_subsystem("backdrop", state, detail);
      }
      repaint || backdrop::shown_in() != before
   })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
   /// No wallpaper is wanted and the window is opaque.
   Off,
   Shown,
   /// The wallpaper lies behind another window, and the account window stays
   /// opaque. The drawn callback leads to the next try.
   OnItsWay,
   /// No account window is open yet, on the login screen for example.
   NoWindow,
   /// The wallpaper can lie behind one window only.
   SeveralWindows,
   /// The function that paints was in use, see [`QuadHook::Busy`].
   Busy,
   /// Discord used its `App`. Everything stays as it was until the next try.
   AppBusy,
   Unsupported,
}

impl Outcome {
   /// Another try may end differently, without anybody changing the wallpaper.
   fn can_change(self) -> bool {
      matches!(
         self,
         Self::NoWindow | Self::SeveralWindows | Self::Busy | Self::AppBusy
      )
   }

   fn health(self) -> Option<(HookState, &'static str)> {
      match self {
         Self::Off | Self::AppBusy => None,
         Self::Shown => {
            Some((
               HookState::Active,
               "enabled (drawn=true, window see-through)",
            ))
         },
         Self::OnItsWay => {
            Some((
               HookState::Pending,
               "enabled, on its way behind the account window",
            ))
         },
         Self::NoWindow => Some((HookState::Active, "enabled, waits for an account window")),
         Self::SeveralWindows => {
            Some((
               HookState::Failed,
               "hidden while more than one account window is open",
            ))
         },
         Self::Busy => Some((HookState::Pending, "retrying busy paint_quad hook")),
         Self::Unsupported => {
            Some((
               HookState::Failed,
               "this Discord build cannot make its window see-through",
            ))
         },
      }
   }
}

/// # Safety
/// `windows` must hold live `gpui::Window`s and the call must come from
/// Discord's UI thread while Discord does not use its `App`; `syms` must
/// belong to the running Discord.
unsafe fn apply(
   syms: Option<&Syms>,
   wanted: bool,
   windows: &AccountWindows,
   attach_paint_hook: impl FnOnce() -> QuadHook,
) -> Outcome {
   let open = match windows {
      AccountWindows::Open(windows) => windows.as_slice(),
      AccountWindows::Busy if syms.is_some() => return Outcome::AppBusy,
      AccountWindows::Busy | AccountWindows::Unknown => &[],
   };
   let (outcome, target) = match open {
      _ if !wanted => (Outcome::Off, 0),
      // Before the hook: it cannot be taken away again.
      _ if syms.is_none() || *windows == AccountWindows::Unknown => (Outcome::Unsupported, 0),
      [] => (Outcome::NoWindow, 0),
      &[window] => {
         match attach_paint_hook() {
            // The call is repeated for a window that is see-through already: a
            // new window may have taken the address of the closed one.
            QuadHook::Attached => {
               // SAFETY: forwarded contract.
               match syms.and_then(|syms| unsafe { show_through(window, syms) }) {
                  Some(Placement::Behind) => (Outcome::Shown, window),
                  Some(Placement::OnItsWay) => (Outcome::OnItsWay, 0),
                  Some(Placement::UnknownWindow) | None => (Outcome::Unsupported, 0),
               }
            },
            QuadHook::Busy => (Outcome::Busy, 0),
            QuadHook::Missing => (Outcome::Unsupported, 0),
         }
      },
      _ => (Outcome::SeveralWindows, 0),
   };
   let before = SEE_THROUGH.swap(target, Ordering::AcqRel);
   if let Some(syms) = syms.filter(|_| before != target && open.contains(&before)) {
      // SAFETY: forwarded contract.
      unsafe {
         if let Some(window) = platform_window(before, syms) {
            set_background(window, syms, OPAQUE);
         }
      }
   }
   backdrop::show_in(target);
   outcome
}

/// Where in `gpui::Window` the platform's window may start, up to
/// [`SEARCH_RADIUS`] around the invalidator. `Window` reaches at least to
/// `refreshing`, so nothing is read from there on. When that field does not
/// tell where to stop, the last place is the one right behind the invalidator.
fn field_places(
   invalidator_off: usize,
   refreshing_off: Option<usize>,
) -> impl Iterator<Item = usize> {
   const FIELD: usize = size_of::<[usize; 2]>();
   let behind = invalidator_off + size_of::<usize>();
   let end = match refreshing_off {
      Some(off) if off > invalidator_off => off.min(behind + SEARCH_RADIUS),
      _ => behind + FIELD,
   };
   ((invalidator_off - SEARCH_RADIUS) & !7..end.saturating_sub(FIELD - 1)).step_by(8)
}

/// The platform's window inside of a `gpui::Window`.
#[derive(Clone, Copy)]
struct PlatformWindow {
   object: *const c_void,
   /// `HWND`, null where the window has no solid layer.
   hwnd:   *mut c_void,
}

/// `None` when `window` does not hold a platform's window of the known kind.
///
/// # Safety
/// As for [`apply`].
unsafe fn platform_window(window: usize, syms: &Syms) -> Option<PlatformWindow> {
   // `Window::platform_window` is a `Box<dyn PlatformWindow>`: the object, then
   // its method table. The table is known, so finding its address in the window
   // proves the field without a fixed offset.
   let object = field_places(syms.invalidator_off, syms.refreshing_off).find_map(|off| {
      let at = (window + off) as *const [usize; 2];
      // SAFETY: `field_places` stays between the start of `gpui::Window` and
      // another field of it. Without that field it ends with the place the
      // platform's window has today, which is far from the end.
      let [object, table] = unsafe { at.read() };
      (table == syms.table && object != 0).then_some(object)
   })?;
   let mut hwnd = std::ptr::null_mut();
   if let Some(layer) = syms.base_layer {
      // SAFETY: the first field of the platform's window points to its state.
      let state = unsafe { *(object as *const *const u8) };
      if state.is_null() {
         return None;
      }
      // SAFETY: the offset comes out of `set_background_appearance`, which
      // reads the handle the same way, and is a multiple of eight.
      hwnd = unsafe { *state.add(layer.hwnd_off).cast::<*mut c_void>() };
      if !(layer.is_ours)(hwnd) {
         return None;
      }
   }
   Some(PlatformWindow {
      object: object as *const c_void,
      hwnd,
   })
}

/// Makes `window` see-through if the wallpaper lies behind it. `None` when it
/// is not of the known kind.
///
/// # Safety
/// As for [`apply`].
unsafe fn show_through(window: usize, syms: &Syms) -> Option<Placement> {
   // SAFETY: forwarded contract.
   let window = unsafe { platform_window(window, syms) }?;
   Some((syms.show_through)(window.hwnd, &mut |on| {
      // SAFETY: `window` has just been found, and it stays open during the
      // call.
      unsafe { set_background(window, syms, if on { TRANSPARENT } else { OPAQUE }) }
   }))
}

/// Calls `set_background_appearance` and takes the solid layer away or allows
/// it again.
///
/// # Safety
/// As for [`apply`]; `window` must have been found under the same conditions.
unsafe fn set_background(window: PlatformWindow, syms: &Syms, appearance: u8) {
   // SAFETY: the object is the platform's window, and the function comes out of
   // its own method table.
   unsafe {
      let set: SetBackgroundFn = std::mem::transmute(syms.set_background);
      set(window.object, appearance);
   }
   if let Some(layer) = syms.base_layer {
      // After the call above, which fills the window with an accent instead:
      // the switch resets it.
      // SAFETY: `hwnd` is a live window of this thread, Discord's UI thread.
      unsafe {
         let hide: HideBaseLayerFn = std::mem::transmute(layer.hide);
         hide(window.hwnd, appearance == TRANSPARENT);
      }
   }
}

#[cfg(target_os = "windows")]
fn is_window_of_this_thread(hwnd: *mut c_void) -> bool {
   #[link(name = "user32")]
   unsafe extern "system" {
      fn GetWindowThreadProcessId(hwnd: *mut c_void, process_id: *mut u32) -> u32;
   }
   #[link(name = "kernel32")]
   unsafe extern "system" {
      fn GetCurrentThreadId() -> u32;
   }
   // SAFETY: both take any value; a handle that is no window gives zero, which
   // no thread has.
   unsafe { GetWindowThreadProcessId(hwnd, std::ptr::null_mut()) == GetCurrentThreadId() }
}

/// No other system has such a layer.
#[cfg(not(target_os = "windows"))]
fn is_window_of_this_thread(_hwnd: *mut c_void) -> bool {
   false
}

#[cfg(test)]
#[path = "window_backdrop_tests.rs"]
mod tests;
