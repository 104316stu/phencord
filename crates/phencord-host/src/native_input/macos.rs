//! macOS `NSEvent` local key/mouse monitor, clipboard helpers, and GCD
//! main-queue UI refresh.

use std::{
   ffi::{
      CStr,
      CString,
      c_char,
      c_void,
   },
   ptr,
   sync::atomic::{
      AtomicBool,
      Ordering,
   },
};

use super::{
   keybinds::{
      self,
      KeyChord,
   },
   macos_keys::{
      EditShortcut,
      MOD_CMD,
      MOD_CTRL,
      map_edit_shortcut,
      modifiers_from_macos,
      should_suppress_f1,
      translate_macos_key_code,
   },
   state::{
      KeyEdit,
      MAX_INPUT_BYTES,
      apply_edit,
      ensure_settings_open_for_key_event,
      has_any_focus,
   },
};

const NSEVENT_TYPE_KEY_DOWN: u64 = 10;
const NSEVENT_TYPE_KEY_UP: u64 = 11;
const NSEVENT_TYPE_FLAGS_CHANGED: u64 = 12;
const NSEVENT_TYPE_OTHER_MOUSE_DOWN: u64 = 25;
const NSEVENT_MASK_KEY_DOWN: u64 = 1u64 << NSEVENT_TYPE_KEY_DOWN;
const NSEVENT_MASK_KEY_UP: u64 = 1u64 << NSEVENT_TYPE_KEY_UP;
const NSEVENT_MASK_FLAGS_CHANGED: u64 = 1u64 << NSEVENT_TYPE_FLAGS_CHANGED;
const NSEVENT_MASK_OTHER_MOUSE_DOWN: u64 = 1u64 << NSEVENT_TYPE_OTHER_MOUSE_DOWN;
const BLOCK_IS_GLOBAL: i32 = 1 << 28;

#[repr(C)]
struct BlockDescriptor {
   reserved: usize,
   size:     usize,
}

#[repr(C)]
struct GlobalBlock {
   isa:        *const c_void,
   flags:      i32,
   reserved:   i32,
   invoke:     unsafe extern "C" fn(*const c_void, *mut c_void) -> *mut c_void,
   descriptor: *const BlockDescriptor,
}

unsafe impl Sync for GlobalBlock {}

#[repr(C)]
struct NotifyBlock {
   isa:        *const c_void,
   flags:      i32,
   reserved:   i32,
   invoke:     unsafe extern "C" fn(*const c_void, *mut c_void),
   descriptor: *const BlockDescriptor,
}

unsafe impl Sync for NotifyBlock {}

#[link(name = "AppKit", kind = "framework")]
#[link(name = "objc")]
unsafe extern "C" {
   static _NSConcreteGlobalBlock: c_void;
   static _dispatch_main_q: c_void;
   fn dispatch_async_f(
      queue: *const c_void,
      context: *mut c_void,
      work: unsafe extern "C" fn(*mut c_void),
   );
   fn dispatch_time(when: u64, delta: i64) -> u64;
   fn dispatch_after_f(
      when: u64,
      queue: *const c_void,
      context: *mut c_void,
      work: unsafe extern "C" fn(*mut c_void),
   );
   fn objc_getClass(name: *const c_char) -> *mut c_void;
   fn sel_registerName(name: *const c_char) -> *mut c_void;
   fn objc_msgSend();
   fn objc_autoreleasePoolPush() -> *mut c_void;
   fn objc_autoreleasePoolPop(pool: *mut c_void);
}

struct AutoreleasePool(*mut c_void);

impl AutoreleasePool {
   /// # Safety
   /// Must be dropped in strict LIFO order on the creating thread.
   unsafe fn new() -> Self {
      // SAFETY: Paired with `objc_autoreleasePoolPop` in `Drop`.
      Self(unsafe { objc_autoreleasePoolPush() })
   }
}

impl Drop for AutoreleasePool {
   fn drop(&mut self) {
      // SAFETY: `self.0` came from `objc_autoreleasePoolPush` on this thread.
      unsafe { objc_autoreleasePoolPop(self.0) };
   }
}

static BLOCK_DESC: BlockDescriptor = BlockDescriptor {
   reserved: 0,
   size:     std::mem::size_of::<GlobalBlock>(),
};

