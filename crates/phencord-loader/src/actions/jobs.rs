//! Thread-safe UI-thread job queue for Discord actions.
//!
//! Any thread may enqueue a job. Jobs drain on Discord's UI thread (via `WM_APP + 0x41A` on
//! Windows or `dispatch_async_f` on `_dispatch_main_q` on macOS) strictly when `[App - 8] == 0`.
//! When `[App - 8] != 0`, drain backs off via a one-shot timer (~16 ms) instead of immediate
//! re-posting so a held borrow never spins the message pump. Host-window changes and a per-frame
//! watchdog in `record_app_ptr` guarantee no wakeup is ever lost for good.

#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use super::app;

pub(super) type Job = Box<dyn FnOnce() + Send + 'static>;

/// Hard cap on pending actions to bound memory under pathological burst loads.
pub(super) const MAX_QUEUE_LEN: usize = 4096;
/// Maximum jobs executed per UI message pump tick so bursts never stall typing or scrolling.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", test)), allow(dead_code))]
const MAX_JOBS_PER_TICK: usize = 64;
/// Delay before retrying when `[App - 8] != 0` (~1 frame) to prevent message-pump busy loops.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", test)), allow(dead_code))]
pub(super) const BUSY_BACKOFF_DELAY: Duration = Duration::from_millis(16);
/// Frames a non-empty scheduled queue may wait before the `record_app_ptr` watchdog re-posts.
pub(super) const WATCHDOG_STALL_FRAMES: u32 = 4;

static QUEUE: LazyLock<Mutex<VecDeque<Job>>> = LazyLock::new(|| Mutex::new(VecDeque::new()));
static PENDING_COUNT: AtomicUsize = AtomicUsize::new(0);
static SCHEDULED: AtomicBool = AtomicBool::new(false);
static BACKOFF_ARMED: AtomicBool = AtomicBool::new(false);
static WAITING_FOR_APP: AtomicBool = AtomicBool::new(false);
static WAITING_FOR_POST: AtomicBool = AtomicBool::new(false);
static RETRY_SCHEDULE: AtomicBool = AtomicBool::new(false);
static STALLED_FRAMES: AtomicU32 = AtomicU32::new(0);
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", test)), allow(dead_code))]
static BUSY_REPOSTS: AtomicU64 = AtomicU64::new(0);
static LOGGED_LINUX_UNSUPPORTED: AtomicBool = AtomicBool::new(false);

fn is_platform_supported() -> bool {
    #[cfg(test)]
    if let Some(forced) = super::tests::forced_platform_supported() {
        return forced;
    }
    #[cfg(test)]
    if super::tests::has_fake_post() {
        return true;
    }
    cfg!(any(target_os = "windows", target_os = "macos"))
}

fn post_wakeup() -> bool {
    #[cfg(test)]
    if let Some(res) = super::tests::fake_post() {
        return res;
    }
    crate::native_input::schedule_actions()
}

#[cfg_attr(not(any(target_os = "macos", target_os = "windows", test)), allow(dead_code))]
fn post_wakeup_after(delay: Duration) -> bool {
    #[cfg(test)]
    if let Some(res) = super::tests::fake_post_after(delay) {
        return res;
    }
    crate::native_input::schedule_actions_after(delay)
}

/// Enqueues `job` to run on Discord's UI thread when `[App - 8] == 0`.
/// Returns `false` if unsupported on this OS or if the queue is full.
pub(super) fn enqueue(job: Job) -> bool {
    if !is_platform_supported() {
        if !LOGGED_LINUX_UNSUPPORTED.swap(true, Ordering::AcqRel) {
            log::warn!(
                "actions: UI-thread dispatch is unavailable on this platform; actions are no-ops"
            );
        }
        return false;
    }
    {
        let mut q = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
        if q.len() >= MAX_QUEUE_LEN {
            log::warn!("actions: job queue full ({MAX_QUEUE_LEN}); dropping action");
            return false;
        }
        q.push_back(job);
        PENDING_COUNT.store(q.len(), Ordering::Release);
    }
    schedule_drain();
    true
}

/// Ensures at most one immediate UI-thread wakeup is in flight for queued jobs.
/// When a busy-borrow back-off timer is already armed, waits for that timer instead of spamming.
pub(super) fn schedule_drain() {
    if BACKOFF_ARMED.load(Ordering::Acquire) {
        return;
    }
    loop {
        if SCHEDULED.swap(true, Ordering::SeqCst) {
            return;
        }
        RETRY_SCHEDULE.store(false, Ordering::SeqCst);
        if post_wakeup() {
            return;
        }
        WAITING_FOR_POST.store(true, Ordering::SeqCst);
        SCHEDULED.store(false, Ordering::SeqCst);
        if !RETRY_SCHEDULE.swap(false, Ordering::SeqCst) {
            return;
        }
    }
}

