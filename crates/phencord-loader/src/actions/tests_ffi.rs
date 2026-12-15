//! Tests for lost-wakeup recovery, busy-borrow back-off, per-frame watchdog, and (in later
//! commits) real GPUI update-wrapper / ABI / heap layouts.

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use crate::plugins::api::actions::ToastKind;

use super::app;
use super::jobs;
use super::notice;
use super::tests::{
    backoff_post_count, last_backoff_delay, post_count, recorded_calls, set_borrow_flag,
    set_post_result, EnvGuard, ACTIONS_TEST_LOCK,
};

#[test]
fn probe_lost_wakeup_is_reposted_after_window_change() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::full();

    // Job posted to window A: PostMessageW succeeded (post_count == 1), SCHEDULED is true.
    super::toast("queued before window switch", ToastKind::Plain);
    assert_eq!(post_count(), 1);
    assert_eq!(jobs::pending_len(), 1);

    // Window A loses our subclass or is destroyed BEFORE WM_APP+0x41A is dispatched; window B
    // attaches and notifies `on_host_window_changed`. The lost wakeup must be re-posted.
    jobs::on_host_window_changed();
    assert_eq!(
        post_count(),
        2,
        "lost wakeup on old window must be re-posted when host window changes"
    );

    jobs::on_ui_thread();
    assert_eq!(jobs::pending_len(), 0);
    assert_eq!(
        recorded_calls(),
        vec![("toast".to_owned(), "0:queued before window switch".to_owned())]
    );
}

#[test]
fn record_app_ptr_watchdog_recovers_silently_dropped_wakeup() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::full();

    super::toast("silently dropped msg", ToastKind::Plain);
    assert_eq!(post_count(), 1);

    // First N-1 frames wait without spamming posts; frame N triggers watchdog re-post.
    for _ in 1..jobs::WATCHDOG_STALL_FRAMES {
        app::record_app_ptr(0x20_0000 as *const std::ffi::c_void);
        assert_eq!(post_count(), 1);
    }
    app::record_app_ptr(0x20_0000 as *const std::ffi::c_void);
    assert_eq!(
        post_count(),
        2,
        "per-frame watchdog must re-post when queue stays scheduled across stall frames"
    );

    jobs::on_ui_thread();
    assert_eq!(jobs::pending_len(), 0);
}

#[test]
fn held_borrow_produces_at_most_one_wakeup_per_timer_tick_even_under_burst_enqueues() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::full();

    set_borrow_flag(Some(-1));
    super::toast("first", ToastKind::Plain);
    assert_eq!(post_count(), 1);
    assert_eq!(backoff_post_count(), 0);

    // First UI tick sees `[App - 8] != 0` and arms ONE 16 ms back-off timer.
    jobs::on_ui_thread();
    assert_eq!(post_count(), 1);
    assert_eq!(backoff_post_count(), 1);
    assert_eq!(last_backoff_delay(), Some(jobs::BUSY_BACKOFF_DELAY));

    // Additional enqueues and frame ticks while the back-off timer is armed must NOT spam
    // immediate wakeups or arm extra timers.
    for i in 0..20 {
        super::toast(&format!("burst {i}"), ToastKind::Plain);
        app::record_app_ptr(0x20_0000 as *const std::ffi::c_void);
    }
    assert_eq!(post_count(), 1, "no immediate posts while back-off timer is armed");
    assert_eq!(backoff_post_count(), 1, "at most one back-off timer armed per tick");
    assert_eq!(jobs::pending_len(), 21);

    // Borrow clears -> timer tick drains all 21 jobs.
    set_borrow_flag(Some(0));
    jobs::on_ui_thread();
    assert_eq!(jobs::pending_len(), 0);
    assert_eq!(recorded_calls().len(), 21);
}