static KEY_DOWN_BLOCK: GlobalBlock = GlobalBlock {
   isa:        unsafe { &_NSConcreteGlobalBlock as *const c_void },
   flags:      BLOCK_IS_GLOBAL,
   reserved:   0,
   invoke:     key_down_monitor_invoke,
   descriptor: &BLOCK_DESC,
};

static RESIGN_ACTIVE_BLOCK: NotifyBlock = NotifyBlock {
   isa:        unsafe { &_NSConcreteGlobalBlock as *const c_void },
   flags:      BLOCK_IS_GLOBAL,
   reserved:   0,
   invoke:     resign_active_invoke,
   descriptor: &BLOCK_DESC,
};

static INSTALLED: AtomicBool = AtomicBool::new(false);

#[inline]
unsafe fn sel(name: &CStr) -> *mut c_void {
   unsafe { sel_registerName(name.as_ptr()) }
}

#[inline]
unsafe fn msg0_ptr(obj: *mut c_void, s: &CStr) -> *mut c_void {
   let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
      unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   unsafe { f(obj, sel(s)) }
}

#[inline]
unsafe fn msg0_u8(obj: *mut c_void, s: &CStr) -> u8 {
   // SAFETY: Caller guarantees `obj` is a live Objective-C object responding
   // to selector `s` with signature `() -> BOOL/u8` on this thread.
   let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> u8 =
      unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   // SAFETY: `f` matches `objc_msgSend`'s ABI for zero-arg `u8`-returning `s`.
   unsafe { f(obj, sel(s)) }
}

#[inline]
unsafe fn msg0_u16(obj: *mut c_void, s: &CStr) -> u16 {
   let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> u16 =
      unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   unsafe { f(obj, sel(s)) }
}

#[inline]
unsafe fn msg0_u64(obj: *mut c_void, s: &CStr) -> u64 {
   let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> u64 =
      unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   unsafe { f(obj, sel(s)) }
}

#[inline]
unsafe fn msg0_isize(obj: *mut c_void, s: &CStr) -> isize {
   let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> isize =
      unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   unsafe { f(obj, sel(s)) }
}

unsafe fn nsstring_to_rust_capped(ns: *mut c_void, max_bytes: usize) -> Option<String> {
   if ns.is_null() {
      return None;
   }
   let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *const c_char =
      unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   let cstr = unsafe { f(ns, sel(c"UTF8String")) };
   if cstr.is_null() {
      return None;
   }
   let raw = cstr.cast::<u8>();
   let mut len = 0usize;
   while len < max_bytes && unsafe { *raw.add(len) } != 0 {
      len += 1;
   }
   let bytes = unsafe { std::slice::from_raw_parts(raw, len) };
   Some(String::from_utf8_lossy(bytes).into_owned())
}

unsafe fn nsstring_to_rust(ns: *mut c_void) -> Option<String> {
   unsafe { nsstring_to_rust_capped(ns, MAX_INPUT_BYTES * 4) }
}

unsafe fn rust_to_nsstring(s: &str) -> *mut c_void {
   let Ok(c) = CString::new(s) else {
      return ptr::null_mut();
   };
   let cls = unsafe { objc_getClass(c"NSString".as_ptr()) };
   if cls.is_null() {
      return ptr::null_mut();
   }
   let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void =
      unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   unsafe { f(cls, sel(c"stringWithUTF8String:"), c.as_ptr()) }
}

unsafe fn read_clipboard() -> Option<String> {
   let cls = unsafe { objc_getClass(c"NSPasteboard".as_ptr()) };
   if cls.is_null() {
      return None;
   }
   let pb = unsafe { msg0_ptr(cls, c"generalPasteboard") };
   if pb.is_null() {
      return None;
   }
   let uti = unsafe { rust_to_nsstring("public.utf8-plain-text") };
   if uti.is_null() {
      return None;
   }
   let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
      unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   let ns = unsafe { f(pb, sel(c"stringForType:"), uti) };
   unsafe { nsstring_to_rust(ns) }
}

