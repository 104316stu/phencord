//! Message parsing, null-tolerance, burst, dedup, and permission-denial tests
//! for `xsOverlay`.

use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   Grant,
   LocalOverlayTransport,
   Plugin,
   Verdict,
   helpers::READ_BEFORE,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   DEFAULT_WS_PORT,
   MAX_OVERLAY_WIRE_BYTES,
   XsOverlay,
   XsOverlayEndpoint,
   XsOverlayEventKind,
   message::{
      IncomingMessagePayload,
      MAX_XSOVERLAY_MSG_ID_BYTES,
      XsOverlayGateState,
      infer_event_kind,
      message_text,
   },
   notification_command,
   tests::MockV2Host,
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
   assert_eq!(endpoint, &XsOverlayEndpoint::WebSocket {
      port: 42_123,
      url:  "ws://127.0.0.1:42123/?client=Phencord".to_owned(),
   });

   // Duplicate message ID and stale (>60s) snowflake are rejected.
   let mut cx_v2 = CxV2::new(&mut host);
   plugin.flush_pending(&mut cx_v2);
   assert_eq!(host.overlays.len(), 1);
   assert_eq!(
      host.overlays[0].transport,
      LocalOverlayTransport::WsLoopback
   );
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
   assert_eq!(
      plugin.on_incoming_message(&mut cx, &raw_nulls),
      Verdict::Pass
   );
   let (ep, last) = plugin.last_payload().expect("null fields must not drop");
   assert_eq!(last.content, "still delivered");
   assert!(matches!(ep, XsOverlayEndpoint::WebSocket {
      port: DEFAULT_WS_PORT,
      ..
   }));

   // Nested embeds, stickers, and multiple recipients are counted without
   // allocating DOM values.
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

fn content_of(
   plugin: &mut XsOverlay,
   cx: &mut Cx<'_, crate::XsOverlaySettings>,
   msg: &Value,
) -> String {
   plugin.on_incoming_message(cx, &msg.to_string());
   let (_, sent) = plugin.last_payload().expect("sent");
   sent.content.clone()
}

#[test]
fn mentions_are_shown_with_names() {
   let mut host = MockV2Host::for_xsoverlay();
   host.unix_ms = 1_700_000_000_000;
   let mut plugin = XsOverlay::default();
   let mut cx = Cx::new(&mut host);
   plugin.enable(&mut cx).unwrap();
   let mut hear = |plugin: &mut XsOverlay, name: &str, payload: Value| {
      let event = GatewayEvent {
         name:            name.to_owned(),
         payload_json:    payload.to_string(),
         current_user_id: None,
      };
      plugin.on_gateway_event(&mut cx, &event);
   };
   hear(
      &mut plugin,
      "READY",
      json!({ "guilds": [
      { "id": "1", "roles": [{ "id": "20", "name": "Trip crew" }],
        "channels": [{ "id": "30", "name": "photos" }, { "id": "31", "name": null }],
        "threads": [{ "id": "32", "name": "tickets" }] },
      { "id": "2", "unavailable": true },
   ] }),
   );
   hear(
      &mut plugin,
      "GUILD_CREATE",
      json!({ "id": "3", "channels": [{ "id": "33", "name": "maps" }], "roles": null }),
   );
   hear(
      &mut plugin,
      "CHANNEL_UPDATE",
      json!({ "id": "30", "name": "pictures" }),
   );
   hear(
      &mut plugin,
      "GUILD_ROLE_CREATE",
      json!({ "guild_id": "1", "role": { "id": "21", "name": "a <b>" } }),
   );

   let mut msg = json!({
      "author": { "username": "nora" },
      "mentions": [
         { "id": "10", "username": "leo", "global_name": "Leo", "member": { "nick": "Leo the Great" } },
         { "id": "11", "username": "mia", "global_name": "Mia", "member": { "nick": null } },
         { "id": "12", "username": "kai", "global_name": null },
      ],
   });
   let person = |name: &str| format!("<color=#7289da>{name}</color>");
   let channel = |name: &str| format!("<color=#8a2be2>{name}</color>");
   for (content, shown) in [
      (
         "<@10>, <@!11> and <@12>",
         format!(
            "{}, {} and {}",
            person("@Leo the Great"),
            person("@Mia"),
            person("@kai")
         ),
      ),
      (
         "<@&20> <@&21> <@&22>",
         [
            person("@Trip crew"),
            person("@a &lt;b&gt;"),
            person("@unknown-role"),
         ]
         .join(" "),
      ),
      (
         "<#30><#31><#32> <#33>",
         [
            channel("#pictures"),
            channel("#unknown"),
            channel("#tickets"),
            " ".to_owned(),
            channel("#maps"),
         ]
         .concat(),
      ),
      (
         "hi <a:party_cat:40> <:ok:41> <:o k:1> < <@> 3 <@99",
         "hi :party_cat: :ok: &lt;:o k:1&gt; &lt; &lt;@&gt; 3 &lt;@99".to_owned(),
      ),
   ] {
      msg["content"] = json!(content);
      assert_eq!(content_of(&mut plugin, &mut cx, &msg), shown, "{content}");
   }
}

#[test]
fn messages_from_before_the_plugin_was_switched_on_are_not_sent() {
   let mut host = MockV2Host::for_xsoverlay();
   host.unix_ms = 1_700_000_000_000;
   let mut plugin = XsOverlay::default();
   let mut cx = Cx::new(&mut host);
   plugin.enable(&mut cx).unwrap();
   let msg = json!({ "content": "hi", "author": { "username": "nora" } }).to_string();
   let fields = msg.strip_prefix('{').unwrap();
   plugin.on_incoming_message(&mut cx, &format!("{READ_BEFORE}{fields}"));
   assert!(plugin.last_payload().is_none());
   plugin.on_incoming_message(&mut cx, &msg);
   assert!(plugin.last_payload().is_some());
}
