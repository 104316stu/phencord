//! The hooks on Discord's own functions.

use std::{
   cell::Cell,
   ffi::c_void,
   mem::transmute,
   sync::{
      Mutex,
      MutexGuard,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicUsize,
         Ordering,
      },
   },
   time::Instant,
};

use phencord_hook::{
   HookError,
   InlineHook,
};
use phencord_sigscan::SidebarCollapseSigs;

use super::state::{
   State,
   Target,
   width_to_tell,
};

// All three can panic, and Discord may want to catch that further up.
type WidthFn = unsafe extern "C-unwind" fn(*const c_void, *const c_void) -> f32;
type EndDragFn = unsafe extern "C-unwind" fn(*const c_void, *const c_void);
type RailFn = unsafe extern "C-unwind" fn() -> f32;

/// Where the functions are in the running Discord.
struct Places {
   width:    usize,
   end_drag: usize,
   /// Tells how wide the server rail is.
   rail:     usize,
   /// Lies between the rail and the list.
   border:   f32,
}

static PLACES: OnceLock<Places> = OnceLock::new();
static STATE: Mutex<State> = Mutex::new(State::new());
/// [`State::is_hidden`] for the thread that draws.
static IS_HIDDEN: AtomicBool = AtomicBool::new(false);
static WIDTH: AtomicUsize = AtomicUsize::new(0);
static END_DRAG: AtomicUsize = AtomicUsize::new(0);

thread_local! {
   /// `end_drag` is running on this thread.
   static IS_SAVING: Cell<bool> = const { Cell::new(false) };
}

/// `end_drag` is running on this thread while this lives, also when it panics.
struct Saving {
   before: bool,
}

impl Saving {
   fn start() -> Self {
      Self {
         before: IS_SAVING.replace(true),
      }
   }
}

impl Drop for Saving {
   fn drop(&mut self) {
      IS_SAVING.set(self.before);
   }
}

unsafe extern "C-unwind" fn width(workspace: *const c_void, app: *const c_void) -> f32 {
   width_to_tell(
      IS_HIDDEN.load(Ordering::Acquire),
      IS_SAVING.get(),
      width_without_list,
      || {
         let original = WIDTH.load(Ordering::Acquire);
         // SAFETY: `attach_into` stores the way to the original before anybody
         // can get here, and the arguments are the caller's own.
         unsafe { transmute::<usize, WidthFn>(original)(workspace, app) }
      },
   )
}

fn width_without_list() -> f32 {
   PLACES.get().map_or(0.0, |places| {
      // SAFETY: the scanner read in `column` that this function is called
      // without arguments and what it answers is taken off the width.
      unsafe { transmute::<usize, RailFn>(places.rail)() + places.border }
   })
}

unsafe extern "C-unwind" fn end_drag(workspace: *const c_void, cx: *const c_void) {
   let _saving = Saving::start();
   let original = END_DRAG.load(Ordering::Acquire);
   // SAFETY: as in `width`.
   unsafe { transmute::<usize, EndDragFn>(original)(workspace, cx) };
}

fn attach(target: Target) -> Result<(), HookError> {
   let places = PLACES.get().ok_or(HookError::InvalidTarget { addr: 0 })?;
   let (at, detour, original) = match target {
      Target::EndDrag => (places.end_drag, end_drag as *const () as usize, &END_DRAG),
      Target::Width => (places.width, width as *const () as usize, &WIDTH),
   };
   // SAFETY: the scanner found this function in the running Discord by who
   // calls it and what it does, and the detour has the same arguments and the
   // same result.
   unsafe { InlineHook::attach_into(at, detour, original) }?.leak();
   Ok(())
}

fn state() -> MutexGuard<'static, State> {
   STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tells the thread that draws, and asks for a [`flush`] when there is
/// something to do.
fn publish(state: &State) {
   IS_HIDDEN.store(state.is_hidden(), Ordering::Release);
   if state.has_work() {
      crate::wasm_v2_io::mark_sidebar_collapse_dirty();
   }
}

pub(crate) fn init(base: usize, sigs: &SidebarCollapseSigs) {
   let at = |rva: u64| base.wrapping_add(rva as usize);
   let places = Places {
      width:    at(sigs.width_rva),
      end_drag: at(sigs.end_drag_rva),
      rail:     at(sigs.rail_rva),
      border:   sigs.border,
   };
   if PLACES.set(places).is_ok() {
      state().found();
   }
}

