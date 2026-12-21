//! Unit tests for `mentionAvatars` URL builders, chunking bounds, Gateway/Store
//! ingestion, settings sync, and clean disable teardown.

#![forbid(unsafe_code)]

use phencord_sdk::{
   CxV2,
   GatewayEvent,
   HostApi,
   HostApiV2,
   HostError,
   PluginV2,
   SettingReader,
   SettingValue,
   types::{
      LogLevel,
      NarratorUtterance,
      ThemeToken,
      UiBadge,
      UiMenuItem,
      UiPanelItem,
   },
   types_v2_rest::{
      StoreQuery,
      StoreSnapshotEntry,
   },
};
use serde_json::{
   Value,
   json,
};

use super::*;

struct MockHost {
   show_at:        bool,
   show_roles:     bool,
   published:      Vec<(String, String)>,
   cleared:        Vec<String>,
   queries:        Vec<Vec<StoreQuery>>,
   next_req:       u64,
   fail_remaining: usize,
}

impl Default for MockHost {
   fn default() -> Self {
      Self {
         show_at:        true,
         show_roles:     true,
         published:      Vec::new(),
         cleared:        Vec::new(),
         queries:        Vec::new(),
         next_req:       0,
         fail_remaining: 0,
      }
   }
}

impl SettingReader for MockHost {
   fn get_bool(&self, key: &str) -> Option<bool> {
      match key {
         "showAtSymbol" => Some(self.show_at),
         "showRoleIcons" => Some(self.show_roles),
         _ => None,
      }
   }
   fn get_string(&self, _: &str) -> Option<String> {
      None
   }
   fn get_number(&self, _: &str) -> Option<f64> {
      None
   }
}

