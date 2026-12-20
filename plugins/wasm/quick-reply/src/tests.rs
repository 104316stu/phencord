//! Unit tests for `QuickReply`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    ChordKey, GatewayEvent, Grant, GrantV2, ImplementedHooks, KeyChord, KeyModifiers, KeybindEvent,
    RestInterceptClass, RestInterceptEvent, RestResponse, SettingKind, SettingValue,
    Settings, ToastKind, Verdict,
};
use serde_json::json;

use crate::decode::{parse_channel_messages_batch, MAX_MSGS_PER_CHANNEL};
use crate::{
    quick_reply_keybinds, QuickReply, QuickReplySettings, SHOULD_MENTION_FOLLOW,
    SHOULD_MENTION_OFF, SHOULD_MENTION_ON,
};

const CH: &str = "100000000000000001";
const M1: &str = "200000000000000001";
const M2: &str = "200000000000000002";
const M3: &str = "200000000000000003";
const U1: &str = "300000000000000001";
const U2: &str = "300000000000000002";

fn kb(key: ChordKey, modifiers: KeyModifiers, token: u64) -> KeybindEvent {
    KeybindEvent {
        chord: KeyChord { key, modifiers },
        gesture_token: token,
    }
}

#[test]
fn manifest_and_settings_match_catalog_exactly() {
    let m = QuickReply::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "quickReply");
    assert_eq!(m.base.name, "QuickReply");
    assert_eq!(
        m.base.description,
        "Reply to (ctrl + up/down) and edit (ctrl + shift + up/down) messages via keybinds"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Chat", "Shortcuts"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert!(m.base.dependencies.is_empty());
    assert_eq!(
        m.base.needs,
        vec![
            Grant::Gateway,
            Grant::OutgoingMessage,
            Grant::IncomingMessage,
            Grant::Notifications,
        ]
    );
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::Keybind,
            GrantV2::DiscordRestIntercept,
            GrantV2::ComposerWrite,
            GrantV2::MessageActions,
        ]
    );
    assert_eq!(
        m.hooks,
        ImplementedHooks::GATEWAY_EVENT
            | ImplementedHooks::OUTGOING_MESSAGE
            | ImplementedHooks::INCOMING_MESSAGE
            | ImplementedHooks::ASYNC_CALLBACKS
            | ImplementedHooks::KEYBIND
    );
    let schema = QuickReplySettings::schema();
    assert_eq!(schema.len(), 2);
    assert_eq!(schema[0].key, "shouldMention");
    assert_eq!(schema[1].key, "ignoreBlockedAndIgnored");
    match &schema[0].kind {
        SettingKind::Select(spec) => {
            assert_eq!(spec.default_val, SHOULD_MENTION_FOLLOW);
            assert_eq!(spec.options.len(), 3);
            assert_eq!(spec.options[1].value, SHOULD_MENTION_ON);
            assert_eq!(spec.options[2].value, SHOULD_MENTION_OFF);
        }
        other => panic!("expected select setting, got {other:?}"),
    }
}

