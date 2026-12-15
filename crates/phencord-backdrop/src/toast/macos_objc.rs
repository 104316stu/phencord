//! Low-level Objective-C / AppKit FFI helpers for the macOS update toast.

use std::ffi::{c_char, c_void, CStr};
use std::ptr;
use std::sync::OnceLock;

use super::layout::ToastRect;

pub(super) type Id = *mut c_void;
pub(super) type Sel = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct CGPoint {
    pub(super) x: f64,
    pub(super) y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct CGSize {
    pub(super) width: f64,
    pub(super) height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct CGRect {
    pub(super) origin: CGPoint,
    pub(super) size: CGSize,
}

impl From<ToastRect> for CGRect {
    fn from(r: ToastRect) -> Self {
        Self {
            origin: CGPoint { x: r.x, y: r.y },
            size: CGSize {
                width: r.width,
                height: r.height,
            },
        }
    }
}

impl From<CGRect> for ToastRect {
    fn from(r: CGRect) -> Self {
        Self {
            x: r.origin.x,
            y: r.origin.y,
            width: r.size.width,
            height: r.size.height,
        }
    }
}

#[link(name = "AppKit", kind = "framework")]
#[link(name = "objc")]
extern "C" {
    pub(super) fn objc_getClass(name: *const c_char) -> Id;
    pub(super) fn sel_registerName(name: *const c_char) -> Sel;
    pub(super) fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
    pub(super) fn objc_registerClassPair(cls: Id);
    pub(super) fn class_addMethod(
        cls: Id,
        name: Sel,
        imp: *const c_void,
        types: *const c_char,
    ) -> i8;
    #[cfg(test)]
    pub(super) fn class_getMethodImplementation(cls: Id, name: Sel) -> *const c_void;
    pub(super) fn objc_msgSend();
    #[cfg(target_arch = "x86_64")]
    pub(super) fn objc_msgSend_stret();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    pub(super) static _dispatch_main_q: c_void;
    pub(super) fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

#[inline]
pub(super) unsafe fn sel(name: &CStr) -> Sel {
    // SAFETY: `name` is a NUL-terminated C string; `sel_registerName` is thread-safe.
    unsafe { sel_registerName(name.as_ptr()) }
}

#[inline]
pub(super) unsafe fn cls(name: &CStr) -> Id {
    // SAFETY: `name` is a NUL-terminated C string; returns null if class is absent.
    unsafe { objc_getClass(name.as_ptr()) }
}

#[inline]
pub(super) unsafe fn msg_send_rect(obj: Id, selector: Sel) -> CGRect {
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: Caller ensures `obj` responds to `selector` returning `CGRect` (4-f64 HFA).
        let f: unsafe extern "C" fn(Id, Sel) -> CGRect =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, selector) }
    }
    #[cfg(target_arch = "x86_64")]
    {
        let mut out = CGRect::default();
        // SAFETY: Caller ensures `obj` responds to `selector` returning 32-byte `CGRect` (`stret`).
        let f: unsafe extern "C" fn(*mut CGRect, Id, Sel) =
            unsafe { std::mem::transmute(objc_msgSend_stret as *const ()) };
        unsafe { f(&mut out, obj, selector) };
        out
    }
}

macro_rules! msg_send {
    ($obj:expr, $sel:expr => $ret:ty) => {{
        let f: unsafe extern "C" fn($crate::toast::macos_objc::Id, $crate::toast::macos_objc::Sel) -> $ret =
            std::mem::transmute($crate::toast::macos_objc::objc_msgSend as *const ());
        f($obj, $sel)
    }};
    ($obj:expr, $sel:expr; $(($arg:expr, $ty:ty)),+ => $ret:ty) => {{
        let f: unsafe extern "C" fn($crate::toast::macos_objc::Id, $crate::toast::macos_objc::Sel, $($ty),+) -> $ret =
            std::mem::transmute($crate::toast::macos_objc::objc_msgSend as *const ());
        f($obj, $sel, $($arg),+)
    }};
}
pub(super) use msg_send;