/// Arms one delayed retry after [`BUSY_BACKOFF_DELAY`] while `[App - 8] != 0`.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", test)), allow(dead_code))]
fn schedule_backoff() {
    if BACKOFF_ARMED.swap(true, Ordering::SeqCst) {
        return;
    }
    if !post_wakeup_after(BUSY_BACKOFF_DELAY) {
        BACKOFF_ARMED.store(false, Ordering::SeqCst);
        WAITING_FOR_POST.store(true, Ordering::SeqCst);
    }
}

/// Called from `app::record_app_ptr` once `&App` is known; kicks any jobs queued at startup
/// and runs the per-frame lost-wakeup watchdog on the UI thread.
pub(super) fn on_frame_tick() {
    if WAITING_FOR_APP.swap(false, Ordering::AcqRel) {
        schedule_drain();
    }
    if PENDING_COUNT.load(Ordering::Acquire) == 0 {
        STALLED_FRAMES.store(0, Ordering::Relaxed);
        return;
    }
    crate::native_input::ensure_actions_window_on_ui_thread();
    if WAITING_FOR_POST.swap(false, Ordering::SeqCst) {
        STALLED_FRAMES.store(0, Ordering::Relaxed);
        schedule_drain();
        return;
    }
    if BACKOFF_ARMED.load(Ordering::Acquire) {
        STALLED_FRAMES.store(0, Ordering::Relaxed);
        return;
    }
    if SCHEDULED.load(Ordering::Acquire) {
        let stalled = STALLED_FRAMES.fetch_add(1, Ordering::AcqRel) + 1;
        if stalled >= WATCHDOG_STALL_FRAMES {
            STALLED_FRAMES.store(0, Ordering::Release);
            SCHEDULED.store(false, Ordering::SeqCst);
            schedule_drain();
        }
    } else {
        STALLED_FRAMES.store(0, Ordering::Relaxed);
        schedule_drain();
    }
}

/// Called on Windows when a host window attaches or is destroyed; clears any stuck `SCHEDULED` /
/// `BACKOFF_ARMED` flag so a message posted to an old or destroyed window is never lost for good.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn on_host_window_changed() {
    let was_waiting = WAITING_FOR_POST.swap(false, Ordering::SeqCst);
    if was_waiting || !is_empty() {
        SCHEDULED.store(false, Ordering::SeqCst);
        BACKOFF_ARMED.store(false, Ordering::SeqCst);
        STALLED_FRAMES.store(0, Ordering::Release);
        RETRY_SCHEDULE.store(true, Ordering::SeqCst);
        schedule_drain();
    }
}

fn is_empty() -> bool {
    QUEUE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_empty()
}

/// Runs on Discord's UI thread from `WM_APP + 0x41A` / back-off timer (Windows) or
/// `dispatch_async_f` / `dispatch_after_f` (macOS).
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", test)), allow(dead_code))]
pub(crate) fn on_ui_thread() {
    // Clear scheduling flags before inspecting the queue so concurrent enqueues always wake us.
    SCHEDULED.store(false, Ordering::SeqCst);
    BACKOFF_ARMED.store(false, Ordering::SeqCst);
    STALLED_FRAMES.store(0, Ordering::Release);
    if is_empty() {
        return;
    }
    let Some(app) = app::app_ptr() else {
        WAITING_FOR_APP.store(true, Ordering::Release);
        if app::app_ptr().is_some() && WAITING_FOR_APP.swap(false, Ordering::AcqRel) {
            schedule_drain();
        }
        return;
    };
    if app::borrow_flag(app) != 0 {
        BUSY_REPOSTS.fetch_add(1, Ordering::Relaxed);
        schedule_backoff();
        return;
    }

    let mut ran = 0usize;
    let mut hit_busy = false;
    while ran < MAX_JOBS_PER_TICK {
        if app::borrow_flag(app) != 0 {
            BUSY_REPOSTS.fetch_add(1, Ordering::Relaxed);
            hit_busy = true;
            break;
        }
        let job = {
            let mut q = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
            let next = q.pop_front();
            PENDING_COUNT.store(q.len(), Ordering::Release);
            next
        };
        let Some(job) = job else {
            break;
        };
        let _ = panic::catch_unwind(AssertUnwindSafe(job));
        ran += 1;
    }

    if !is_empty() {
        if hit_busy {
            schedule_backoff();
        } else {
            schedule_drain();
        }
    }
}

#[cfg(test)]
pub(super) fn busy_reposts() -> u64 {
    BUSY_REPOSTS.load(Ordering::Acquire)
}

#[cfg(test)]
pub(super) fn pending_len() -> usize {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner).len()
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner).clear();
    PENDING_COUNT.store(0, Ordering::Release);
    SCHEDULED.store(false, Ordering::Release);
    BACKOFF_ARMED.store(false, Ordering::Release);
    WAITING_FOR_APP.store(false, Ordering::Release);
    WAITING_FOR_POST.store(false, Ordering::Release);
    RETRY_SCHEDULE.store(false, Ordering::Release);
    STALLED_FRAMES.store(0, Ordering::Release);
    BUSY_REPOSTS.store(0, Ordering::Release);
    LOGGED_LINUX_UNSUPPORTED.store(false, Ordering::Release);
}