#[test]
fn cycles_messages_skips_blocked_mentions_and_sends_reply() {
    let mut h = TestHarnessV2::<QuickReply>::new();
    h.host_mut().v1.active_channel_id = Some(CH.to_owned());
    h.set_setting(
        "shouldMention",
        SettingValue::String(SHOULD_MENTION_ON.to_owned()),
    );
    h.enable().unwrap();
    assert_eq!(h.host().keybinds, quick_reply_keybinds());
    assert_eq!(
        h.host().rest_intercept_subs,
        vec![RestInterceptClass::ChannelMessages]
    );

    // Seed M1 and M2 via ChannelMessages REST intercept, M3 via MESSAGE_CREATE.
    let _ = h.dispatch_rest_intercept(&RestInterceptEvent {
        class: RestInterceptClass::ChannelMessages,
        status_code: 200,
        channel_id: Some(CH.to_owned()),
        guild_id: None,
        body_json: json!([
            { "id": M1, "content": "first\u{202E} msg", "author": { "id": U1, "username": "alice" } },
            { "id": M2, "content": "blocked msg", "author": { "id": U2, "username": "eve" } }
        ])
        .to_string(),
    });
    h.dispatch_gateway(&GatewayEvent {
        name: "MESSAGE_CREATE".to_owned(),
        payload_json: json!({
            "id": M3,
            "channel_id": CH,
            "content": "newest",
            "author": { "id": U1, "global_name": "Alice" }
        })
        .to_string(),
        current_user_id: None,
    });
    // Mark U2 as blocked (type 2).
    h.dispatch_gateway(&GatewayEvent {
        name: "RELATIONSHIP_ADD".to_owned(),
        payload_json: json!({ "id": U2, "type": 2 }).to_string(),
        current_user_id: None,
    });

    // Ctrl+Up selects M3 (newest), then Ctrl+Up skips blocked M2 and picks M1.
    h.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 11));
    assert_eq!(h.plugin().selected_reply().unwrap().message_id, M3.parse::<u64>().unwrap());
    assert_eq!(h.host().composer_mentions, vec![(CH.to_owned(), U1.to_owned())]);

    h.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 12));
    assert_eq!(h.plugin().selected_reply().unwrap().message_id, M1.parse::<u64>().unwrap());
    assert!(h.host().typed_toasts.last().unwrap().0.contains("first msg"));

    // Outgoing message turns into send_message with reply_to_message_id = Some(M1).
    let verdict = h.dispatch_outgoing(&json!({ "content": "hello back" }).to_string());
    assert_eq!(verdict, Verdict::Block);
    assert!(h.plugin().selected_reply().is_none());
    assert_eq!(h.host().sent_messages.len(), 1);
    let (send_id, ch, content, reply_to, tok) = h.host().sent_messages[0].clone();
    assert_eq!(ch, CH);
    assert_eq!(content, "hello back");
    assert_eq!(reply_to.as_deref(), Some(M1));
    assert_eq!(tok, None);

    h.dispatch_rest_response(
        send_id,
        Ok(&RestResponse {
            status_code: 500,
            body_json: "{}".to_owned(),
        }),
    );
    assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Failure);
}

#[test]
fn escape_arrow_down_delete_and_disable_clear_state() {
    let mut h = TestHarnessV2::<QuickReply>::new();
    h.host_mut().v1.active_channel_id = Some(CH.to_owned());
    h.set_setting(
        "shouldMention",
        SettingValue::String(SHOULD_MENTION_OFF.to_owned()),
    );
    h.enable().unwrap();

    // Fill past MAX_MSGS_PER_CHANNEL to confirm bounded ring buffer.
    for i in 0..(MAX_MSGS_PER_CHANNEL as u64 + 10) {
        let mid = format!("{}", 400_000_000_000_000_000u64 + i);
        let _ = h.dispatch_incoming(
            &json!({
                "id": mid,
                "channel_id": CH,
                "content": format!("m{i}"),
                "author": { "id": U1, "username": "alice" }
            })
            .to_string(),
        );
    }

    h.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 1));
    assert!(h.plugin().selected_reply().is_some());
    assert!(h.host().composer_mentions.is_empty());

    // Ctrl+Down past newest cancels selection.
    h.dispatch_keybind(&kb(ChordKey::ArrowDown, KeyModifiers::CTRL, 2));
    assert!(h.plugin().selected_reply().is_none());

    // Bare Escape or Ctrl+Escape cancels active selection.
    h.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 3));
    h.dispatch_keybind(&kb(ChordKey::Escape, KeyModifiers::CTRL, 4));
    assert!(h.plugin().selected_reply().is_none());

    h.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 5));
    h.dispatch_keybind(&kb(ChordKey::Escape, KeyModifiers::EMPTY, 6));
    assert!(h.plugin().selected_reply().is_none());

    // MESSAGE_DELETE drops active selection.
    h.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 7));
    let sel_id = h.plugin().selected_reply().unwrap().message_id.to_string();
    h.dispatch_gateway(&GatewayEvent {
        name: "MESSAGE_DELETE".to_owned(),
        payload_json: json!({ "id": sel_id, "channel_id": CH }).to_string(),
        current_user_id: None,
    });
    assert!(h.plugin().selected_reply().is_none());

    h.disable();
    assert!(h.host().keybinds.is_empty());
    assert!(h.host().rest_intercept_subs.is_empty());
}

