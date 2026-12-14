//! Thread-safe UI-thread job queue for Discord actions.
//!
//! Any thread may enqueue a job. Jobs drain on Discord's UI thread (via `WM_APP + 0x41A` on
//! Windows or `dispatch_async_f` on `_dispatch_main_q` on macOS) strictly when `[App - 8] == 0`,
//! re-posting automatically whenever Discord is inside an active borrow. Linux has no UI-thread
//! post, so enqueueing is a logged no-op there.

use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};

use super::app;

pub(super) type Job = Box<dyn FnOnce() + Send + 'static>;

/// Hard cap on pending actions to bound memory under pathological burst loads.
const MAX_QUEUE_LEN: usize = 4096;
/// Maximum jobs executed per UI message pump tick so bursts never stall typing or scrolling.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", test)), allow(dead_code))]
const MAX_JOBS_PER_TICK: usize = 64;

static QUEUE: LazyLock<Mutex<VecDeque<Job>>> = LazyLock::new(|| Mutex::new(VecDeque::new()));
static SCHEDULED: AtomicBool = AtomicBool::new(false);
static WAITING_FOR_APP: AtomicBool = AtomicBool::new(false);
static WAITING_FOR_POST: AtomicBool = AtomicBool::new(false);
static RETRY_SCHEDULE: AtomicBool = AtomicBool::new(false);
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", test)), allow(dead_code))]
static BUSY_REPOSTS: AtomicU64 = AtomicU64::new(0);
static LOGGED_LINUX_UNSUPPORTED: AtomicBool = AtomicBool::new(false);

fn is_platform_supported() -> bool {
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

/// Enqueues `job` to run on Discord's UI thread when `[App - 8] == 0`.
/// Returns `false` if unsupported on this OS or if the queue is full.
pub(super) fn enqueue(job: Job) -> bool {
    if !is_platform_supported() {
        if !LOGGED_LINUX_UNSUPPORTED.swap(true, Ordering::AcqRel) {
            log::warn!("actions: UI-thread dispatch is unavailable on this platform; actions are no-ops");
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
    }
    schedule_drain();
    true
}

/// Ensures one UI-thread wakeup is in flight for queued jobs.
pub(super) fn schedule_drain() {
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

/// Called from `app::record_app_ptr` once `&App` is known; kicks any jobs queued at startup.
pub(super) fn notify_app_ready() {
    if WAITING_FOR_APP.swap(false, Ordering::AcqRel) {
        schedule_drain();
    }
}

/// Called on Windows when the host window subclass attaches; retries any early unposted wakeups.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn on_host_window_changed() {
    let was_waiting = WAITING_FOR_POST.swap(false, Ordering::SeqCst);
    if was_waiting || !is_empty() {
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

/// Runs on Discord's UI thread from `WM_APP + 0x41A` (Windows) or `dispatch_async_f` (macOS).
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", test)), allow(dead_code))]
pub(crate) fn on_ui_thread() {
    // Clear `SCHEDULED` before checking the queue so any concurrent `enqueue` posts a fresh wakeup.
    SCHEDULED.store(false, Ordering::Release);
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
        schedule_drain();
        return;
    }

    let mut ran = 0usize;
    while ran < MAX_JOBS_PER_TICK {
        if app::borrow_flag(app) != 0 {
            BUSY_REPOSTS.fetch_add(1, Ordering::Relaxed);
            break;
        }
        let job = {
            let mut q = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
            q.pop_front()
        };
        let Some(job) = job else {
            break;
        };
        let _ = panic::catch_unwind(AssertUnwindSafe(job));
        ran += 1;
    }

    if !is_empty() {
        schedule_drain();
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
    SCHEDULED.store(false, Ordering::Release);
    WAITING_FOR_APP.store(false, Ordering::Release);
    WAITING_FOR_POST.store(false, Ordering::Release);
    RETRY_SCHEDULE.store(false, Ordering::Release);
    BUSY_REPOSTS.store(0, Ordering::Release);
}