pub(super) unsafe fn write_clipboard(text: &str) {
   // SAFETY: `_pool` stays in this frame and drains on drop so worker-thread
   // clipboard writes do not leak autoreleased Objective-C objects.
   let _pool = unsafe { AutoreleasePool::new() };
   let cls = unsafe { objc_getClass(c"NSPasteboard".as_ptr()) };
   if cls.is_null() {
      return;
   }
   let pb = unsafe { msg0_ptr(cls, c"generalPasteboard") };
   if pb.is_null() {
      return;
   }
   let f_clear: unsafe extern "C" fn(*mut c_void, *mut c_void) -> isize =
      unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   let _ = unsafe { f_clear(pb, sel(c"clearContents")) };
   let uti = unsafe { rust_to_nsstring("public.utf8-plain-text") };
   let val = unsafe { rust_to_nsstring(text) };
   if !uti.is_null() && !val.is_null() {
      let f_set: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> u8 =
         unsafe { std::mem::transmute(objc_msgSend as *const ()) };
      let _ = unsafe { f_set(pb, sel(c"setString:forType:"), val, uti) };
   }
}

unsafe fn edit_shortcut_for_event(ns_event: *mut c_void, key_code: u16) -> Option<EditShortcut> {
   // SAFETY: `ns_event` is a live `NSEvent*` key-down event.
   let chars_ns = unsafe { msg0_ptr(ns_event, c"charactersIgnoringModifiers") };
   // SAFETY: `chars_ns` is an `NSString*` (or null) from
   // `charactersIgnoringModifiers`.
   let chars = unsafe { nsstring_to_rust(chars_ns) };
   map_edit_shortcut(chars.as_deref(), key_code)
}

unsafe extern "C" fn resign_active_invoke(_block: *const c_void, _note: *mut c_void) {
   let _ = std::panic::catch_unwind(keybinds::clear_all_held_keys);
}

unsafe fn active_key_window() -> *mut c_void {
   // SAFETY: Queries `NSApplication` class on the main thread.
   let app_cls = unsafe { objc_getClass(c"NSApplication".as_ptr()) };
   if app_cls.is_null() {
      return ptr::null_mut();
   }
   // SAFETY: `app_cls` is the live `NSApplication` class responding to
   // `sharedApplication` (`() -> id`) on the main thread.
   let app = unsafe { msg0_ptr(app_cls, c"sharedApplication") };
   if app.is_null() {
      return ptr::null_mut();
   }
   // SAFETY: `app` is the live `NSApplication` singleton responding to
   // `keyWindow` (`() -> id`) on the main thread.
   unsafe { msg0_ptr(app, c"keyWindow") }
}

