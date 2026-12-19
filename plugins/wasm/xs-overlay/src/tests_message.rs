//! Message parsing, null-tolerance, burst, dedup, and permission-denial tests for `xsOverlay`.

use phencord_sdk::{Cx, CxV2, Grant, LocalOverlayTransport, Plugin, Verdict};
use serde_json::{json, Value};

use crate::message::{
    infer_event_kind, message_text, IncomingMessagePayload, XsOverlayGateState,
    MAX_XSOVERLAY_MSG_ID_BYTES,
};
use crate::tests::MockV2Host;
use crate::{
    notification_command, XsOverlay, XsOverlayEndpoint, XsOverlayEventKind, DEFAULT_WS_PORT,
    MAX_OVERLAY_WIRE_BYTES,
};

fn snowflake_at(unix_ms: u64, seq: u64) -> String {
    (((unix_ms.saturating_sub(1_420_070_400_000)) << 22) + seq).to_string()
}

#[test]
fn xsoverlay_skips_own_and_filtered_messages_and_describes_attachments() {
    let base_ms = 1_700_000_000_000u64;
    let mut host = MockV2Host::for_xsoverlay();
    host.unix_ms = base_ms;
    host.current_user_id = Some("42".to_owned());
    host.set_bool("botNotifications", false);
    host.set_str("soundPath", "default");
    host.set_bool("preferUDP", false);
    host.set_num("webSocketPort", 42_123.0);

    let mut plugin = XsOverlay::default();
    let mut cx = Cx::new(&mut host);
    plugin.enable(&mut cx).unwrap();

    // Own message identified by current_user_id.
    let own = json!({
        "id": snowflake_at(base_ms, 1),
        "channel_id": "5",
        "content": "hi",
        "author": { "id": "42", "username": "me" }
    })
    .to_string();
    plugin.on_incoming_message(&mut cx, &own);
    assert!(plugin.last_payload().is_none());

    // Bot messages filtered by settings do not consume the burst limit of five.
    for n in 0..8 {
        let bot = json!({
            "id": snowflake_at(base_ms, 10 + n),
            "channel_id": "5",
            "guild_id": "1",
            "content": "beep",
            "author": { "id": "9", "username": "bot", "bot": true }
        })
        .to_string();
        plugin.on_incoming_message(&mut cx, &bot);
    }
    assert!(plugin.last_payload().is_none());

    // Message with only an image and a sticker still arrives.
    let image = json!({
        "id": snowflake_at(base_ms, 30),
        "channel_id": "5",
        "content": "",
        "author": { "id": "7", "username": "alice" },
        "attachments": [{ "filename": "cat.png", "content_type": "image/png" }],
        "sticker_items": [{ "id": "1", "name": "wave" }]
    })
    .to_string();
    plugin.on_incoming_message(&mut cx, &image);
    let (endpoint, last) = plugin.last_payload().expect("image message sent");
    assert_eq!(last.content, "[image: cat.png] [sticker]");
    assert_eq!(
        endpoint,
        &XsOverlayEndpoint::WebSocket {
            port: 42_123,
            url: "ws://127.0.0.1:42123/?client=Phencord".to_owned(),
        }
    );

    // Duplicate message ID and stale (>60s) snowflake are rejected.
    let mut cx_v2 = CxV2::new(&mut host);
    plugin.flush_pending(&mut cx_v2);
    assert_eq!(host.overlays.len(), 1);
    assert_eq!(host.overlays[0].transport, LocalOverlayTransport::WsLoopback);
    assert_eq!(host.overlays[0].port, 42_123);

    let mut cx = Cx::new(&mut host);
    plugin.on_incoming_message(&mut cx, &image);
    let stale = json!({
        "id": snowflake_at(base_ms - 65_000, 40),
        "channel_id": "5",
        "content": "old",
        "author": { "id": "7", "username": "alice" }
    })
    .to_string();
    plugin.on_incoming_message(&mut cx, &stale);
    let mut cx_v2 = CxV2::new(&mut host);
    plugin.flush_pending(&mut cx_v2);
    assert_eq!(host.overlays.len(), 1);

    // Burst cap allows 5 total within 2s (1 already sent + 4 more), drops 6th.
    let mut cx = Cx::new(&mut host);
    for n in 50..56 {
        let msg = json!({
            "id": snowflake_at(base_ms, n),
            "channel_id": "5",
            "content": format!("msg {n}"),
            "author": { "id": "7", "username": "alice" }
        })
        .to_string();
        plugin.on_incoming_message(&mut cx, &msg);
    }
    let mut cx_v2 = CxV2::new(&mut host);
    plugin.flush_pending(&mut cx_v2);
    assert_eq!(host.overlays.len(), 5);
}

