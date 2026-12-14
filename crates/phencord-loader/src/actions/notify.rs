//! One-view cached GPUI repaint (`App::notify` inside the App update wrapper, R27).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};

use super::{app, jobs};

const MAX_PENDING_VIEWS: usize = 256;

static PENDING_VIEWS: LazyLock<Mutex<Vec<u64>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static FLUSH_QUEUED: AtomicBool = AtomicBool::new(false);

/// Schedules a coalesced `App::notify(app, view as u32, (view >> 32) as u32)` on the UI thread
/// inside an App update wrapper so only that cached view re-lays out on the next frame.
pub(crate) fn notify_view(view: u64) {
    if view == 0 {
        return;
    }
    let Some(addrs) = app::addrs() else {
        log::warn!("actions: notify_view skipped (scanner addresses not initialized)");
        return;
    };
    if !addrs.has_update_wrapper() || addrs.app_notify.is_none() {
        log::warn!("actions: notify_view skipped (missing scanner addresses)");
        return;
    }
    {
        let mut views = PENDING_VIEWS.lock().unwrap_or_else(PoisonError::into_inner);
        if !views.contains(&view) && views.len() < MAX_PENDING_VIEWS {
            views.push(view);
        }
    }
    if FLUSH_QUEUED.swap(true, Ordering::AcqRel) {
        return;
    }
    if !jobs::enqueue(Box::new(flush_pending_views)) {
        FLUSH_QUEUED.store(false, Ordering::Release);
        PENDING_VIEWS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

fn flush_pending_views() {
    // Clear the flag BEFORE taking the pending set so concurrent `notify_view` calls schedule a new job.
    FLUSH_QUEUED.store(false, Ordering::Release);
    let batch = {
        let mut views = PENDING_VIEWS.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *views)
    };
    if batch.is_empty() {
        return;
    }
    app::with_app_update(|app_ptr, a| {
        let Some(notify_fn) = a.app_notify else {
            return;
        };
        for view in batch {
            let lo = view as u32;
            let hi = (view >> 32) as u32;
            #[cfg(test)]
            if super::tests::record_action_call("notify_view", &format!("{lo}:{hi}")) {
                continue;
            }
            // SAFETY: `notify_fn` is `App::notify(app, first_u32, second_u32)` verified by sigscan,
            // running on the UI thread inside the App update wrapper (facts/wave2-r27-view-repaint.md).
            unsafe {
                let notify: unsafe extern "C" fn(usize, u32, u32) = std::mem::transmute(notify_fn);
                notify(app_ptr, lo, hi);
            }
        }
    });
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
    PENDING_VIEWS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
    FLUSH_QUEUED.store(false, Ordering::Release);
}