unsafe extern "C" fn key_down_monitor_invoke(
   _block: *const c_void,
   ns_event: *mut c_void,
) -> *mut c_void {
   if ns_event.is_null() {
      return ns_event;
   }
   std::panic::catch_unwind(|| unsafe {
      let evt_type = msg0_u64(ns_event, c"type");
      if evt_type == NSEVENT_TYPE_OTHER_MOUSE_DOWN {
         // NoMiddleClickPaste: swallow middle mouse button (buttonNumber == 2)
         // when active.
         if msg0_isize(ns_event, c"buttonNumber") == 2
            && super::is_no_middle_click_paste_active()
         {
            return ptr::null_mut();
         }
         return ns_event;
      }
      if evt_type == NSEVENT_TYPE_FLAGS_CHANGED {
         let mods = msg0_u64(ns_event, c"modifierFlags");
         keybinds::handle_os_flags_changed(modifiers_from_macos(mods));
         return ns_event;
      }
      if evt_type == NSEVENT_TYPE_KEY_UP {
         let key_code = msg0_u16(ns_event, c"keyCode");
         if let Some(key) = translate_macos_key_code(key_code) {
            keybinds::handle_os_key_up(key);
         }
         return ns_event;
      }
      if evt_type != NSEVENT_TYPE_KEY_DOWN {
         return ns_event;
      }
      let key_code = msg0_u16(ns_event, c"keyCode");
      let mods = msg0_u64(ns_event, c"modifierFlags");
      let is_repeat = msg0_u8(ns_event, c"isARepeat") != 0;
      let mod_mask = modifiers_from_macos(mods);
      let mapped_key = translate_macos_key_code(key_code);
      if let Some(key) = mapped_key {
         keybinds::record_os_key_down(key, mod_mask);
      } else {
         keybinds::handle_os_flags_changed(mod_mask);
      }
      // NoF1 plugin: swallow unmodified F1 (macOS keyCode 122) across Discord
      // when enabled.
      if should_suppress_f1(key_code, mods, super::is_no_f1_active()) {
         return ptr::null_mut();
      }
      // Only intercept key events directed at the active key window.
      let evt_win = msg0_ptr(ns_event, c"window");
      let key_win = active_key_window();
      let in_key_win = !evt_win.is_null() && !key_win.is_null() && evt_win == key_win;
      // Never capture keystrokes once Phencord Settings is closed; auto-blur
      // any stale focus, then offer allowlisted chords to keybind subscribers.
      if !ensure_settings_open_for_key_event() {
         if !is_repeat && in_key_win {
            if let Some(key) = mapped_key {
               let _ = keybinds::dispatch_os_key_down(KeyChord::new(key, mod_mask));
            }
         }
         return ns_event;
      }
      if !in_key_win {
         return ns_event;
      }

      if !has_any_focus() {
         // Escape closes an open Phencord plugin modal cleanly without closing
         // Discord User Settings.
         if key_code == 53 && crate::gpui::has_open_modal() {
            crate::gpui::close_modal();
            crate::settings::refresh_cached_ui();
            return ptr::null_mut();
         }
         return ns_event;
      }

      let cmd_or_ctrl = (mods & (MOD_CMD | MOD_CTRL)) != 0;

      match key_code {
         // Escape
         53 => {
            let _ = apply_edit(KeyEdit::Escape);
            return ptr::null_mut();
         },
         // Return / Keypad Enter
         36 | 76 => {
            let _ = apply_edit(KeyEdit::Submit);
            return ptr::null_mut();
         },
         // Backspace / Forward Delete
         51 | 117 => {
            let _ = apply_edit(KeyEdit::Backspace { all: cmd_or_ctrl });
            return ptr::null_mut();
         },
         _ => {},
      }

      if cmd_or_ctrl {
         match edit_shortcut_for_event(ns_event, key_code) {
            Some(EditShortcut::SelectAll) => {
               let _ = apply_edit(KeyEdit::SelectAll);
            },
            Some(EditShortcut::Cut) => {
               if let Some(txt) = apply_edit(KeyEdit::Cut) {
                  write_clipboard(&txt);
               }
            },
            Some(EditShortcut::Copy) => {
               if let Some(txt) = apply_edit(KeyEdit::Copy) {
                  write_clipboard(&txt);
               }
            },
            Some(EditShortcut::Paste) => {
               if let Some(clip) = read_clipboard() {
                  let _ = apply_edit(KeyEdit::Paste(clip));
               }
            },
            None => {},
         }
         return ptr::null_mut();
      }

      let chars_ns = msg0_ptr(ns_event, c"characters");
      if let Some(chars) = nsstring_to_rust(chars_ns) {
         let _ = apply_edit(KeyEdit::Insert(chars));
      }
      // Consume key event while focused so typing never leaks to Discord behind
      // our input.
      ptr::null_mut()
   })
   .unwrap_or(ns_event)
}

unsafe fn register_resign_active_observer() {
   // SAFETY: Called on the main queue inside an active autorelease pool.
   let nc_cls = unsafe { objc_getClass(c"NSNotificationCenter".as_ptr()) };
   if nc_cls.is_null() {
      return;
   }
   // SAFETY: `nc_cls` is `NSNotificationCenter`; `defaultCenter` returns `id`.
   let nc = unsafe { msg0_ptr(nc_cls, c"defaultCenter") };
   // SAFETY: Converts a static UTF-8 notification name to an autoreleased `NSString*`.
   let name = unsafe { rust_to_nsstring("NSApplicationDidResignActiveNotification") };
   if nc.is_null() || name.is_null() {
      return;
   }
   // SAFETY: Matches `-[NSNotificationCenter addObserverForName:object:queue:usingBlock:]`
   // (`(id, id, id, block) -> id`) on the main thread.
   let f: unsafe extern "C" fn(
      *mut c_void,
      *mut c_void,
      *mut c_void,
      *mut c_void,
      *mut c_void,
      *const c_void,
   ) -> *mut c_void = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
   // SAFETY: `nc` and `name` are live Objective-C objects in this autorelease
   // pool, `object`/`queue` may be nil, and `RESIGN_ACTIVE_BLOCK` is `'static`
   // with matching `(id) -> void` block signature.
   let observer = unsafe {
      f(
         nc,
         sel(c"addObserverForName:object:queue:usingBlock:"),
         name,
         ptr::null_mut(),
         ptr::null_mut(),
         (&raw const RESIGN_ACTIVE_BLOCK).cast(),
      )
   };
   if observer.is_null() {
      log::warn!("native_input: failed to register NSApplicationDidResignActiveNotification");
   }
}