impl HostApi for MockHost {
   fn log(&mut self, _: LogLevel, _: &str) {}
   fn now_ms(&mut self) -> Result<u64, HostError> {
      Ok(0)
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      Ok(0)
   }
   fn store_get(&mut self, _: &str) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn store_set(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_remove(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn is_own_account(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn is_foreign_user(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn emit_local_notice(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_call_idle_policy(&mut self, _: bool, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn set_notification_volume_scale(&mut self, _: Option<f32>) -> Result<(), HostError> {
      Ok(())
   }
   fn set_volume_boost(&mut self, _: Option<f64>) -> Result<(), HostError> {
      Ok(())
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      Ok(None)
   }
   fn request_streamer_mode(&mut self, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_speak(&mut self, _: &NarratorUtterance) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn show_toast(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_badge(&mut self, _: &UiBadge) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_badge(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_panel_item(&mut self, _: &UiPanelItem) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_panel_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn register_menu_item(&mut self, _: &UiMenuItem) -> Result<(), HostError> {
      Ok(())
   }
   fn unregister_menu_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_css(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn set_semantic_tokens(&mut self, _: &[ThemeToken]) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      Ok(())
   }
}

impl HostApiV2 for MockHost {
   fn publish_panel_snapshot(&mut self, panel_id: &str, json: &str) -> Result<(), HostError> {
      if self.fail_remaining > 0 {
         self.fail_remaining -= 1;
         return Err(HostError::LimitExceeded);
      }
      self.published.push((panel_id.to_owned(), json.to_owned()));
      Ok(())
   }
   fn clear_panel_snapshot(&mut self, panel_id: &str) -> Result<(), HostError> {
      self.cleared.push(panel_id.to_owned());
      Ok(())
   }
   fn store_read(&mut self, queries: &[StoreQuery]) -> Result<u64, HostError> {
      assert!(
         queries.len() <= 16,
         "store_read exceeded MAX_STORE_READ_BATCH (16): {}",
         queries.len()
      );
      self.next_req += 1;
      self.queries.push(queries.to_vec());
      Ok(self.next_req)
   }
}

#[test]
fn url_builders_validate_snowflakes_and_hashes() {
   assert_eq!(
      user_avatar_url("123456789012345678", Some("abc_123"), None).as_deref(),
      Some("https://cdn.discordapp.com/avatars/123456789012345678/abc_123.png?size=32")
   );
   assert_eq!(
      user_avatar_url("123456789012345678", Some("a_deadbeef"), Some("0001")).as_deref(),
      Some("https://cdn.discordapp.com/avatars/123456789012345678/a_deadbeef.gif?size=32")
   );
   // Migrated accounts ("0" or absent) use `(uid >> 22) % 6`.
   let default_url = user_avatar_url("4194304", None, None).expect("default avatar");
   assert_eq!(
      default_url,
      "https://cdn.discordapp.com/embed/avatars/1.png"
   );
   assert_eq!(
      user_avatar_url("4194304", None, Some("0")).as_deref(),
      Some("https://cdn.discordapp.com/embed/avatars/1.png")
   );
   // Legacy accounts / bots with non-zero discriminators use `disc % 5`.
   assert_eq!(
      user_avatar_url("4194304", None, Some("0003")).as_deref(),
      Some("https://cdn.discordapp.com/embed/avatars/3.png")
   );
   assert_eq!(
      user_avatar_url("4194304", None, Some("1235")).as_deref(),
      Some("https://cdn.discordapp.com/embed/avatars/0.png")
   );
   assert_eq!(user_avatar_url("0", Some("abc"), None), None);
   assert_eq!(user_avatar_url("abc", Some("abc"), None), None);
   assert_eq!(user_avatar_url("42", Some("../evil"), None), None);
   assert_eq!(
      role_icon_url("999", Some("rolehash_1")).as_deref(),
      Some("https://cdn.discordapp.com/role-icons/999/rolehash_1.png?size=32")
   );
   assert_eq!(role_icon_url("999", None), None);
   assert_eq!(role_icon_url("999", Some("a/b")), None);
   assert_eq!(role_icon_url("0", Some("hash")), None);
}

#[test]
fn chunk_snapshots_respects_size_limit_and_replace_semantics() {
   let users: Vec<(String, String)> = (1..=450)
      .map(|i| {
         (
            i.to_string(),
            format!("https://cdn.discordapp.com/avatars/{i}/deadbeefdeadbeef.png?size=32"),
         )
      })
      .collect();
   let chunks = chunk_snapshots(true, false, true, true, false, &users, &[]);
   assert!(chunks.len() >= 2, "expected multiple bounded chunks");
   for (idx, c) in chunks.iter().enumerate() {
      assert!(c.len() <= MAX_SNAPSHOT_BYTES, "chunk {idx} exceeded cap");
      let parsed: Value = serde_json::from_str(c).expect("valid json");
      assert_eq!(parsed["replace"], idx == 0);
      assert_eq!(parsed["show_at_symbol"], false);
      assert_eq!(parsed["show_role_icons"], true);
   }
}

#[test]
fn lifecycle_gateway_store_settings_and_disable_sync_cleanly() {
   let m = MentionAvatars::manifest_v2();
   assert_eq!(m.base.id, "mentionAvatars");
   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec!["showAtSymbol", "showRoleIcons"]);

   let mut host = MockHost {
      show_at: false,
      show_roles: true,
      ..MockHost::default()
   };
   let mut plugin = MentionAvatars::default();
   {
      let mut cx = CxV2::new(&mut host);
      plugin.enable_v2(&mut cx).expect("enable");
   }
   assert!(plugin.is_enabled());
   assert_eq!(host.published.len(), 1);
   let init: Value = serde_json::from_str(&host.published[0].1).unwrap();
   assert_eq!(init["enabled"], true);
   assert_eq!(init["show_at_symbol"], false);
   assert_eq!(init["show_role_icons"], true);
   assert_eq!(init["replace"], true);
   assert_eq!(host.queries, vec![vec![StoreQuery::GuildList]]);

   // Store GuildList triggers GuildRoles read, which populates role icons.
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_store_response(
         &mut cx,
         1,
         Ok(&[StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(json!(["700"]).to_string()),
         }]),
      );
   }
   assert_eq!(host.queries.len(), 2);
   assert_eq!(host.queries[1], vec![StoreQuery::GuildRoles(
      "700".to_owned()
   )]);

   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_store_response(
         &mut cx,
         2,
         Ok(&[StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(
               json!([
                  { "id": "800", "icon": "rhash800" },
                  { "id": "801", "icon": null }
               ])
               .to_string(),
            ),
         }]),
      );
   }
   assert_eq!(plugin.cached_counts(), (0, 1));
   let store_snap: Value = serde_json::from_str(&host.published.last().unwrap().1).unwrap();
   assert_eq!(
      store_snap["roles"]["800"],
      "https://cdn.discordapp.com/role-icons/800/rhash800.png?size=32"
   );

   // Gateway MESSAGE_CREATE captures author + mentions, deduplicating unchanged
   // entries on repeat delivery.
   let msg_ev = GatewayEvent {
      name:            "MESSAGE_CREATE".to_owned(),
      payload_json:    json!({
         "author": { "id": "101", "avatar": "a_anim" },
         "mentions": [{ "id": "102", "avatar": null }]
      })
      .to_string(),
      current_user_id: None,
   };
   let count_before = host.published.len();
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_gateway_event_v2(&mut cx, &msg_ev);
      assert_eq!(plugin.cached_counts(), (2, 1));
      plugin.on_gateway_event_v2(&mut cx, &msg_ev);
   }
   assert_eq!(host.published.len(), count_before + 1);

   // Setting change syncs flags immediately.
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_setting_changed_v2(&mut cx, "showRoleIcons", &SettingValue::Bool(false));
   }
   let after_set: Value = serde_json::from_str(&host.published.last().unwrap().1).unwrap();
   assert_eq!(after_set["show_role_icons"], false);

   // Disable clears internal cache, emits enabled=false, and clears panel.
   {
      let mut cx = CxV2::new(&mut host);
      plugin.disable_v2(&mut cx);
   }
   assert!(!plugin.is_enabled());
   assert_eq!(plugin.cached_counts(), (0, 0));
   let off: Value = serde_json::from_str(&host.published.last().unwrap().1).unwrap();
   assert_eq!(off["enabled"], false);
   assert_eq!(host.cleared, vec![PANEL_ID.to_owned()]);
}

#[test]
fn startup_guild_roles_chunks_to_16_and_rate_limited_deltas_retry() {
   let mut host = MockHost::default();
   let mut plugin = MentionAvatars::default();
   {
      let mut cx = CxV2::new(&mut host);
      plugin.enable_v2(&mut cx).expect("enable");
   }
   // 25 guilds -> chunked into [16, 9] batches (never exceeding 16).
   let guild_ids: Vec<String> = (1000..1025).map(|i| i.to_string()).collect();
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_store_response(
         &mut cx,
         1,
         Ok(&[StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(json!(guild_ids).to_string()),
         }]),
      );
   }
   assert_eq!(host.queries.len(), 3);
   assert_eq!(host.queries[1].len(), 16);
   assert_eq!(host.queries[2].len(), 9);