pub(super) struct AutoreleasePool(*mut c_void);

impl AutoreleasePool {
    /// # Safety
    /// Must be dropped in LIFO order on the same thread that created it.
    #[inline]
    pub(super) unsafe fn new() -> Self {
        // SAFETY: Paired with `objc_autoreleasePoolPop` in `Drop` on the same thread.
        Self(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for AutoreleasePool {
    fn drop(&mut self) {
        // SAFETY: `self.0` was returned by `objc_autoreleasePoolPush` on this thread.
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

pub(super) unsafe fn ns_str(s: &CStr) -> Id {
    // SAFETY: `s` is NUL-terminated UTF-8 and caller holds an active autorelease pool.
    unsafe {
        let cls_str = cls(c"NSString");
        msg_send!(cls_str, sel(c"stringWithUTF8String:"); (s.as_ptr(), *const c_char) => Id)
    }
}

/// Queries the visible frame of `NSScreen.mainScreen`, falling back to `NSScreen.screens.firstObject`.
///
/// # Safety
/// Must be called on the main queue inside an active `AutoreleasePool`.
pub(super) unsafe fn fallback_screen_visible_frame() -> Option<ToastRect> {
    // SAFETY: `NSScreen` class methods are invoked on the main queue inside an autorelease pool.
    unsafe {
        let screen_cls = cls(c"NSScreen");
        if screen_cls.is_null() {
            return None;
        }
        let mut screen: Id = msg_send!(screen_cls, sel(c"mainScreen") => Id);
        if screen.is_null() {
            let screens: Id = msg_send!(screen_cls, sel(c"screens") => Id);
            if !screens.is_null() {
                screen = msg_send!(screens, sel(c"firstObject") => Id);
            }
        }
        if screen.is_null() {
            return None;
        }
        let rect: ToastRect = msg_send_rect(screen, sel(c"visibleFrame")).into();
        rect.is_valid().then_some(rect)
    }
}

#[cfg(target_arch = "aarch64")]
const ACCEPTS_FIRST_MOUSE_TYPES: &CStr = c"B@:@";
#[cfg(not(target_arch = "aarch64"))]
const ACCEPTS_FIRST_MOUSE_TYPES: &CStr = c"c@:@";

extern "C" fn accepts_first_mouse(_this: Id, _cmd: Sel, _event: Id) -> i8 {
    1
}

static CLICK_VIEW_CLASS: OnceLock<usize> = OnceLock::new();

/// Registers (once) a transparent `NSView` subclass that accepts first-click events even while
/// Discord is inactive/hidden and invokes `mouse_down_imp` to dismiss the toast cleanly.
///
/// # Safety
/// Must be called on the main queue.
pub(super) unsafe fn click_view_class(mouse_down_imp: extern "C" fn(Id, Sel, Id)) -> Id {
    let raw = *CLICK_VIEW_CLASS.get_or_init(|| {
        // SAFETY: Registers `PhencordToastClickView : NSView` once with valid ObjC method types.
        unsafe {
            let existing = cls(c"PhencordToastClickView");
            if !existing.is_null() {
                return existing as usize;
            }
            let super_cls = cls(c"NSView");
            if super_cls.is_null() {
                return 0;
            }
            let pair = objc_allocateClassPair(super_cls, c"PhencordToastClickView".as_ptr(), 0);
            if pair.is_null() {
                return 0;
            }
            let _ = class_addMethod(
                pair,
                sel(c"acceptsFirstMouse:"),
                accepts_first_mouse as *const c_void,
                ACCEPTS_FIRST_MOUSE_TYPES.as_ptr(),
            );
            let _ = class_addMethod(
                pair,
                sel(c"mouseDown:"),
                mouse_down_imp as *const c_void,
                c"v@:@".as_ptr(),
            );
            objc_registerClassPair(pair);
            pair as usize
        }
    });
    if raw == 0 {
        ptr::null_mut()
    } else {
        raw as Id
    }
}