#[test]
fn callbacks_run_on_ui_thread_outside_discord_callback_and_confirm_deduplicates() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::full();

    let ui_tid = thread::current().id();
    let seen_ch = Arc::new(Mutex::new(None));
    let seen_txt = Arc::new(Mutex::new(None));
    let confirm_answers = Arc::new(Mutex::new(Vec::new()));
    let cb_tids = Arc::new(Mutex::new(Vec::new()));
    let cb_borrow_flag = Arc::new(AtomicI64::new(-99));

    let (ch_out, txt_out, cf_out, tids, bf) = (
        seen_ch.clone(),
        seen_txt.clone(),
        confirm_answers.clone(),
        cb_tids.clone(),
        cb_borrow_flag.clone(),
    );

    let worker_tid = thread::spawn(move || {
        let my_tid = thread::current().id();
        let t1 = tids.clone();
        super::visible_channel(move |ch| {
            t1.lock().unwrap().push(thread::current().id());
            *ch_out.lock().unwrap() = Some(ch);
        });
        let t2 = tids.clone();
        super::composer_text(move |txt| {
            t2.lock().unwrap().push(thread::current().id());
            *txt_out.lock().unwrap() = Some(txt);
        });
        let t3 = tids.clone();
        super::confirm("Proceed?", move |ans| {
            t3.lock().unwrap().push(thread::current().id());
            bf.store(app::borrow_flag(0x20_0000), Ordering::SeqCst);
            cf_out.lock().unwrap().push(ans);
        });
        my_tid
    })
    .join()
    .unwrap();

    assert_ne!(worker_tid, ui_tid);
    assert!(cb_tids.lock().unwrap().is_empty());

    jobs::on_ui_thread();
    assert_eq!(*seen_ch.lock().unwrap(), Some(Some(130000000000000003)));
    assert_eq!(*seen_txt.lock().unwrap(), Some(Some("hello draft".to_owned())));
    assert!(confirm_answers.lock().unwrap().is_empty());

    let slot_id: u64 = recorded_calls()
        .iter()
        .find(|(k, _)| k == "confirm")
        .unwrap()
        .1
        .split(':')
        .next()
        .unwrap()
        .parse()
        .unwrap();

    set_borrow_flag(Some(-1));
    notice::deliver_confirm_answer(slot_id, true);
    notice::deliver_confirm_answer(slot_id, false);
    assert_eq!(jobs::pending_len(), 1, "confirm trailing 0 must not enqueue a second job");
    assert!(confirm_answers.lock().unwrap().is_empty());
    jobs::on_ui_thread();
    assert!(confirm_answers.lock().unwrap().is_empty());

    set_borrow_flag(Some(0));
    jobs::on_ui_thread();
    assert_eq!(*confirm_answers.lock().unwrap(), vec![true]);
    assert_eq!(cb_borrow_flag.load(Ordering::SeqCst), 0);
    assert_eq!(*cb_tids.lock().unwrap(), vec![ui_tid, ui_tid, ui_tid]);
}

#[test]
fn notify_view_coalesces_duplicates_and_ignores_zero() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::full();

    super::notify_view(0);
    assert_eq!(jobs::pending_len(), 0);

    let view_a = (530u64 << 32) | 1u64;
    let view_b = (156u64 << 32) | 3u64;
    super::notify_view(view_a);
    super::notify_view(view_a);
    super::notify_view(view_b);
    super::notify_view(view_a);
    assert_eq!(jobs::pending_len(), 1, "multiple notify_view calls coalesce into one job");

    jobs::on_ui_thread();
    assert_eq!(
        recorded_calls(),
        vec![
            ("notify_view".to_owned(), "1:530".to_owned()),
            ("notify_view".to_owned(), "3:156".to_owned()),
        ]
    );
}

#[test]
fn reposted_and_batched_jobs_are_never_lost_across_window_and_app_startup() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::full();
    app::set_app_ptr_for_tests(0);

    // 1. Enqueue while window post fails (`HWND` not yet attached) and `APP_PTR == 0`.
    set_post_result(false);
    assert!(super::copy_text("early-job"));
    assert_eq!(jobs::pending_len(), 1);
    assert_eq!(post_count(), 0);

    // Window attaches -> `on_host_window_changed` retries wakeup; `APP_PTR` is still 0 so job stays queued.
    set_post_result(true);
    jobs::on_host_window_changed();
    assert_eq!(post_count(), 1);
    jobs::on_ui_thread();
    assert_eq!(jobs::pending_len(), 1, "must wait for APP_PTR without dropping");

    // `record_app_ptr` records `&App` -> kicks queued job automatically.
    super::record_app_ptr(0x20_0000 as *const std::ffi::c_void);
    assert_eq!(post_count(), 2);
    jobs::on_ui_thread();
    assert_eq!(jobs::pending_len(), 0);
    assert_eq!(recorded_calls(), vec![("copy_text".to_owned(), "early-job".to_owned())]);

    // 2. Burst of 150 jobs (> MAX_JOBS_PER_TICK=64) across multiple threads -> zero dropped.
    let done = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..5 {
        let d = done.clone();
        handles.push(thread::spawn(move || {
            for _ in 0..30 {
                let d2 = d.clone();
                assert!(jobs::enqueue(Box::new(move || {
                    d2.fetch_add(1, Ordering::SeqCst);
                })));
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(jobs::pending_len(), 150);

    let mut ticks = 0;
    while jobs::pending_len() > 0 && ticks < 10 {
        jobs::on_ui_thread();
        ticks += 1;
    }
    assert_eq!(done.load(Ordering::SeqCst), 150);
    assert_eq!(jobs::pending_len(), 0);
    assert!(ticks >= 3, "expected chunked drain across >=3 ticks, got {ticks}");
}
