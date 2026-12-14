//! Unit tests for the core Discord actions layer: job scheduling, borrow-flag gating,
//! missing-address fail-closed behavior, URL/guild guards, confirm deduplication, thread affinity,
//! and view-notify coalescing.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use crate::plugins::api::actions::ToastKind;

use super::app::{self, ResolvedActions};
use super::{jobs, nav, notice, notify};

/// Serializes tests sharing the global actions queue and test hooks.
pub(crate) static ACTIONS_TEST_LOCK: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct TestHooks {
    enabled: bool,
    post_result: bool,
    post_count: usize,
    borrow_flag: Option<i64>,
    intercept_update: bool,
    calls: Vec<(String, String)>,
    visible_channel: Option<Option<u64>>,
    composer_text: Option<Option<String>>,
}

static HOOKS: Mutex<TestHooks> = Mutex::new(TestHooks {
    enabled: false,
    post_result: true,
    post_count: 0,
    borrow_flag: None,
    intercept_update: false,
    calls: Vec::new(),
    visible_channel: None,
    composer_text: None,
});

pub(super) fn has_fake_post() -> bool {
    HOOKS.lock().unwrap_or_else(PoisonError::into_inner).enabled
}

pub(super) fn fake_post() -> Option<bool> {
    let mut h = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    if !h.enabled {
        return None;
    }
    if h.post_result {
        h.post_count += 1;
    }
    Some(h.post_result)
}

pub(super) fn fake_borrow_flag() -> Option<i64> {
    HOOKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .borrow_flag
}

pub(super) fn intercept_update_wrapper() -> bool {
    HOOKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .intercept_update
}

pub(super) fn record_action_call(name: &str, arg: &str) -> bool {
    let mut h = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    if !h.intercept_update {
        return false;
    }
    h.calls.push((name.to_owned(), arg.to_owned()));
    true
}

pub(super) fn fake_visible_channel() -> Option<Option<u64>> {
    HOOKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .visible_channel
}

pub(super) fn fake_composer_text() -> Option<Option<String>> {
    HOOKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .composer_text
        .clone()
}

fn full_fake_addrs() -> ResolvedActions {
    ResolvedActions {
        app_borrow_mut: Some(0x1001),
        app_finish_update: Some(0x1002),
        app_guard_drop: Some(0x1003),
        pending_updates_off: Some(0x5e8),
        location: Some(0x1004),
        entity_map_read: Some(0x1005),
        app_notify: Some(0x1006),
        try_global_accounts: Some(0x1007),
        first_account: Some(0x1008),
        shared_client: Some(0x1009),
        account_key: Some(0x100a),
        deep_link: Some(0x100b),
        platform_state: Some(0x100c),
        window_workspace: Some(0x100d),
        entry_window_off: Some(0xe8),
        composer_mention: Some(0x100e),
        workspace_panes_off: Some(0xd28),
        toast: Some(0x100f),
        confirm: Some(0x1010),
        clipboard_new_string: Some(0x1011),
        write_to_clipboard: Some(0x1012),
        task_detach: Some(0x1013),
        open_url: Some(0x1014),
        alloc: Some(0x1015),
        dealloc: Some(0x1016),
    }
}

pub(crate) struct EnvGuard;

impl EnvGuard {
    pub(crate) fn full() -> Self {
        Self::new(Some(full_fake_addrs()), 0x20_0000)
    }

    pub(crate) fn set_visible_channel(&self, ch: Option<u64>) {
        HOOKS.lock().unwrap_or_else(PoisonError::into_inner).visible_channel = Some(ch);
    }

    pub(crate) fn drain(&self) {
        while jobs::pending_len() > 0 {
            jobs::on_ui_thread();
        }
    }

    pub(crate) fn take_calls(&self) -> Vec<(String, String)> {
        std::mem::take(&mut HOOKS.lock().unwrap_or_else(PoisonError::into_inner).calls)
    }

    fn new(addrs: Option<ResolvedActions>, app_ptr: usize) -> Self {
        jobs::reset_for_tests();
        notice::reset_confirm_slots_for_tests();
        notify::reset_for_tests();
        app::set_addrs_for_tests(addrs);
        app::set_app_ptr_for_tests(app_ptr);
        let mut h = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
        *h = TestHooks {
            enabled: true,
            post_result: true,
            post_count: 0,
            borrow_flag: Some(0),
            intercept_update: true,
            calls: Vec::new(),
            visible_channel: Some(Some(130000000000000003)),
            composer_text: Some(Some("hello draft".to_owned())),
        };
        Self
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        jobs::reset_for_tests();
        notice::reset_confirm_slots_for_tests();
        notify::reset_for_tests();
        app::set_addrs_for_tests(None);
        app::set_app_ptr_for_tests(0);
        *HOOKS.lock().unwrap_or_else(PoisonError::into_inner) = TestHooks::default();
    }
}

