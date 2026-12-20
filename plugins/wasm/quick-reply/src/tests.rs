//! Unit tests for `QuickReply`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   ChordKey,
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   KeyChord,
   KeyModifiers,
   KeybindEvent,
   RestInterceptClass,
   RestInterceptEvent,
   SettingKind,
   SettingValue,
   Settings,
   Verdict,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   QuickReply,
   QuickReplySettings,
   SHOULD_MENTION_FOLLOW,
   SHOULD_MENTION_OFF,
   SHOULD_MENTION_ON,
   decode::{
      MAX_MSGS_PER_CHANNEL,
      parse_channel_messages_batch,
   },
   quick_reply_keybinds,
};

const CH: &str = "100000000000000001";
const GUILD: &str = "900000000000000001";
const M1: &str = "200000000000000001";
const M2: &str = "200000000000000002";
const M3: &str = "200000000000000003";
const U1: &str = "300000000000000001";
const U2: &str = "300000000000000002";
const U3: &str = "300000000000000003";

fn kb(key: ChordKey, modifiers: KeyModifiers, token: u64) -> KeybindEvent {
   KeybindEvent {
      chord:         KeyChord { key, modifiers },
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
      "Reply to messages using ctrl + up/down (ctrl + shift toggles mention)"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Chat", "Shortcuts"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::OutgoingMessage,
      Grant::IncomingMessage,
      Grant::Notifications,
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::Keybind,
      GrantV2::DiscordRestIntercept,
      GrantV2::ComposerWrite,
   ]);
   assert!(m.gateway_events.contains(&"READY".to_owned()));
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
      },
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
   assert_eq!(h.host().rest_intercept_subs, vec![
      RestInterceptClass::ChannelMessages
   ]);

   // Seed M1 and M2 via ChannelMessages REST intercept, M3 via MESSAGE_CREATE.
   let _ = h.dispatch_rest_intercept(&RestInterceptEvent {
      class:       RestInterceptClass::ChannelMessages,
      status_code: 200,
      channel_id:  Some(CH.to_owned()),
      guild_id:    Some(GUILD.to_owned()),
      body_json:   json!([
          { "id": M1, "content": "first\u{202E} msg", "author": { "id": U1, "username": "alice" } },
          { "id": M2, "content": "blocked msg", "author": { "id": U2, "username": "eve" } }
      ])
      .to_string(),
   });
   h.dispatch_gateway(&GatewayEvent {
      name:            "MESSAGE_CREATE".to_owned(),
      payload_json:    json!({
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
      name:            "RELATIONSHIP_ADD".to_owned(),
      payload_json:    json!({ "id": U2, "type": 2 }).to_string(),
      current_user_id: None,
   });

   // Ctrl+Up selects M3 (newest), then Ctrl+Up skips blocked M2 and picks M1.
   h.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 11));
   assert_eq!(
      h.plugin().selected_reply().unwrap().message_id,
      M3.parse::<u64>().unwrap()
   );
   assert_eq!(h.host().composer_mentions, vec![(
      CH.to_owned(),
      U1.to_owned()
   )]);

   h.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 12));
   assert_eq!(
      h.plugin().selected_reply().unwrap().message_id,
      M1.parse::<u64>().unwrap()
   );
   assert!(
      h.host()
         .typed_toasts
         .last()
         .unwrap()
         .0
         .contains("first msg")
   );

   // Outgoing message is rewritten in-place (no Block, no send_message
   // double-post).
   let outgoing = json!({
      "content": "hello back",
      "attachments": [{ "id": "0", "filename": "photo.png" }],
      "sticker_ids": ["700000000000000001"],
      "flags": 4,
      "nonce": "123456789",
      "allowed_mentions": { "parse": ["users"], "users": [U1] }
   });
   let verdict = h.dispatch_outgoing(&outgoing.to_string());
   let Verdict::Modified(rewritten) = verdict else {
      panic!("expected Verdict::Modified, got {verdict:?}");
   };
   assert!(h.plugin().selected_reply().is_none());
   assert!(h.host().sent_messages.is_empty());
   let parsed: Value = serde_json::from_str(&rewritten).unwrap();
   assert_eq!(parsed["content"], "hello back");
   assert_eq!(parsed["attachments"], outgoing["attachments"]);
   assert_eq!(parsed["sticker_ids"], outgoing["sticker_ids"]);
   assert_eq!(parsed["flags"], 4);
   assert_eq!(parsed["nonce"], "123456789");
   assert_eq!(
      parsed["message_reference"],
      json!({ "channel_id": CH, "message_id": M1, "guild_id": GUILD })
   );
   assert_eq!(
      parsed["allowed_mentions"],
      json!({ "parse": ["users"], "users": [U1], "replied_user": true })
   );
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
      name:            "MESSAGE_DELETE".to_owned(),
      payload_json:    json!({ "id": sel_id, "channel_id": CH }).to_string(),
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
   let parsed = parse_channel_messages_batch(&with_nulls, fallback_ch, None);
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
   let capped =
      parse_channel_messages_batch(&serde_json::to_string(&raw).unwrap(), fallback_ch, None);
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
      key:       ChordKey::ArrowUp,
      modifiers: ctrl_shift,
   }));
   assert!(binds.contains(&KeyChord {
      key:       ChordKey::ArrowDown,
      modifiers: ctrl_shift,
   }));

   // With shouldMention ON, Ctrl+Shift+Up/Down selects silently without
   // mentioning.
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
   assert!(
      h_on
         .host()
         .typed_toasts
         .last()
         .unwrap()
         .0
         .starts_with("Replying silently to ")
   );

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

   // With shouldMention OFF, Ctrl+Shift+ArrowUp toggles mention ON (including
   // same message).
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
   assert_eq!(h_off.host().composer_mentions, vec![(
      CH.to_owned(),
      U1.to_owned()
   )]);
   assert!(
      h_off
         .host()
         .typed_toasts
         .last()
         .unwrap()
         .0
         .starts_with("Replying to ")
   );

   // Repeating Ctrl+Shift+ArrowUp on the same message with mention already ON
   // does not double-mention.
   h_off.dispatch_keybind(&kb(ChordKey::ArrowUp, ctrl_shift, 12));
   assert_eq!(h_off.host().composer_mentions.len(), 1);
}

