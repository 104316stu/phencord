//! Notifications of macOS that Phencord waits for.

use std::{
   ffi::{
      CStr,
      c_void,
   },
   ptr,
};

use super::{
   keybinds,
   macos::{
      _NSConcreteGlobalBlock,
      BLOCK_DESC,
      BLOCK_IS_GLOBAL,
      BlockDescriptor,
      msg0_ptr,
      objc_getClass,
      objc_msgSend,
      rust_to_nsstring,
      sel,
   },
};

#[repr(C)]
struct NotifyBlock {
   isa:        *const c_void,
   flags:      i32,
   reserved:   i32,
   invoke:     unsafe extern "C" fn(*const c_void, *mut c_void),
   descriptor: *const BlockDescriptor,
}

unsafe impl Sync for NotifyBlock {}

static RESIGN_ACTIVE_BLOCK: NotifyBlock = NotifyBlock {
   isa:        unsafe { &_NSConcreteGlobalBlock as *const c_void },
   flags:      BLOCK_IS_GLOBAL,
   reserved:   0,
   invoke:     resign_active_invoke,
   descriptor: &BLOCK_DESC,
};

static BECOME_ACTIVE_BLOCK: NotifyBlock = NotifyBlock {
   isa:        unsafe { &_NSConcreteGlobalBlock as *const c_void },
   flags:      BLOCK_IS_GLOBAL,
   reserved:   0,
   invoke:     become_active_invoke,
   descriptor: &BLOCK_DESC,
};

static SYSTEM_WAKE_BLOCK: NotifyBlock = NotifyBlock {
   isa:        unsafe { &_NSConcreteGlobalBlock as *const c_void },
   flags:      BLOCK_IS_GLOBAL,
   reserved:   0,
   invoke:     system_wake_invoke,
   descriptor: &BLOCK_DESC,
};

unsafe extern "C" fn resign_active_invoke(_block: *const c_void, _note: *mut c_void) {
   let _ = std::panic::catch_unwind(|| {
      keybinds::clear_all_held_keys();
      crate::lying_snow::on_foreground_changed(false);
   });
}

unsafe extern "C" fn become_active_invoke(_block: *const c_void, _note: *mut c_void) {
   let _ = std::panic::catch_unwind(|| {
      crate::lying_snow::on_foreground_changed(true);
   });
}

unsafe extern "C" fn system_wake_invoke(_block: *const c_void, _note: *mut c_void) {
   let _ = std::panic::catch_unwind(crate::self_update::on_system_wake);
}

/// Runs `block` for every notification `name` of the center that `class`
/// returns for `getter`.
///
/// # Safety
/// On the main thread, inside an autorelease pool.
unsafe fn observe(class: &CStr, getter: &CStr, name: &str, block: &'static NotifyBlock) {
   // SAFETY: A null terminated class name.
   let mut center = unsafe { objc_getClass(class.as_ptr()) };
   if class == c"NSWorkspace" && !center.is_null() {
      // SAFETY: `+[NSWorkspace sharedWorkspace]` returns `id`.
      center = unsafe { msg0_ptr(center, c"sharedWorkspace") };
   }
   if center.is_null() {
      return;
   }
   // SAFETY: Both getters take nothing and return the notification center.
   let center = unsafe { msg0_ptr(center, getter) };
   // SAFETY: Gives an autoreleased `NSString*`.
   let ns_name = unsafe { rust_to_nsstring(name) };
   if center.is_null() || ns_name.is_null() {
      return;
   }
   // SAFETY: Matches `-[NSNotificationCenter
   // addObserverForName:object:queue:usingBlock:]` (`(id, id, id, block) ->
   // id`) on the main thread.
   let f: unsafe extern "C" fn(
      *mut c_void,
      *mut c_void,
      *mut c_void,
      *mut c_void,
      *mut c_void,
      *const c_void,
   ) -> *mut c_void = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   // SAFETY: `center` and `ns_name` are live objects in this autorelease pool,
   // `object`/`queue` may be nil, and `block` is `'static` with a matching
   // `(id) -> void` signature.
   let observer = unsafe {
      f(
         center,
         sel(c"addObserverForName:object:queue:usingBlock:"),
         ns_name,
         ptr::null_mut(),
         ptr::null_mut(),
         (&raw const *block).cast(),
      )
   };
   if observer.is_null() {
      log::warn!("native_input: failed to observe {name}");
   }
}

/// Starts watching for everything of interest.
///
/// # Safety
/// On the main thread, inside an autorelease pool.
pub(super) unsafe fn observe_all() {
   // SAFETY: The caller is on the main thread inside an autorelease pool, and
   // both blocks live forever.
   unsafe {
      observe(
         c"NSNotificationCenter",
         c"defaultCenter",
         "NSApplicationDidResignActiveNotification",
         &RESIGN_ACTIVE_BLOCK,
      );
      observe(
         c"NSNotificationCenter",
         c"defaultCenter",
         "NSApplicationDidBecomeActiveNotification",
         &BECOME_ACTIVE_BLOCK,
      );
      observe(
         c"NSWorkspace",
         c"notificationCenter",
         "NSWorkspaceDidWakeNotification",
         &SYSTEM_WAKE_BLOCK,
      );
   }
}
