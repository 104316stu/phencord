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
   show_at:    bool,
   show_roles: bool,
   published:  Vec<(String, String)>,
   cleared:    Vec<String>,
   queries:    Vec<Vec<StoreQuery>>,
   next_req:   u64,
}

impl Default for MockHost {
   fn default() -> Self {
      Self {
         show_at:    true,
         show_roles: true,
         published:  Vec::new(),
         cleared:    Vec::new(),
         queries:    Vec::new(),
         next_req:   0,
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
      self.published.push((panel_id.to_owned(), json.to_owned()));
      Ok(())
   }
   fn clear_panel_snapshot(&mut self, panel_id: &str) -> Result<(), HostError> {
      self.cleared.push(panel_id.to_owned());
      Ok(())
   }
   fn store_read(&mut self, queries: &[StoreQuery]) -> Result<u64, HostError> {
      self.next_req += 1;
      self.queries.push(queries.to_vec());
      Ok(self.next_req)
   }
}

#[test]
fn url_builders_validate_snowflakes_and_hashes() {
   assert_eq!(
      user_avatar_url("123456789012345678", Some("abc_123")).as_deref(),
      Some("https://cdn.discordapp.com/avatars/123456789012345678/abc_123.png?size=32")
   );
   assert_eq!(
      user_avatar_url("123456789012345678", Some("a_deadbeef")).as_deref(),
      Some("https://cdn.discordapp.com/avatars/123456789012345678/a_deadbeef.gif?size=32")
   );
   let default_url = user_avatar_url("4194304", None).expect("default avatar");
   assert_eq!(
      default_url,
      "https://cdn.discordapp.com/embed/avatars/1.png"
   );
   assert_eq!(user_avatar_url("0", Some("abc")), None);
   assert_eq!(user_avatar_url("abc", Some("abc")), None);
   assert_eq!(user_avatar_url("42", Some("../evil")), None);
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