#[test]
fn silent_attachment_reply_and_ready_blocked_users() {
   let mut h = TestHarnessV2::<QuickReply>::new();
   h.host_mut().v1.active_channel_id = Some(CH.to_owned());
   h.set_setting(
      "shouldMention",
      SettingValue::String(SHOULD_MENTION_OFF.to_owned()),
   );
   h.enable().unwrap();

   // Seed pre-session blocked users via READY (both `id` and `user_id` shapes,
   // ignoring nulls, non-objects, and non-blocked relationships).
   h.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    json!({
         "user": { "id": "800000000000000001" },
         "relationships": [
            null,
            42,
            { "id": "not-a-snowflake", "type": 2 },
            { "id": U2, "type": 2 },
            { "user_id": U3, "type": 2 },
            { "id": U1, "type": 1 }
         ]
      })
      .to_string(),
      current_user_id: None,
   });
   // `relationships: null` leaves the seeded blocked set intact.
   h.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    json!({ "relationships": null }).to_string(),
      current_user_id: None,
   });

   for (id, author, text) in [
      (M1, U1, "friend msg"),
      (M2, U2, "pre-session blocked id"),
      (M3, U3, "pre-session blocked user_id"),
   ] {
      let _ = h.dispatch_incoming(
         &json!({
            "id": id,
            "channel_id": CH,
            "content": text,
            "author": { "id": author, "username": "user" }
         })
         .to_string(),
      );
   }

   // Ctrl+Up skips both pre-session blocked users (M3 and M2) and selects M1.
   h.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 1));
   assert_eq!(
      h.plugin().selected_reply().unwrap().message_id,
      M1.parse::<u64>().unwrap()
   );

   // Attachment-only reply with no existing `allowed_mentions` or `guild_id`.
   let attachment_only = json!({
      "content": "",
      "attachments": [{ "id": "0", "filename": "clip.png" }],
      "nonce": "98765"
   });
   let Verdict::Modified(rewritten) = h.dispatch_outgoing(&attachment_only.to_string()) else {
      panic!("expected Verdict::Modified for attachment-only reply");
   };
   let parsed: Value = serde_json::from_str(&rewritten).unwrap();
   assert_eq!(parsed["attachments"], attachment_only["attachments"]);
   assert_eq!(parsed["nonce"], "98765");
   assert_eq!(
      parsed["message_reference"],
      json!({ "channel_id": CH, "message_id": M1 })
   );
   assert_eq!(parsed["allowed_mentions"], json!({ "replied_user": false }));
   assert!(h.host().sent_messages.is_empty());

   // `READY` with empty `relationships` clears stale pre-session blocks.
   h.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    json!({ "relationships": [] }).to_string(),
      current_user_id: None,
   });
   h.dispatch_keybind(&kb(ChordKey::ArrowUp, KeyModifiers::CTRL, 2));
   assert_eq!(
      h.plugin().selected_reply().unwrap().message_id,
      M3.parse::<u64>().unwrap()
   );

   // Slash commands and cross-channel outgoing payloads pass untouched.
   assert_eq!(
      h.dispatch_outgoing(&json!({ "content": "/shrug" }).to_string()),
      Verdict::Pass
   );
   assert_eq!(
      h.dispatch_outgoing(
         &json!({ "content": "wrong ch", "channel_id": "100000000000000099" }).to_string()
      ),
      Verdict::Pass
   );
   assert!(h.plugin().selected_reply().is_some());
}
