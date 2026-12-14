//! Wave-2 P1 tests for the `keepCurrentChannel` pilot plugin on top of `plugins::api::actions`.

use std::sync::PoisonError;

use phencord_common::PhencordConfig;
use serde_json::json;

use crate::actions::tests::{EnvGuard, ACTIONS_TEST_LOCK};
use crate::plugins::api::{HookCaps, NativePlugin, PluginContext, UiTarget};
use crate::plugins::{plugin_support, PluginSupport};

use super::keep_current_channel::{
    is_guild_seen, keep_current_channel_on_select, keep_current_channel_record,
    keep_current_channel_restore, poll_visible_channel_from_header,
    reset_header_debounce_for_tests, KeepCurrentChannelPlugin,
};
use super::GLOBAL_TEST_LOCK;

const LAB_GUILD: u64 = 120_000_000_000_000_001;
const LAB_LINKS: u64 = 130_000_000_000_000_003;
const GONE_GUILD: u64 = 999_000_000_000_000_999;
const DM_ALICE: u64 = 170_000_000_000_000_001;
const ACCT_ME: &str = "110000000000000001";

#[test]
fn keep_current_channel_is_native_and_targets_channel_header() {
    assert_eq!(plugin_support("keepCurrentChannel"), PluginSupport::Native);
    let plugin = KeepCurrentChannelPlugin;
    let spec = plugin.spec();
    assert!(spec.capabilities.contains(HookCaps::UI));
    assert!(spec.capabilities.contains(HookCaps::GATEWAY));
    assert!(spec.capabilities.contains(HookCaps::LOCAL_STORE));
    assert_eq!(plugin.ui_targets(), &[UiTarget::Id("channel-header")]);
}

#[test]
fn keep_current_channel_restores_known_guild_on_ready_and_refuses_gone_guild() {
    let _g_lock = GLOBAL_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let _a_lock = ACTIONS_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let env = EnvGuard::full();

    let plugin = KeepCurrentChannelPlugin;
    let cfg = PhencordConfig::default();
    let ctx = PluginContext::new(plugin.spec(), &cfg);
    plugin.on_disable(&ctx);
    plugin.on_enable(&ctx);

    // 1. Saved channel in a guild present in READY -> navigates once.
    keep_current_channel_record(
        Some(ACCT_ME),
        Some(&LAB_GUILD.to_string()),
        &LAB_LINKS.to_string(),
        10_000,
        None,
    );
    let ready = json!({
        "user": { "id": ACCT_ME },
        "guilds": [{
            "id": LAB_GUILD.to_string(),
            "channels": [{ "id": LAB_LINKS.to_string() }]
        }],
        "private_channels": [{ "id": DM_ALICE.to_string() }]
    });
    plugin.on_gateway_event("READY", &ready, &ctx);
    env.drain();

    let calls = env.take_calls();
    assert_eq!(
        calls,
        vec![(
            "navigate".to_owned(),
            format!("discord://-/channels/{LAB_GUILD}/{LAB_LINKS}"),
        )]
    );
    assert!(is_guild_seen(LAB_GUILD));

    // 2. Saved channel in a gone guild -> refused (zero navigate calls, so zero lurker PUT).
    keep_current_channel_record(
        Some(ACCT_ME),
        Some(&GONE_GUILD.to_string()),
        &LAB_LINKS.to_string(),
        20_000,
        None,
    );
    plugin.on_gateway_event("READY", &ready, &ctx);
    env.drain();
    assert!(
        env.take_calls().is_empty(),
        "must never navigate to a guild absent from READY/GUILD_CREATE"
    );
    assert!(!is_guild_seen(GONE_GUILD));

    // Unrelated GUILD_CREATE still does not trigger navigation.
    plugin.on_gateway_event(
        "GUILD_CREATE",
        &json!({ "id": "120000000000000002", "channels": [] }),
        &ctx,
    );
    env.drain();
    assert!(env.take_calls().is_empty());

    // 3. Saved DM channel -> navigates to /channels/@me/<dm>.
    keep_current_channel_record(Some(ACCT_ME), None, &DM_ALICE.to_string(), 30_000, None);
    plugin.on_gateway_event("READY", &ready, &ctx);
    env.drain();
    assert_eq!(
        env.take_calls(),
        vec![(
            "navigate".to_owned(),
            format!("discord://-/channels/@me/{DM_ALICE}"),
        )]
    );

    plugin.on_disable(&ctx);
}

#[test]
fn keep_current_channel_records_visible_and_select_channel_only_when_enabled() {
    let _g_lock = GLOBAL_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let _a_lock = ACTIONS_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let env = EnvGuard::full();

    let plugin = KeepCurrentChannelPlugin;
    let cfg = PhencordConfig::default();
    let ctx = PluginContext::new(plugin.spec(), &cfg);
    plugin.on_disable(&ctx);

    // While disabled, sidebar clicks must do nothing.
    keep_current_channel_on_select(LAB_LINKS);
    assert!(keep_current_channel_restore(None).is_none());

    plugin.on_enable(&ctx);
    reset_header_debounce_for_tests();
    let ready = json!({
        "user": { "id": ACCT_ME },
        "guilds": [{
            "id": LAB_GUILD.to_string(),
            "channels": [{ "id": LAB_LINKS.to_string() }]
        }],
        "private_channels": [{ "id": DM_ALICE.to_string() }]
    });
    plugin.on_gateway_event("READY", &ready, &ctx);

    // Sidebar click records the channel with its guild resolved from Gateway state.
    keep_current_channel_on_select(LAB_LINKS);
    let saved = keep_current_channel_restore(None).expect("recorded via select_channel");
    assert_eq!(saved.channel_id, LAB_LINKS.to_string());
    assert_eq!(saved.guild_id.as_deref(), Some("120000000000000001"));

    // Visible pane observation through `channel-header` + `actions::visible_channel` updates to DM.
    env.set_visible_channel(Some(DM_ALICE));
    reset_header_debounce_for_tests();
    poll_visible_channel_from_header();
    env.drain();
    let dm_saved = keep_current_channel_restore(None).expect("recorded DM");
    assert_eq!(dm_saved.channel_id, DM_ALICE.to_string());
    assert_eq!(dm_saved.guild_id, None);

    // Permanent GUILD_DELETE removes guild from seen set; unavailable keeps it.
    plugin.on_gateway_event(
        "GUILD_DELETE",
        &json!({ "id": LAB_GUILD.to_string(), "unavailable": true }),
        &ctx,
    );
    assert!(is_guild_seen(LAB_GUILD));
    plugin.on_gateway_event("GUILD_DELETE", &json!({ "id": LAB_GUILD.to_string() }), &ctx);
    assert!(!is_guild_seen(LAB_GUILD));

    // Late GUILD_CREATE for a previously unseen guild restores once.
    keep_current_channel_record(
        Some(ACCT_ME),
        Some(&GONE_GUILD.to_string()),
        &LAB_LINKS.to_string(),
        40_000,
        None,
    );
    plugin.on_gateway_event("READY", &ready, &ctx);
    env.drain();
    assert!(env.take_calls().is_empty());
    plugin.on_gateway_event(
        "GUILD_CREATE",
        &json!({ "id": GONE_GUILD.to_string(), "channels": [{ "id": LAB_LINKS.to_string() }] }),
        &ctx,
    );
    env.drain();
    assert_eq!(
        env.take_calls(),
        vec![(
            "navigate".to_owned(),
            format!("discord://-/channels/{GONE_GUILD}/{LAB_LINKS}"),
        )]
    );

    plugin.on_disable(&ctx);
}
