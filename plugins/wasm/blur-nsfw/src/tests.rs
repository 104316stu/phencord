use phencord_sdk::plugin::CachedPlugin;
use phencord_sdk::testing::{MockHost, TestHarness};
use phencord_sdk::{GatewayEvent, Grant, SettingKind, SettingValue, Verdict};
use serde_json::{json, Value};

use super::*;

fn gw(name: &str, payload: Value) -> GatewayEvent {
    GatewayEvent {
        name: name.to_owned(),
        payload_json: payload.to_string(),
        current_user_id: Some("1".to_owned()),
    }
}

fn media(channel_id: &str, author_id: &str) -> String {
    json!({
        "channel_id": channel_id,
        "author": { "id": author_id },
        "attachments": [{ "filename": "photo.png", "content_type": "image/png" }]
    })
    .to_string()
}

fn make_host(ignored: &str) -> MockHost {
    let mut host = MockHost::for_plugin::<BlurNsfw>();
    host.current_user_id = Some("1".to_owned());
    host.own_accounts.insert("3".to_owned());
    if !ignored.is_empty() {
        host.settings.insert(
            "ignoredChannels".to_owned(),
            SettingValue::String(ignored.to_owned()),
        );
    }
    host
}

#[test]
fn manifest_matches_native_spec() {
    let manifest = BlurNsfw::manifest();
    assert_eq!(manifest.id, "blurNsfw");
    assert_eq!(manifest.name, "BlurNSFW");
    assert_eq!(
        manifest.description,
        "Hide attachments in NSFW channels behind a spoiler until clicked"
    );
    assert_eq!(manifest.authors, vec!["aerosstube"]);
    assert_eq!(manifest.tags, vec!["Privacy", "Appearance"]);
    assert!(!manifest.default_enabled);
    assert!(manifest.requires_restart);
    assert_eq!(
        manifest.needs,
        vec![Grant::Gateway, Grant::IncomingMessage]
    );
    assert_eq!(manifest.settings.len(), 1);
    assert_eq!(manifest.settings[0].key, "ignoredChannels");
    assert_eq!(manifest.settings[0].label, "Ignored Channels");
    assert!(!manifest.settings[0].requires_restart);
    match &manifest.settings[0].kind {
        SettingKind::String(spec) => {
            assert_eq!(spec.default_val, "");
            assert_eq!(spec.placeholder, "123456789012345678, ...");
        }
        other => panic!("expected String setting, got {other:?}"),
    }
}

#[test]
fn blur_nsfw_tracks_gateway_ignores_own_accounts_and_clears_on_disable() {
    let mut harness = TestHarness::<BlurNsfw>::with_host(make_host("111, 222"));
    harness.enable().expect("enable");
    assert!(harness.host().css.is_none());
    assert!(harness.host().semantic_tokens.is_empty());

    let ready = json!({
        "guilds": [{
            "id": "9",
            "unknown_huge_blob": [1, 2, 3, { "nested": "ignored" }],
            "channels": [
                { "id": "111", "nsfw": true },
                { "id": "999", "nsfw": true },
                { "id": "500", "nsfw": false }
            ],
            "threads": [
                { "id": "998", "parent_id": "999", "thread_metadata": {} },
                { "id": "997", "parent_id": "999", "thread_metadata": null }
            ]
        }]
    });
    harness.dispatch_gateway(&gw("READY", ready));

    // Ignored channel, non-NSFW channel, primary own account, secondary own account,
    // and non-thread child with null thread_metadata all stay untouched.
    for (ch, author) in [
        ("111", "2"),
        ("500", "2"),
        ("999", "1"),
        ("999", "3"),
        ("997", "2"),
    ] {
        assert_eq!(
            harness.dispatch_incoming(&media(ch, author)),
            Verdict::Pass,
            "{ch} by {author} stays"
        );
    }

    for ch in ["999", "998"] {
        let Verdict::Modified(out) = harness.dispatch_incoming(&media(ch, "2")) else {
            panic!("expected Modified for {ch}");
        };
        let parsed: Value = serde_json::from_str(&out).expect("valid json");
        assert_eq!(parsed["attachments"][0]["filename"], "SPOILER_photo.png");
        assert!(parsed["attachments"][0].get("phencord_blur_nsfw").is_none());
        // Already SPOILER_-prefixed attachment stays unchanged.
        assert_eq!(harness.dispatch_incoming(&out), Verdict::Pass);
    }

    harness.dispatch_gateway(&gw("CHANNEL_CREATE", json!({ "id": "777", "nsfw": true })));
    assert!(matches!(
        harness.dispatch_incoming(&media("777", "2")),
        Verdict::Modified(_)
    ));

    // CHANNEL_DELETE removes channel tracking.
    harness.dispatch_gateway(&gw("CHANNEL_DELETE", json!({ "id": "777" })));
    assert_eq!(harness.dispatch_incoming(&media("777", "2")), Verdict::Pass);

    // GUILD_CREATE supports partial_updates.deleted_channel_ids and integer IDs.
    harness.dispatch_gateway(&gw(
        "GUILD_CREATE",
        json!({
            "channels": [{ "id": 888, "nsfw": true }],
            "partial_updates": { "deleted_channel_ids": ["999"] }
        }),
    ));
    assert!(matches!(
        harness.dispatch_incoming(&media("888", "2")),
        Verdict::Modified(_)
    ));
    assert_eq!(harness.dispatch_incoming(&media("999", "2")), Verdict::Pass);

    // Unknown events and malformed payloads are safely ignored.
    harness.dispatch_gateway(&GatewayEvent {
        name: "IGNORED_EVENT".to_owned(),
        payload_json: "{not-json".to_owned(),
        current_user_id: None,
    });
    harness.dispatch_gateway(&GatewayEvent {
        name: "READY".to_owned(),
        payload_json: "{not-json".to_owned(),
        current_user_id: None,
    });

    harness.disable();
    assert_eq!(harness.plugin().nsfw_channel_count(), 0);
    assert_eq!(harness.dispatch_incoming(&media("888", "2")), Verdict::Pass);
}