   // Rate-limit first MESSAGE_CREATE publish: unsent avatar must remain queued
   // and flush on the next callback (even with an already-seen user).
   host.fail_remaining = 1;
   let msg_new = GatewayEvent {
      name:            "MESSAGE_CREATE".to_owned(),
      payload_json:    json!({
         "author": { "id": "555", "avatar": "freshhash", "discriminator": "0004" }
      })
      .to_string(),
      current_user_id: None,
   };
   let count_before = host.published.len();
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_gateway_event_v2(&mut cx, &msg_new);
   }
   assert_eq!(host.published.len(), count_before);
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_gateway_event_v2(&mut cx, &msg_new);
   }
   assert_eq!(host.published.len(), count_before + 1);
   let recovered: Value = serde_json::from_str(&host.published.last().unwrap().1).unwrap();
   assert_eq!(
      recovered["users"]["555"],
      "https://cdn.discordapp.com/avatars/555/freshhash.png?size=32"
   );

   // Large mixed user+role delta test verifying every emitted chunk fits.
   let big_users: Vec<(String, String)> = (1..=600u64)
      .map(|i| {
         let id = 100_000_000_000_000_000u64 + i;
         (
            id.to_string(),
            format!("https://cdn.discordapp.com/avatars/{id}/deadbeefdeadbeef.png?size=32"),
         )
      })
      .collect();
   let big_roles: Vec<(String, String)> = (1..=300u64)
      .map(|i| {
         let id = 200_000_000_000_000_000u64 + i;
         (
            id.to_string(),
            format!("https://cdn.discordapp.com/role-icons/{id}/cafebabecafebabe.png?size=32"),
         )
      })
      .collect();
   let chunks = chunk_snapshots(true, true, true, true, false, &big_users, &big_roles);
   assert!(chunks.len() >= 4, "got {} chunks", chunks.len());
   for c in &chunks {
      assert!(c.len() <= MAX_SNAPSHOT_BYTES);
   }
}

