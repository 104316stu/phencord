//! macOS: whether the `gpui::Window` the UI tap last saw laid out still exists.
//!
//! GPUI makes each `NSWindow` it opens its own delegate (`MacWindow::open`), and `MacWindow::drop`,
//! which runs while its `gpui::Window` is dropped, sets that delegate to nil. A window being laid
//! out is alive, so its `NSWindow` is among those of `NSApp` that are their own delegate. Keeping
//! all of those retained and finding every one still its own delegate later proves that none of
//! their `gpui::Window`s was dropped in between, the laid out one included, without knowing which
//! it is. A closed or replaced window fails the check, and so does any other GPUI window closed
//! meanwhile; the UI tap then waits until it sees the main window again.

use std::cell::RefCell;
use std::ffi::c_void;

type Id = *mut c_void;

thread_local! {
    /// GPUI's windows when the main window was seen, retained.
    static SEEN: RefCell<Vec<Id>> = const { RefCell::new(Vec::new()) };
}

/// On the UI thread, while a window of GPUI is laid out: remembers GPUI's windows.
pub(super) fn remember() {
    forget();
    let windows: Vec<Id> = objc::windows()
        .into_iter()
        .filter(|&w| objc::delegate(w) == w)
        .collect();
    for &w in &windows {
        objc::retain(w);
    }
    SEEN.set(windows);
}

/// On the UI thread: whether none of the windows remembered was dropped since.
pub(super) fn alive() -> bool {
    SEEN.with_borrow(|seen| !seen.is_empty() && seen.iter().all(|&w| objc::delegate(w) == w))
}

/// On the UI thread: releases the windows remembered.
pub(super) fn forget() {
    for w in SEEN.take() {
        objc::release(w);
    }
}

#[cfg(not(test))]
mod objc {
    use std::ffi::{c_char, CStr};

    use super::Id;

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_msgSend();
        fn objc_retain(object: Id) -> Id;
        fn objc_release(object: Id);
    }

    /// `[object selector]` for a selector without arguments that returns an object.
    fn send(object: Id, selector: &CStr) -> Id {
        if object.is_null() {
            return object;
        }
        // SAFETY: `object` is a live Objective-C object on the main thread and `selector` takes no
        // arguments and returns an object, matching the transmuted signature.
        unsafe {
            let f: unsafe extern "C" fn(Id, Id) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            f(object, sel_registerName(selector.as_ptr()))
        }
    }

    /// `NSApp.windows`.
    pub(super) fn windows() -> Vec<Id> {
        // SAFETY: looks up a class by its NUL-terminated name.
        let class = unsafe { objc_getClass(c"NSApplication".as_ptr()) };
        let list = send(send(class, c"sharedApplication"), c"windows");
        if list.is_null() {
            return Vec::new();
        }
        // SAFETY: `list` is an `NSArray`; `count` returns an `NSUInteger` and `objectAtIndex:`
        // takes one below it and returns the element.
        unsafe {
            let count: unsafe extern "C" fn(Id, Id) -> usize =
                std::mem::transmute(objc_msgSend as *const ());
            let at: unsafe extern "C" fn(Id, Id, usize) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let n = count(list, sel_registerName(c"count".as_ptr()));
            let sel = sel_registerName(c"objectAtIndex:".as_ptr());
            (0..n).map(|i| at(list, sel, i)).collect()
        }
    }

    pub(super) fn delegate(window: Id) -> Id {
        send(window, c"delegate")
    }

    pub(super) fn retain(window: Id) {
        // SAFETY: `window` came from `NSApp.windows` and is alive.
        let _ = unsafe { objc_retain(window) };
    }

    pub(super) fn release(window: Id) {
        // SAFETY: balances the `retain` of `remember`.
        unsafe { objc_release(window) };
    }
}

#[cfg(test)]
mod objc;

#[cfg(test)]
mod tests;
