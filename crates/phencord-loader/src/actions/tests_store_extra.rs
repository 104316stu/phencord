//! Hardening tests for store, REST, ops, and files actions: platform off-switch, plugin job
//! ownership/cancellation on disable, teardown status restoration, and layout-gated fetch.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use phencord_sigscan::ActionSigs;

use crate::plugins::api::actions::{Method, RestResponse, Status};

use super::tests_store::StoreActionsTestGuard;
use super::{app, files, jobs, ops, rest, store, tests};

#[test]
fn disabled_platform_rejects_rest_store_ops_and_files() {
    let g = StoreActionsTestGuard::new();
    g.set_full_addrs();
    g.enable_rest_intercept();
    g.enable_fetch_intercept();
    tests::set_forced_platform(Some(false));

    assert!(!rest::rest(Method::Get, "/auth/sessions", None, |_| panic!("must not run")));
    assert!(!store::read(|v| v.guild_ids(), |_| panic!("must not run")));
    assert!(!ops::mark_channel_read(123));
    assert!(!ops::mark_guilds_read(&[123]));
    assert!(!ops::set_status(Status::Dnd, None));
    assert!(!ops::restore_status_on_disable(Status::Online));
    assert!(!files::fetch_attachment("https://cdn.discordapp.com/a.png", |_| panic!("must not run")));
    assert_eq!(files::save_to_downloads("ok.txt", b"hi"), None);
    assert_eq!(jobs::pending_len(), 0);
    assert_eq!(rest::rest_slot_count_for_tests(), 0);
    assert_eq!(files::fetch_slot_count_for_tests(), 0);
}

#[test]
fn drop_plugin_jobs_cancels_pending_rest_and_fetch_callbacks_for_disabled_plugin() {
    let g = StoreActionsTestGuard::new();
    g.set_full_addrs();
    g.enable_rest_intercept();
    g.enable_fetch_intercept();
    tests::set_fake_plugin_active("newGuildSettings", true);
    tests::set_fake_plugin_active("betterSessions", true);

    let fired_disabled = Arc::new(AtomicBool::new(false));
    let fired_alive = Arc::new(AtomicBool::new(false));
    let fd1 = Arc::clone(&fired_disabled);
    let fd2 = Arc::clone(&fired_disabled);
    let fa1 = Arc::clone(&fired_alive);

    jobs::with_plugin_scope("newGuildSettings", || {
        assert!(rest::rest(Method::Patch, "/users/@me/guilds/1/settings", None, move |_| {
            fd1.store(true, Ordering::SeqCst);
        }));
        assert!(files::fetch_attachment(
            "https://cdn.discordapp.com/attachments/1/2/a.png",
            move |_| {
                fd2.store(true, Ordering::SeqCst);
            },
        ));
    });
    jobs::with_plugin_scope("betterSessions", || {
        assert!(rest::rest(Method::Get, "/auth/sessions", None, move |_| {
            fa1.store(true, Ordering::SeqCst);
        }));
    });

    // Spawn all three onto Discord's runtime before disabling `newGuildSettings`.
    g.drain();
    let rest_calls = g.take_rest_calls();
    let fetch_calls = g.take_fetch_calls();
    assert_eq!(rest_calls.len(), 2);
    assert_eq!(fetch_calls.len(), 1);
    assert_eq!(rest::rest_slot_count_for_tests(), 2);
    assert_eq!(files::fetch_slot_count_for_tests(), 1);

    // Disable `newGuildSettings`: its pending slots must be purged immediately while
    // `betterSessions` keeps its slot and receives its response cleanly.
    tests::set_fake_plugin_active("newGuildSettings", false);
    jobs::drop_plugin_jobs("newGuildSettings");
    assert_eq!(rest::rest_slot_count_for_tests(), 1);
    assert_eq!(files::fetch_slot_count_for_tests(), 0);

    for call in rest_calls {
        g.deliver_rest(
            call.slot_id,
            Ok(RestResponse {
                status: 200,
                body: b"{}".to_vec(),
            }),
        );
    }
    files::deliver_fetch_for_tests(fetch_calls[0].1, Ok(("a.png".to_owned(), vec![1])));
    g.drain();

    assert!(!fired_disabled.load(Ordering::SeqCst));
    assert!(fired_alive.load(Ordering::SeqCst));
}

#[test]
fn restore_status_on_disable_survives_drop_plugin_jobs_while_regular_set_status_is_dropped() {
    let g = StoreActionsTestGuard::new();
    g.set_full_addrs();
    tests::set_fake_plugin_active("autoDndWhilePlaying.discordDesktop", true);

    jobs::with_plugin_scope("autoDndWhilePlaying.discordDesktop", || {
        assert!(ops::set_status(Status::Dnd, None));
        assert!(ops::restore_status_on_disable(Status::Online));
    });

    tests::set_fake_plugin_active("autoDndWhilePlaying.discordDesktop", false);
    jobs::drop_plugin_jobs("autoDndWhilePlaying.discordDesktop");
    g.drain();

    assert_eq!(
        g.take_action_calls(),
        vec![("set_status".to_owned(), "0:255".to_owned())],
        "teardown status restore must run while regular plugin-owned set_status is dropped"
    );
}

#[test]
fn fetch_attachment_fails_closed_when_platform_or_window_layout_is_missing() {
    let g = StoreActionsTestGuard::new();
    g.set_full_addrs();
    g.enable_fetch_intercept();

    let mut bad_core = tests::full_fake_addrs();
    bad_core.app_windows_slot_size = Some(24);
    app::set_addrs_for_tests(Some(bad_core));

    assert!(!files::fetch_attachment(
        "https://cdn.discordapp.com/attachments/1/2/a.png",
        |_| panic!("must not run"),
    ));
    assert_eq!(jobs::pending_len(), 0);
    assert_eq!(files::fetch_slot_count_for_tests(), 0);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_init_keeps_store_addrs_disabled_while_master_switch_is_off() {
    let _g = StoreActionsTestGuard::new();
    const { assert!(!super::ACTIONS_ENABLED_ON_MACOS) };
    // SAFETY: test-only synthetic sigs; master switch prevents storing or calling any address.
    unsafe { super::init(0, &ActionSigs::default()) };
    assert!(store::store_addrs().is_none());
}
