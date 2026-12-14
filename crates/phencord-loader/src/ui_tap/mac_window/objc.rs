//! A fake `NSApp`: windows with their delegates and retain counts.

use std::cell::RefCell;
use std::collections::HashMap;

use super::Id;

thread_local! {
    /// `NSApp.windows` and the delegate of each.
    pub(super) static WINDOWS: RefCell<Vec<(Id, Id)>> = const { RefCell::new(Vec::new()) };
    /// Retains not yet released, by window.
    pub(super) static RETAINED: RefCell<HashMap<usize, i32>> = RefCell::new(HashMap::new());
}

pub(super) fn windows() -> Vec<Id> {
    WINDOWS.with_borrow(|w| w.iter().map(|&(window, _)| window).collect())
}

pub(super) fn delegate(window: Id) -> Id {
    WINDOWS.with_borrow(|w| {
        w.iter()
            .find(|&&(candidate, _)| candidate == window)
            .map_or(std::ptr::null_mut(), |&(_, delegate)| delegate)
    })
}

pub(super) fn retain(window: Id) {
    RETAINED.with_borrow_mut(|r| *r.entry(window as usize).or_default() += 1);
}

pub(super) fn release(window: Id) {
    RETAINED.with_borrow_mut(|r| *r.entry(window as usize).or_default() -= 1);
}
