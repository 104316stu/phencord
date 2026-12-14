//! `remember` / `alive` / `forget` against the fake `NSApp`.

use std::ptr;

use super::objc::{RETAINED, WINDOWS};
use super::{alive, forget, remember, Id, SEEN};

fn id(n: usize) -> Id {
    n as Id
}

/// A fresh fake `NSApp` with `windows` (window, delegate) and nothing remembered or retained.
fn app(windows: &[(usize, usize)]) {
    SEEN.with_borrow_mut(Vec::clear);
    RETAINED.with_borrow_mut(|r| r.clear());
    WINDOWS.set(windows.iter().map(|&(w, d)| (id(w), id(d))).collect());
}

fn set_delegate(window: usize, delegate: Id) {
    WINDOWS.with_borrow_mut(|w| {
        for entry in w.iter_mut().filter(|e| e.0 == id(window)) {
            entry.1 = delegate;
        }
    });
}

fn retains(window: usize) -> i32 {
    RETAINED.with_borrow(|r| r.get(&window).copied().unwrap_or(0))
}

#[test]
fn only_windows_that_are_their_own_delegate_count() {
    // A GPUI window, one without delegate and one with another delegate.
    app(&[(1, 1), (2, 0), (3, 9)]);
    remember();
    assert_eq!((retains(1), retains(2), retains(3)), (1, 0, 0));
    assert!(alive());
    // Only the GPUI window decides.
    set_delegate(3, ptr::null_mut());
    assert!(alive());
    forget();
}

#[test]
fn a_gpui_window_dropped_since_fails_the_check() {
    app(&[(1, 1), (2, 2)]);
    remember();
    set_delegate(2, ptr::null_mut());
    assert!(!alive());
    forget();
}

#[test]
fn nothing_remembered_proves_nothing() {
    app(&[(2, 0)]);
    assert!(!alive(), "before remembering");
    remember();
    assert!(!alive(), "no GPUI window");
    forget();
}

#[test]
fn remembered_windows_are_released_once() {
    app(&[(1, 1)]);
    remember();
    remember();
    assert_eq!(retains(1), 1, "the earlier ones are released first");
    forget();
    forget();
    assert_eq!(retains(1), 0);
    assert!(!alive(), "forgotten");
}