unsafe extern "C" fn register_monitor_main(_ctx: *mut c_void) {
   let _ = std::panic::catch_unwind(|| unsafe {
      let _pool = AutoreleasePool::new();
      let cls = objc_getClass(c"NSEvent".as_ptr());
      if !cls.is_null() {
         let f: unsafe extern "C" fn(*mut c_void, *mut c_void, u64, *const c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
         let monitor = f(
            cls,
            sel(c"addLocalMonitorForEventsMatchingMask:handler:"),
            NSEVENT_MASK_KEY_DOWN
               | NSEVENT_MASK_KEY_UP
               | NSEVENT_MASK_FLAGS_CHANGED
               | NSEVENT_MASK_OTHER_MOUSE_DOWN,
            (&raw const KEY_DOWN_BLOCK).cast(),
         );
         if !monitor.is_null() {
            log::info!(
               "native_input: installed macOS NSEvent monitor for in-Discord inputs and keybinds"
            );
         }
      }
      register_resign_active_observer();
   });
}

unsafe extern "C" fn refresh_ui_main(_ctx: *mut c_void) {
   let _ = std::panic::catch_unwind(|| {
      crate::settings::refresh_cached_ui();
   });
}

pub fn schedule_ui_refresh() {
   unsafe {
      dispatch_async_f(
         &_dispatch_main_q as *const c_void,
         ptr::null_mut(),
         refresh_ui_main,
      );
   }
}

unsafe extern "C" fn ui_tap_main(_ctx: *mut c_void) {
   let _ = std::panic::catch_unwind(crate::ui_tap::on_ui_thread);
}

pub fn schedule_ui_tap() -> bool {
   // SAFETY: `dispatch_async_f` on the main queue with a static function and no
   // context.
   unsafe {
      dispatch_async_f(
         &_dispatch_main_q as *const c_void,
         ptr::null_mut(),
         ui_tap_main,
      );
   }
   true
}

unsafe extern "C" fn ui_tap_trailing_main(_ctx: *mut c_void) {
   let _ = std::panic::catch_unwind(crate::ui_tap::on_trailing);
}

pub fn schedule_ui_tap_after(delay: std::time::Duration) -> bool {
   const DISPATCH_TIME_NOW: u64 = 0;
   let nanos = i64::try_from(delay.as_nanos()).unwrap_or(i64::MAX);
   // SAFETY: `dispatch_after_f` on the main queue with a static function and no
   // context.
   unsafe {
      dispatch_after_f(
         dispatch_time(DISPATCH_TIME_NOW, nanos),
         &_dispatch_main_q as *const c_void,
         ptr::null_mut(),
         ui_tap_trailing_main,
      );
   }
   true
}

unsafe extern "C" fn actions_main(_ctx: *mut c_void) {
   let _ = std::panic::catch_unwind(crate::actions::on_ui_thread);
}

pub fn schedule_actions() -> bool {
   // SAFETY: `dispatch_async_f` on the main queue with a static function and no
   // context.
   unsafe {
      dispatch_async_f(
         &_dispatch_main_q as *const c_void,
         ptr::null_mut(),
         actions_main,
      );
   }
   true
}

pub fn schedule_actions_after(delay: std::time::Duration) -> bool {
   const DISPATCH_TIME_NOW: u64 = 0;
   let nanos = i64::try_from(delay.as_nanos()).unwrap_or(i64::MAX);
   // SAFETY: `dispatch_after_f` on the main queue with a static function and no
   // context.
   unsafe {
      dispatch_after_f(
         dispatch_time(DISPATCH_TIME_NOW, nanos),
         &_dispatch_main_q as *const c_void,
         ptr::null_mut(),
         actions_main,
      );
   }
   true
}

pub fn install() {
   if INSTALLED.swap(true, Ordering::AcqRel) {
      return;
   }
   unsafe {
      dispatch_async_f(
         &_dispatch_main_q as *const c_void,
         ptr::null_mut(),
         register_monitor_main,
      );
   }
}

#[cfg(test)]
use super::macos_keys::{
   KEY_CODE_F1,
   MOD_OPT,
};
#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;