#[test]
fn setting_changed_refreshes_ignored_channels_via_cached_plugin() {
    let mut host = make_host("");
    let mut cached = CachedPlugin::enable(BlurNsfw::default(), &mut host).expect("enable");

    cached.with_cx(&mut host, |plugin, cx| {
        plugin.on_gateway_event(cx, &gw("CHANNEL_CREATE", json!({ "id": "444", "nsfw": true })));
    });
    assert!(matches!(
        cached.with_cx(&mut host, |plugin, cx| plugin.on_incoming_message(cx, &media("444", "2"))),
        Verdict::Modified(_)
    ));

    let ignored = SettingValue::String("444; 555".to_owned());
    host.settings
        .insert("ignoredChannels".to_owned(), ignored.clone());
    cached.with_reloaded_cx(&mut host, |plugin, cx| {
        plugin.on_setting_changed(cx, "ignoredChannels", &ignored);
    });
    assert_eq!(
        cached.with_cx(&mut host, |plugin, cx| plugin.on_incoming_message(cx, &media("444", "2"))),
        Verdict::Pass
    );

    let cleared = SettingValue::String(String::new());
    host.settings
        .insert("ignoredChannels".to_owned(), cleared.clone());
    cached.with_reloaded_cx(&mut host, |plugin, cx| {
        plugin.on_setting_changed(cx, "ignoredChannels", &cleared);
    });
    assert!(matches!(
        cached.with_cx(&mut host, |plugin, cx| plugin.on_incoming_message(cx, &media("444", "2"))),
        Verdict::Modified(_)
    ));

    cached.disable(&mut host);
}

#[test]
fn ignores_non_media_and_invalid_author_and_bounds_cache() {
    let mut harness = TestHarness::<BlurNsfw>::with_host(make_host(""));
    // Disabled plugin ignores events.
    harness.dispatch_gateway(&gw("CHANNEL_CREATE", json!({ "id": "333", "nsfw": true })));
    assert_eq!(harness.plugin().nsfw_channel_count(), 0);

    harness.enable().expect("enable");
    harness.dispatch_gateway(&gw("CHANNEL_CREATE", json!({ "id": "333", "nsfw": true })));

    let doc_msg = json!({
        "channel_id": "333",
        "author": { "id": "2" },
        "attachments": [{ "filename": "notes.txt", "content_type": "text/plain" }]
    })
    .to_string();
    assert_eq!(harness.dispatch_incoming(&doc_msg), Verdict::Pass);

    // Extension fallback marks video/image attachments even without content_type.
    let ext_msg = json!({
        "channel_id": "333",
        "author": { "id": "2" },
        "attachments": [{ "filename": "clip.WEBM" }]
    })
    .to_string();
    assert!(matches!(
        harness.dispatch_incoming(&ext_msg),
        Verdict::Modified(_)
    ));

    // Non-numeric author ID is rejected.
    assert_eq!(harness.dispatch_incoming(&media("333", "+2")), Verdict::Pass);

    for idx in 0..(MAX_NSFW_CHANNELS + 32) {
        harness.dispatch_gateway(&gw(
            "CHANNEL_CREATE",
            json!({ "id": idx.to_string(), "nsfw": true }),
        ));
    }
    assert_eq!(harness.plugin().nsfw_channel_count(), MAX_NSFW_CHANNELS);
}
