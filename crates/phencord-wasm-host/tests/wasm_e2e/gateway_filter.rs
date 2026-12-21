//! End-to-end tests for ABI v2 Gateway subscription filtering, oversized
//! `READY`/`GUILD_CREATE` skipping, and `mentionAvatars` cache population.

#![forbid(unsafe_code)]

use phencord_sdk::types::GatewayEvent;
use phencord_wasm_host::{
   MAX_GATEWAY_LARGE_PAYLOAD_BYTES,
   PluginHealth,
};
use serde_json::{
   Value,
   json,
};

use crate::helpers::host_with_pilot;

#[test]
fn mention_avatars_receives_ready_and_message_and_skips_oversized_large_events() {
   let (mut host, backend) = host_with_pilot("mentionAvatars");
   host
      .enable_plugin("mentionAvatars")
      .expect("enable mentionAvatars");

   // Small READY (well under 400 KiB) must be delivered and populate the user
   // avatar + role icon cache snapshot via the host panel bridge.
   let small_ready = GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    json!({
         "user": { "id": "1001", "avatar": "self_hash" },
         "users": [{ "id": "1002", "avatar": "peer_hash" }],
         "guilds": [{
            "id": "9001",
            "roles": [{ "id": "2001", "icon": "role_hash" }],
            "members": [{ "user": { "id": "1003", "avatar": null, "discriminator": "0003" } }]
         }]
      })
      .to_string(),
      current_user_id: Some("1001".to_owned()),
   };
   assert!(small_ready.payload_json.len() <= MAX_GATEWAY_LARGE_PAYLOAD_BYTES);
   host.dispatch_gateway_event(&small_ready);
   assert_eq!(host.plugin_health("mentionAvatars"), PluginHealth::Active);

   let snap_raw = backend
      .snapshot()
      .v2
      .panel_snapshots
      .get("mentionAvatars")
      .and_then(|m| m.get("mentionAvatars:cache"))
      .cloned()
      .expect("mentionAvatars panel snapshot published");
   let snap: Value = serde_json::from_str(&snap_raw).expect("valid snapshot JSON");
   assert_eq!(
      snap["users"]["1001"],
      "https://cdn.discordapp.com/avatars/1001/self_hash.png?size=32"
   );
   assert_eq!(
      snap["users"]["1002"],
      "https://cdn.discordapp.com/avatars/1002/peer_hash.png?size=32"
   );
   assert_eq!(
      snap["users"]["1003"],
      "https://cdn.discordapp.com/embed/avatars/3.png"
   );
   assert_eq!(
      snap["roles"]["2001"],
      "https://cdn.discordapp.com/role-icons/2001/role_hash.png?size=32"
   );

   // MESSAGE_CREATE populates author + mention avatars too.
   host.dispatch_gateway_event(&GatewayEvent {
      name:            "MESSAGE_CREATE".to_owned(),
      payload_json:    json!({
         "author": { "id": "3001", "avatar": "a_author" },
         "mentions": [{ "id": "3002", "avatar": "mention_hash" }]
      })
      .to_string(),
      current_user_id: Some("1001".to_owned()),
   });
   let msg_snap_raw = backend
      .snapshot()
      .v2
      .panel_snapshots
      .get("mentionAvatars")
      .and_then(|m| m.get("mentionAvatars:cache"))
      .cloned()
      .expect("updated snapshot");
   let msg_snap: Value = serde_json::from_str(&msg_snap_raw).expect("valid JSON");
   assert_eq!(
      msg_snap["users"]["3001"],
      "https://cdn.discordapp.com/avatars/3001/a_author.gif?size=32"
   );
   assert_eq!(
      msg_snap["users"]["3002"],
      "https://cdn.discordapp.com/avatars/3002/mention_hash.png?size=32"
   );

   // Oversized READY & GUILD_CREATE (650 KiB > 400 KiB cap) must be skipped
   // gracefully without trapping, disabling, or altering the cached snapshot.
   let pad = "x".repeat(650 * 1024);
   for ev_name in ["READY", "GUILD_CREATE"] {
      let oversized = GatewayEvent {
         name:            ev_name.to_owned(),
         payload_json:    format!(
            "{{\"user\":{{\"id\":\"9999\",\"avatar\":\"should_skip\"}},\"pad\":\"{pad}\"}}"
         ),
         current_user_id: Some("1001".to_owned()),
      };
      assert!(oversized.payload_json.len() > MAX_GATEWAY_LARGE_PAYLOAD_BYTES);
      host.dispatch_gateway_event(&oversized);
      assert_eq!(
         host.plugin_health("mentionAvatars"),
         PluginHealth::Active,
         "oversized {ev_name} must leave mentionAvatars Active"
      );
      assert!(host.is_active("mentionAvatars"));
   }
   let after_raw = backend
      .snapshot()
      .v2
      .panel_snapshots
      .get("mentionAvatars")
      .and_then(|m| m.get("mentionAvatars:cache"))
      .cloned()
      .expect("snapshot unchanged");
   assert_eq!(after_raw, msg_snap_raw);
}