#[test]
fn manifest_declares_gateway_event_hook() {
   let m = MentionAvatars::manifest_v2();
   assert!(
      m.hooks
         .contains(phencord_sdk::ImplementedHooks::GATEWAY_EVENT),
      "mentionAvatars must declare ImplementedHooks::GATEWAY_EVENT"
   );
   assert!(
      m.hooks
         .contains(phencord_sdk::ImplementedHooks::ASYNC_CALLBACKS)
   );
   assert!(m.gateway_events.iter().any(|e| e == "READY"));
   assert!(m.gateway_events.iter().any(|e| e == "MESSAGE_CREATE"));
}

#[test]
fn unhandled_event_with_invalid_json_returns_cleanly_and_typed_events_parse() {
   let mut host = MockHost::default();
   let mut plugin = MentionAvatars::default();
   {
      let mut cx = CxV2::new(&mut host);
      plugin.enable_v2(&mut cx).expect("enable");
   }
   let published_before = host.published.len();

   // Unhandled event name with broken JSON must return immediately without
   // error, panic, or snapshot publication.
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_gateway_event_v2(&mut cx, &GatewayEvent {
         name:            "TYPING_START".to_owned(),
         payload_json:    "{not valid json".to_owned(),
         current_user_id: None,
      });
   }
   assert_eq!(host.published.len(), published_before);
   assert_eq!(plugin.cached_counts(), (0, 0));

   // READY with numeric/string snowflakes, extra fields, and nested guild
   // roles + members populates both caches via typed structs.
   let ready_ev = GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    json!({
         "v": 10,
         "session_id": "sess-ignored",
         "user": { "id": "10", "avatar": "selfhash", "bio": "ignored" },
         "users": [{ "id": 11, "avatar": "u11hash", "discriminator": "0" }],
         "guilds": [{
            "id": "900",
            "properties": { "name": "Ignored" },
            "roles": [{ "id": "20", "icon": "r20hash", "permissions": "0" }],
            "members": [{ "user": { "id": "12", "avatar": null, "discriminator": "0002" } }]
         }]
      })
      .to_string(),
      current_user_id: None,
   };
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_gateway_event_v2(&mut cx, &ready_ev);
   }
   assert_eq!(plugin.cached_counts(), (3, 1));
   let snap: Value = serde_json::from_str(&host.published.last().unwrap().1).unwrap();
   assert_eq!(
      snap["users"]["10"],
      "https://cdn.discordapp.com/avatars/10/selfhash.png?size=32"
   );
   assert_eq!(
      snap["users"]["11"],
      "https://cdn.discordapp.com/avatars/11/u11hash.png?size=32"
   );
   assert_eq!(
      snap["users"]["12"],
      "https://cdn.discordapp.com/embed/avatars/2.png"
   );
   assert_eq!(
      snap["roles"]["20"],
      "https://cdn.discordapp.com/role-icons/20/r20hash.png?size=32"
   );
}