#[test]
fn incoming_message_tolerates_explicit_nulls_and_counts_without_dom() {
    let raw_nulls = json!({
        "id": null,
        "content": "still delivered",
        "is_self": null,
        "recipients": null,
        "attachments": null,
        "sticker_items": null,
        "stickers": null,
        "embeds": null,
        "author": { "username": "alice", "bot": null, "is_self": null }
    })
    .to_string();

    let mut host = MockV2Host::for_xsoverlay();
    host.unix_ms = 1_700_000_000_000;
    let mut plugin = XsOverlay::default();
    let mut cx = Cx::new(&mut host);
    plugin.enable(&mut cx).unwrap();
    assert_eq!(plugin.on_incoming_message(&mut cx, &raw_nulls), Verdict::Pass);
    let (ep, last) = plugin.last_payload().expect("null fields must not drop");
    assert_eq!(last.content, "still delivered");
    assert!(matches!(
        ep,
        XsOverlayEndpoint::WebSocket {
            port: DEFAULT_WS_PORT,
            ..
        }
    ));

    // Nested embeds, stickers, and multiple recipients are counted without allocating DOM values.
    let rich = json!({
        "content": "",
        "recipients": [{ "id": "1" }, { "id": "2" }],
        "sticker_items": [],
        "stickers": [],
        "embeds": [{ "title": "card", "fields": [{ "name": "k", "value": "v" }] }]
    })
    .to_string();
    let parsed: IncomingMessagePayload = serde_json::from_str(&rich).expect("parse rich");
    assert_eq!(parsed.recipients_len, 2);
    assert_eq!(parsed.embeds_len, 1);
    assert_eq!(infer_event_kind(&parsed), XsOverlayEventKind::GroupDm);
    assert_eq!(message_text(&parsed), "[embed]");
}

#[test]
fn gate_state_skips_storing_overlong_ids_and_host_denial_does_not_panic() {
    let mut gate = XsOverlayGateState::default();
    let huge_id = "9".repeat(MAX_XSOVERLAY_MSG_ID_BYTES + 1);
    assert!(gate.allow_and_record(Some(&huge_id), 1_000));
    assert_eq!(gate.seen_count(), 0);
    assert!(gate.allow_and_record(Some("12345"), 1_000));
    assert_eq!(gate.seen_count(), 1);
    assert!(!gate.allow_and_record(Some("12345"), 1_000));

    let inner = format!("{{\"title\":\"{}\"}}", "x".repeat(300));
    let wrapped = notification_command(&inner);
    let cmd: Value = serde_json::from_str(&wrapped).expect("json");
    assert_eq!(cmd["command"], "SendNotification");
    assert_eq!(cmd["target"], "xsoverlay");
    assert_eq!(cmd["jsonData"], inner.as_str());
    assert!(wrapped.len() <= MAX_OVERLAY_WIRE_BYTES);

    let mut denied_host = MockV2Host::default();
    denied_host.grants.insert(Grant::Gateway);
    denied_host.grants.insert(Grant::IncomingMessage);
    denied_host.grants.insert(Grant::Time);
    let mut plugin = XsOverlay::default();
    let mut cx = Cx::new(&mut denied_host);
    plugin.enable(&mut cx).unwrap();
    let msg = json!({
        "content": "ping",
        "author": { "username": "alice" }
    })
    .to_string();
    plugin.on_incoming_message(&mut cx, &msg);
    let mut cx_v2 = CxV2::new(&mut denied_host);
    plugin.flush_pending(&mut cx_v2);
    assert!(denied_host.overlays.is_empty());
    assert_eq!(denied_host.denials, vec!["local-notifier"]);
}