/// Hides the channel list for `plugin`, or shows it again. Returns `false` when
/// this Discord does not let it be hidden, or not before the hooks are there.
/// Any call asks for them, so a plugin should make one when it is switched on.
pub(crate) fn set_collapsed(plugin: &str, collapsed: bool) -> bool {
   let mut state = state();
   let is_possible = state.set(plugin, collapsed);
   publish(&state);
   is_possible
}

/// `plugin` was switched off.
pub(crate) fn clear_plugin(plugin: &str) {
   let mut state = state();
   state.forget(plugin);
   publish(&state);
}

/// Attaches the hooks that a plugin waits for. Returns whether the window has
/// to be drawn again. Other threads stop for a moment meanwhile, so the caller
/// must not hold the lock of the WASM bridge.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn flush() -> bool {
   let mut state = state();
   let flushed = state.flush(Instant::now(), attach);
   publish(&state);
   drop(state);
   if let Some((hooks, detail)) = flushed.news {
      log::info!("sidebar_collapse: {detail}");
      phencord_common::health::set_subsystem("sidebar_collapse", hooks, detail);
   }
   flushed.redraw
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::wasm_v2_io::{
      deferred::IO_DIRTY_SIDEBAR_COLLAPSE,
      state as io,
   };

   unsafe extern "C-unwind" fn real_width(_: *const c_void, _: *const c_void) -> f32 {
      312.5
   }

   unsafe extern "C-unwind" fn rail() -> f32 {
      72.0
   }

   static SAVED: Mutex<Option<f32>> = Mutex::new(None);

   /// Asks for the width like Discord's own one, through the hook.
   unsafe extern "C-unwind" fn save(workspace: *const c_void, app: *const c_void) {
      // SAFETY: `WIDTH` leads to `real_width` in this test.
      *SAVED.lock().unwrap() = Some(unsafe { width(workspace, app) });
   }

   unsafe extern "C-unwind" fn panic(_: *const c_void, _: *const c_void) {
      panic!("the entity is in use");
   }

   #[test]
   fn a_drag_saves_the_real_width_while_the_list_is_hidden() {
      // Other tests switch plugins on and off, which stores `IS_HIDDEN` anew.
      // They wait for this lock.
      let _nobody_else = state();
      IS_HIDDEN.store(false, Ordering::Release);
      WIDTH.store(real_width as *const () as usize, Ordering::Release);
      END_DRAG.store(save as *const () as usize, Ordering::Release);
      let places = Places {
         width:    0,
         end_drag: 0,
         rail:     rail as *const () as usize,
         border:   1.0,
      };
      assert!(PLACES.set(places).is_ok());
      let nothing = std::ptr::null();
      // SAFETY: both ways lead to the functions above, which do not look at
      // their arguments.
      let ask = || unsafe { width(nothing, nothing) };
      // SAFETY: the same.
      let drag = || unsafe { end_drag(nothing, nothing) };

      assert_eq!(ask(), 312.5);
      IS_HIDDEN.store(true, Ordering::Release);
      assert_eq!(ask(), 73.0);
      drag();
      assert_eq!(*SAVED.lock().unwrap(), Some(312.5));
      assert_eq!(ask(), 73.0);

      // A panic of Discord goes on through the hook and leaves nothing behind.
      END_DRAG.store(panic as *const () as usize, Ordering::Release);
      assert!(std::panic::catch_unwind(drag).is_err());
      assert_eq!(ask(), 73.0);
      IS_HIDDEN.store(false, Ordering::Release);
      assert_eq!(ask(), 312.5);
   }

   /// A plugin that has crashed cannot let go of the list itself.
   #[test]
   fn the_list_comes_back_when_its_plugin_is_switched_off() {
      let _nobody_else = io::TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      let is_flush_due = || io::dirty_io_flags_for_tests() & IO_DIRTY_SIDEBAR_COLLAPSE != 0;
      io::reset_for_tests();
      state().found();
      assert!(!set_collapsed("plugin", true), "without the hooks");
      assert!(is_flush_due());
      state().flush(Instant::now(), |_| Ok(()));
      assert!(set_collapsed("plugin", true));
      assert!(state().is_hidden());

      state().flush(Instant::now(), |_| Ok(()));
      io::reset_for_tests();
      io::revoke_plugin("plugin");
      assert!(!state().is_hidden() && is_flush_due());

      // Leaves nothing behind for the tests that look at the same flags.
      *state() = State::new();
      io::reset_for_tests();
   }
}
