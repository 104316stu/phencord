//! The `request_refresh` / `on_ui_thread` pair with the message, the timer and the window refresh
//! faked.

use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::{
    forget_window, host_window_changed, learned, on_trailing, on_ui_thread, request_refresh,
    LAST_LEARNED, LEARN_REFRESH_GAP, MAIN_WINDOW, MAX_REFRESH_RETRIES, REFRESH_PENDING,
    REFRESH_RETRIES, TRAILING,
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
    /// `Some(set)` replaces `native_input::schedule_ui_tap_after`.
    static TIMER: Cell<Option<bool>> = const { Cell::new(None) };
    static TIMERS: RefCell<Vec<Duration>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn fake_post_after(delay: Duration) -> Option<bool> {
    let set = TIMER.get()?;
    TIMERS.with_borrow_mut(|t| t.push(delay));
    Some(set)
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

/// Serializes the UI tap's global state and starts every test from a clean one. `post` fakes the
/// message and the timer, `relayout` the window refresh; `None` keeps the real ones.
pub(crate) fn setup(post: Option<bool>, relayout: Option<bool>) -> MutexGuard<'static, ()> {
    let guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    MAIN_WINDOW.store(0, Ordering::Release);
    REFRESH_PENDING.store(false, Ordering::Release);
    REFRESH_RETRIES.store(0, Ordering::Release);
    TRAILING.store(false, Ordering::Release);
    LAST_LEARNED.set(None);
    TIMER.set(post);
    TIMERS.with_borrow_mut(Vec::clear);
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

/// `Some(set)` fakes the timer from now on.
fn set_timer(set: Option<bool>) {
    TIMER.set(set);
}

/// Delays of the timers asked for, emptied.
fn take_timers() -> Vec<Duration> {
    TIMERS.with_borrow_mut(std::mem::take)
}

/// The UI thread learned a container at `now`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn learned_at(now: Instant) {
    learned(now);
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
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
    assert!(
        take_relayouts().is_empty(),
        "a second message has nothing to do"
    );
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
    assert_eq!(
        posts(),
        before + 1,
        "a given-up request must not stay pending"
    );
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

#[test]
fn learned_containers_get_a_relayout_now_and_one_at_the_end_of_the_gap() {
    let _g = setup(Some(true), Some(true));
    set_main_window(WINDOW);
    let t0 = Instant::now();
    learned(t0);
    deliver();
    assert_eq!(take_relayouts(), [WINDOW], "the first one at once");
    learned(t0 + ms(50));
    learned(t0 + ms(100));
    deliver();
    assert!(take_relayouts().is_empty(), "inside the gap");
    assert_eq!(take_timers(), [ms(200)], "one timer for the end of the gap");
    on_trailing(t0 + ms(250));
    deliver();
    assert_eq!(take_relayouts(), [WINDOW], "at the end of the gap");
    learned(t0 + ms(300));
    assert_eq!(take_timers(), [ms(200)], "a new gap starts with it");
    on_trailing(t0 + ms(500));
    deliver();
    learned(t0 + ms(800));
    deliver();
    assert_eq!(take_relayouts(), [WINDOW, WINDOW]);
    assert!(take_timers().is_empty());
}

#[test]
fn a_trailing_relayout_without_a_timer_does_not_block_later_ones() {
    let _g = setup(Some(true), Some(true));
    set_main_window(WINDOW);
    let t0 = Instant::now();
    learned(t0);
    set_timer(Some(false));
    learned(t0 + ms(50));
    set_timer(Some(true));
    learned(t0 + ms(60));
    assert_eq!(take_timers(), [ms(200), ms(190)]);
}

#[test]
fn a_destroyed_host_window_takes_its_timer_along() {
    let _g = setup(Some(true), Some(true));
    set_main_window(WINDOW);
    let t0 = Instant::now();
    learned(t0);
    deliver();
    learned(t0 + ms(50));
    forget_window();
    set_main_window(WINDOW);
    on_trailing(t0 + ms(250));
    deliver();
    assert_eq!(take_relayouts(), [WINDOW], "the timer died with the window");
    learned(t0 + ms(100));
    assert_eq!(
        take_timers(),
        [ms(200), ms(150)],
        "the next one gets a timer again"
    );
}

#[test]
fn a_new_host_window_gets_the_timer_again() {
    let _g = setup(Some(true), Some(true));
    set_main_window(WINDOW);
    let t0 = Instant::now();
    learned(t0);
    learned(t0 + ms(50));
    host_window_changed();
    assert_eq!(take_timers(), [ms(200), LEARN_REFRESH_GAP]);
    host_window_changed();
    on_trailing(t0 + ms(300));
    host_window_changed();
    assert_eq!(take_timers(), [LEARN_REFRESH_GAP], "nothing left to time");
}