#[test]
fn message_batch_skips_nulls_and_drains_past_cap() {
    let fallback_ch = CH.parse::<u64>().ok();
    let with_nulls = json!([
        null,
        { "id": M1, "content": "one", "author": { "id": U1, "username": "alice" } },
        null,
        { "id": M2, "content": "two", "author": { "id": U2, "username": "bob" } },
        null
    ])
    .to_string();
    let parsed = parse_channel_messages_batch(&with_nulls, fallback_ch);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].message_id, M1.parse::<u64>().unwrap());
    assert_eq!(parsed[1].message_id, M2.parse::<u64>().unwrap());

    let mut raw = vec![serde_json::Value::Null];
    for i in 0..(MAX_MSGS_PER_CHANNEL as u64 + 10) {
        if i % 5 == 0 {
            raw.push(serde_json::Value::Null);
        }
        raw.push(json!({
            "id": format!("{}", 500_000_000_000_000_000u64 + i),
            "content": format!("msg-{i}"),
            "author": { "id": U1, "username": "alice" }
        }));
    }
    raw.push(serde_json::Value::Null);
    let capped = parse_channel_messages_batch(&serde_json::to_string(&raw).unwrap(), fallback_ch);
    assert_eq!(capped.len(), MAX_MSGS_PER_CHANNEL);
    assert_eq!(capped[0].message_id, 500_000_000_000_000_000u64);
    assert_eq!(
        capped[MAX_MSGS_PER_CHANNEL - 1].message_id,
        500_000_000_000_000_000u64 + MAX_MSGS_PER_CHANNEL as u64 - 1
    );
}

#[test]
fn shift_arrow_bindings_toggle_mention_and_silent_reply() {
    let binds = quick_reply_keybinds();
    assert_eq!(binds.len(), 5);
    let ctrl_shift = KeyModifiers::CTRL | KeyModifiers::SHIFT;
    assert!(binds.contains(&KeyChord {
        key: ChordKey::ArrowUp,
        modifiers: ctrl_shift,
    }));
    assert!(binds.contains(&KeyChord {
        key: ChordKey::ArrowDown,
        modifiers: ctrl_shift,
    }));

    // With shouldMention ON, Ctrl+Shift+Up/Down selects silently without mentioning.
    let mut h_on = TestHarnessV2::<QuickReply>::new();
    h_on.host_mut().v1.active_channel_id = Some(CH.to_owned());
    h_on.set_setting(
        "shouldMention",
        SettingValue::String(SHOULD_MENTION_ON.to_owned()),
    );
    h_on.enable().unwrap();
    for (id, text) in [(M1, "older"), (M2, "newer")] {
        let _ = h_on.dispatch_incoming(
            &json!({
                "id": id,
                "channel_id": CH,
                "content": text,
                "author": { "id": U1, "username": "alice" }
            })
            .to_string(),
        );
    }
    h_on.dispatch_keybind(&kb(ChordKey::ArrowUp, ctrl_shift, 1));
    assert_eq!(
        h_on.plugin().selected_reply().unwrap().message_id,
        M2.parse::<u64>().unwrap()
    );
    assert!(h_on.host().composer_mentions.is_empty());
    assert!(h_on
        .host()
        .typed_toasts
        .last()
        .unwrap()
        .0
        .starts_with("Replying silently to "));

    h_on.dispatch_keybind(&kb(ChordKey::ArrowUp, ctrl_shift, 2));
    assert_eq!(
        h_on.plugin().selected_reply().unwrap().message_id,
        M1.parse::<u64>().unwrap()
    );
    assert!(h_on.host().composer_mentions.is_empty());

    h_on.dispatch_keybind(&kb(ChordKey::ArrowDown, ctrl_shift, 3));
    assert_eq!(
        h_on.plugin().selected_reply().unwrap().message_id,
        M2.parse::<u64>().unwrap()
    );
    assert!(h_on.host().composer_mentions.is_empty());

    // With shouldMention OFF, Ctrl+Shift+ArrowUp toggles mention ON (including same message).
    let mut h_off = TestHarnessV2::<QuickReply>::new();
    h_off.host_mut().v1.active_channel_id = Some(CH.to_owned());
    h_off.set_setting(
        "shouldMention",
        SettingValue::String(SHOULD_MENTION_OFF.to_owned()),
    );
    h_off.enable().unwrap();
    let _ = h_off.dispatch_incoming(
        &json!({
            "id": M1,
            "channel_id": CH,
            "content": "only",
            "author": { "id": U1, "username": "alice" }
        })
        .to_string(),
    );
    h_off.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 10));
    assert!(h_off.host().composer_mentions.is_empty());

    h_off.dispatch_keybind(&kb(ChordKey::ArrowUp, ctrl_shift, 11));
    assert_eq!(
        h_off.host().composer_mentions,
        vec![(CH.to_owned(), U1.to_owned())]
    );
    assert!(h_off
        .host()
        .typed_toasts
        .last()
        .unwrap()
        .0
        .starts_with("Replying to "));

    // Repeating Ctrl+Shift+ArrowUp on the same message with mention already ON does not double-mention.
    h_off.dispatch_keybind(&kb(ChordKey::ArrowUp, ctrl_shift, 12));
    assert_eq!(h_off.host().composer_mentions.len(), 1);
}
