//! The `request_refresh` / `on_ui_thread` pair with the message and the window refresh faked.

use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{
    forget_window, host_window_changed, on_ui_thread, request_refresh, MAIN_WINDOW,
    MAX_REFRESH_RETRIES, REFRESH_PENDING, REFRESH_RETRIES,
};

const WINDOW: usize = 0x1000;

static LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    /// `Some(posted)` replaces `native_input::schedule_ui_tap`.
    static POST: Cell<Option<bool>> = const { Cell::new(None) };
    static POSTS: Cell<u32> = const { Cell::new(0) };
    /// `Some(done)` replaces `settings::refresh_host_window`.
    static RELAYOUT: Cell<Option<bool>> = const { Cell::new(None) };
    static RELAYOUTS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn fake_post() -> Option<bool> {
    let posted = POST.get()?;
    POSTS.set(POSTS.get() + 1);
    Some(posted)
}

pub(super) fn fake_relayout(window: usize) -> Option<bool> {
    let done = RELAYOUT.get()?;
    RELAYOUTS.with_borrow_mut(|r| r.push(window));
    Some(done)
}

/// Serializes the UI tap's global state and starts every test from a clean one. `post` and
/// `relayout` fake the message and the window refresh, `None` keeps the real ones.
pub(crate) fn setup(post: Option<bool>, relayout: Option<bool>) -> MutexGuard<'static, ()> {
    let guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    MAIN_WINDOW.store(0, Ordering::Release);
    REFRESH_PENDING.store(false, Ordering::Release);
    REFRESH_RETRIES.store(0, Ordering::Release);
    crate::ui_tap::WANTED.store(false, Ordering::Release);
    crate::ui_tap::SYNC_DEFERRED.store(false, Ordering::Release);
    crate::ui_tap::ACTIVE.store(false, Ordering::Release);
    *crate::ui_tap::TABLE
        .write()
        .unwrap_or_else(PoisonError::into_inner) = None;
    POST.set(post);
    POSTS.set(0);
    RELAYOUT.set(relayout);
    RELAYOUTS.with_borrow_mut(Vec::clear);
    guard
}

/// `Some(posted)` fakes the message from now on, `None` posts for real.
pub(crate) fn set_post(post: Option<bool>) {
    POST.set(post);
}

pub(crate) fn set_main_window(window: usize) {
    MAIN_WINDOW.store(window, Ordering::Release);
}

/// Windows the fake refresh was asked to lay out, emptied.
pub(crate) fn take_relayouts() -> Vec<usize> {
    RELAYOUTS.with_borrow_mut(std::mem::take)
}

/// Messages posted through the fake since `setup`.
pub(crate) fn posts() -> u32 {
    POSTS.get()
}

/// Delivers the posted messages the way the UI thread would, until none is left.
fn deliver() {
    for _ in 0..=MAX_REFRESH_RETRIES + 1 {
        if !REFRESH_PENDING.load(Ordering::Acquire) {
            return;
        }
        on_ui_thread();
    }
    panic!("the request never stopped");
}

#[test]
fn a_request_no_message_carries_does_not_block_later_ones() {
    let _g = setup(Some(false), Some(true));
    set_main_window(WINDOW);
    request_refresh();
    assert_eq!(posts(), 1);
    POST.set(Some(true));
    request_refresh();
    assert_eq!(posts(), 2, "the dropped request must not stay pending");
    deliver();
    assert_eq!(take_relayouts(), [WINDOW]);
}

#[test]
fn requests_waiting_for_one_message_get_one_relayout() {
    let _g = setup(Some(true), Some(true));
    set_main_window(WINDOW);
    request_refresh();
    request_refresh();
    assert_eq!(posts(), 1);
    on_ui_thread();
    assert_eq!(take_relayouts(), [WINDOW]);
    on_ui_thread();
    assert!(take_relayouts().is_empty(), "a second message has nothing to do");
    request_refresh();
    assert_eq!(posts(), 2);
}

#[test]
fn nothing_is_requested_before_the_main_window_is_known() {
    let _g = setup(Some(true), Some(true));
    request_refresh();
    assert_eq!(posts(), 0);
    on_ui_thread();
    assert!(take_relayouts().is_empty());
}

#[test]
fn a_busy_window_is_retried_a_bounded_number_of_times() {
    let _g = setup(Some(true), Some(false));
    set_main_window(WINDOW);
    request_refresh();
    deliver();
    assert_eq!(take_relayouts().len(), MAX_REFRESH_RETRIES as usize + 1);
    let before = posts();
    RELAYOUT.set(Some(true));
    request_refresh();
    assert_eq!(posts(), before + 1, "a given-up request must not stay pending");
    deliver();
    assert_eq!(take_relayouts(), [WINDOW]);
}

#[test]
fn a_retry_that_cannot_be_posted_does_not_block_later_requests() {
    let _g = setup(Some(true), Some(false));
    set_main_window(WINDOW);
    request_refresh();
    POST.set(Some(false));
    on_ui_thread();
    assert_eq!(posts(), 2, "the retry was attempted");
    POST.set(Some(true));
    RELAYOUT.set(Some(true));
    take_relayouts();
    request_refresh();
    assert_eq!(posts(), 3);
    deliver();
    assert_eq!(take_relayouts(), [WINDOW]);
}

#[test]
fn a_destroyed_host_window_takes_its_request_along() {
    let _g = setup(Some(true), Some(true));
    set_main_window(WINDOW);
    request_refresh();
    forget_window();
    assert_eq!(MAIN_WINDOW.load(Ordering::Acquire), 0);
    set_main_window(WINDOW);
    request_refresh();
    assert_eq!(posts(), 2, "the lost request must not stay pending");
    deliver();
    assert_eq!(take_relayouts(), [WINDOW]);
}

#[test]
fn a_new_host_window_gets_the_pending_request_again() {
    let _g = setup(Some(true), Some(true));
    set_main_window(WINDOW);
    host_window_changed();
    assert_eq!(posts(), 0, "nothing pending, nothing to post");
    request_refresh();
    host_window_changed();
    assert_eq!(posts(), 2);
    deliver();
    assert_eq!(take_relayouts(), [WINDOW]);
}