fn post_count() -> usize {
    HOOKS.lock().unwrap_or_else(PoisonError::into_inner).post_count
}

fn recorded_calls() -> Vec<(String, String)> {
    HOOKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .calls
        .clone()
}

#[test]
fn job_never_runs_while_borrow_flag_is_nonzero_and_is_reposted() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::new(Some(full_fake_addrs()), 0x20_0000);

    HOOKS.lock().unwrap().borrow_flag = Some(-1);
    super::toast("blocked while busy", ToastKind::Success);
    assert_eq!(jobs::pending_len(), 1);
    assert_eq!(post_count(), 1);

    // Three UI-thread ticks while `[App - 8] == -1`: job must NOT run and MUST re-post each time.
    for expected_reposts in 1..=3 {
        jobs::on_ui_thread();
        assert!(recorded_calls().is_empty(), "ran while borrow flag != 0");
        assert_eq!(jobs::pending_len(), 1, "job was dropped while busy");
        assert_eq!(jobs::busy_reposts(), expected_reposts);
        assert_eq!(post_count(), 1 + expected_reposts as usize);
    }

    // Borrow clears -> next tick drains the job cleanly.
    HOOKS.lock().unwrap().borrow_flag = Some(0);
    jobs::on_ui_thread();
    assert_eq!(jobs::pending_len(), 0);
    assert_eq!(
        recorded_calls(),
        vec![("toast".to_owned(), "1:blocked while busy".to_owned())]
    );
}

#[test]
fn missing_addresses_make_every_action_a_safe_noop() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::new(None, 0x20_0000);

    let called = Arc::new(AtomicBool::new(false));
    let c1 = called.clone();
    let c2 = called.clone();
    let c3 = called.clone();

    super::toast("x", ToastKind::Plain);
    super::confirm("x", move |_| c1.store(true, Ordering::SeqCst));
    super::copy_text("x");
    assert!(!super::open_url("https://example.com"));
    assert!(!super::navigate("/channels/@me", |_| true));
    super::visible_channel(move |_| c2.store(true, Ordering::SeqCst));
    super::composer_insert("x", true);
    super::composer_replace("x");
    super::composer_text(move |_| c3.store(true, Ordering::SeqCst));
    super::composer_mention(1, 2);
    super::notify_view(0x0001_0000_0001);

    jobs::on_ui_thread();
    assert_eq!(jobs::pending_len(), 0);
    assert_eq!(notice::pending_confirm_slots(), 0);
    assert!(recorded_calls().is_empty());
    assert!(!called.load(Ordering::SeqCst));

    // Partial scan (missing update wrapper finish_update) must also refuse all actions.
    let mut partial = full_fake_addrs();
    partial.app_finish_update = None;
    app::set_addrs_for_tests(Some(partial));
    assert!(!super::open_url("https://example.com"));
    assert!(!super::navigate("/channels/@me", |_| true));
    super::toast("x", ToastKind::Error);
    super::copy_text("x");
    super::notify_view(0x0002_0000_0001);
    assert_eq!(jobs::pending_len(), 0);

    // Missing specific action address disables only that action.
    let mut no_clip = full_fake_addrs();
    no_clip.write_to_clipboard = None;
    app::set_addrs_for_tests(Some(no_clip));
    super::copy_text("should not run");
    assert_eq!(jobs::pending_len(), 0);
    assert!(super::open_url("https://example.com"));
    assert_eq!(jobs::pending_len(), 1);
}

#[test]
fn open_url_rejects_non_https_and_malformed_urls() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::new(Some(full_fake_addrs()), 0x20_0000);

    for bad in [
        "",
        "http://example.com",
        "HTTP://example.com",
        "HTTPS://example.com",
        "javascript:alert(1)",
        "file:///etc/passwd",
        "discord://-/channels/@me",
        "https://",
        "https:///path",
        "https://.bad.host",
        "https://example.com/a b",
        "https://example.com/\nfoo",
    ] {
        assert!(!nav::validate_open_url(bad), "should reject {bad:?}");
        assert!(!super::open_url(bad), "open_url should reject {bad:?}");
    }
    assert_eq!(jobs::pending_len(), 0);

    assert!(super::open_url("https://discord.com/channels/@me"));
    jobs::on_ui_thread();
    assert_eq!(
        recorded_calls(),
        vec![("open_url".to_owned(), "https://discord.com/channels/@me".to_owned())]
    );
}

#[test]
fn navigate_refuses_unknown_guilds_and_normalizes_paths() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::new(Some(full_fake_addrs()), 0x20_0000);
    let known = |g: u64| g == 120000000000000001;

    // Unknown guilds must be refused across every prefix form so Discord never sends lurker PUT.
    for bad in [
        "/channels/999999999999999999/130000000000000003",
        "discord://-/channels/999999999999999999/130000000000000003",
        "https://discord.com/channels/999999999999999999/130000000000000003",
        "/channels/0/130000000000000003",
        "/channels/not-a-number/130000000000000003",
        "channels/120000000000000001/130000000000000003",
        "http://discord.com/channels/120000000000000001/130000000000000003",
        "/channels/@me\nfoo",
    ] {
        assert!(!super::navigate(bad, known), "should refuse {bad:?}");
    }
    assert_eq!(jobs::pending_len(), 0);

    // Known guild + DM + settings paths succeed and prepend `discord://-` when relative.
    assert!(super::navigate("/channels/120000000000000001/130000000000000003", known));
    assert!(super::navigate("/channels/@me/170000000000000001", |_| false));
    assert!(super::navigate("/settings/voice", |_| false));
    jobs::on_ui_thread();
    assert_eq!(
        recorded_calls(),
        vec![
            ("navigate".to_owned(), "discord://-/channels/120000000000000001/130000000000000003".to_owned()),
            ("navigate".to_owned(), "discord://-/channels/@me/170000000000000001".to_owned()),
            ("navigate".to_owned(), "discord://-/settings/voice".to_owned()),
        ]
    );
}

#[test]
fn reposted_and_batched_jobs_are_never_lost_across_window_and_app_startup() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::new(Some(full_fake_addrs()), 0);

    // 1. Enqueue while window post fails (`HWND` not yet attached) and `APP_PTR == 0`.
    HOOKS.lock().unwrap().post_result = false;
    super::copy_text("early-job");
    assert_eq!(jobs::pending_len(), 1);
    assert_eq!(post_count(), 0);

    // Window attaches -> `on_host_window_changed` retries wakeup; `APP_PTR` is still 0 so job stays queued.
    HOOKS.lock().unwrap().post_result = true;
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

#[test]
fn callbacks_run_on_ui_thread_outside_discord_callback_and_confirm_deduplicates() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::new(Some(full_fake_addrs()), 0x20_0000);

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

    // Caller is a background worker thread, NOT the UI thread.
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
    // Nothing ran on the worker thread.
    assert!(cb_tids.lock().unwrap().is_empty());

    // Drain on UI thread: visible_channel + composer_text invoke callbacks; confirm opens dialog.
    jobs::on_ui_thread();
    assert_eq!(*seen_ch.lock().unwrap(), Some(Some(130000000000000003)));
    assert_eq!(*seen_txt.lock().unwrap(), Some(Some("hello draft".to_owned())));
    assert!(confirm_answers.lock().unwrap().is_empty());

    // Extract slot id recorded by confirm and simulate Discord's OK sequence (1 then 0) while borrowed (-1).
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

    HOOKS.lock().unwrap().borrow_flag = Some(-1);
    notice::deliver_confirm_answer(slot_id, true);
    notice::deliver_confirm_answer(slot_id, false);
    assert_eq!(jobs::pending_len(), 1, "confirm trailing 0 must not enqueue a second job");
    // Must NOT have run synchronously inside Discord's callback while borrow_flag == -1!
    assert!(confirm_answers.lock().unwrap().is_empty());
    jobs::on_ui_thread();
    assert!(confirm_answers.lock().unwrap().is_empty());

    // Once Discord's callback returns (`borrow_flag == 0`), the UI job runs `on_answer(true)` ONCE.
    HOOKS.lock().unwrap().borrow_flag = Some(0);
    jobs::on_ui_thread();
    assert_eq!(*confirm_answers.lock().unwrap(), vec![true]);
    assert_eq!(cb_borrow_flag.load(Ordering::SeqCst), 0);
    assert_eq!(*cb_tids.lock().unwrap(), vec![ui_tid, ui_tid, ui_tid]);
}

#[test]
fn notify_view_coalesces_duplicates_and_ignores_zero() {
    let _lock = ACTIONS_TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let _env = EnvGuard::new(Some(full_fake_addrs()), 0x20_0000);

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
