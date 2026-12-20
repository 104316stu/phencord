//! Unit tests for `serverInfo` (including zero-DOM Gateway, coalescing, and
//! compact fallback).

use std::collections::BTreeMap;

use phencord_sdk::{
   CxV2,
   GatewayEvent,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   MenuKind,
   MenuTarget,
   NarratorUtterance,
   PluginV2,
   SettingReader,
   StoreQuery,
   StoreSnapshotEntry,
   ThemeToken,
   ToastKind,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};
use serde_json::json;

use crate::{
   ServerInfo,
   extract_server_info,
   model::{
      ServerInfoExtra,
      ServerInfoSummary,
      build_panel_snapshot_json,
   },
};

const GID_ALPHA: &str = "110000000000001000";
const GID_PHOENIX: &str = "110000000000005050";
const UID_OWNER: &str = "100000000000000500";

#[derive(Default)]
struct MockServerHost {
   menus:          Vec<MenuKind>,
   toasts:         Vec<(String, ToastKind)>,
   store_reads:    Vec<(u64, Vec<StoreQuery>)>,
   cancelled:      Vec<u64>,
   panels:         Vec<(String, String)>,
   cleared_panels: Vec<String>,
   css:            Option<String>,
   next_req_id:    u64,
}

impl SettingReader for MockServerHost {
   fn get_bool(&self, _: &str) -> Option<bool> {
      None
   }
   fn get_string(&self, _: &str) -> Option<String> {
      None
   }
   fn get_number(&self, _: &str) -> Option<f64> {
      None
   }
}

impl HostApi for MockServerHost {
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
   fn set_css(&mut self, css: &str) -> Result<(), HostError> {
      self.css = Some(css.to_owned());
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      self.css = None;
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

impl HostApiV2 for MockServerHost {
   fn register_menu_contributor(&mut self, kinds: &[MenuKind]) -> Result<(), HostError> {
      self.menus = kinds.to_vec();
      Ok(())
   }
   fn unregister_menu_contributors(&mut self) -> Result<(), HostError> {
      self.menus.clear();
      Ok(())
   }
   fn publish_panel_snapshot(
      &mut self,
      panel_id: &str,
      snapshot_json: &str,
   ) -> Result<(), HostError> {
      self
         .panels
         .push((panel_id.to_owned(), snapshot_json.to_owned()));
      Ok(())
   }
   fn clear_panel_snapshot(&mut self, panel_id: &str) -> Result<(), HostError> {
      self.cleared_panels.push(panel_id.to_owned());
      Ok(())
   }
   fn show_typed_toast(&mut self, body: &str, kind: ToastKind) -> Result<(), HostError> {
      self.toasts.push((body.to_owned(), kind));
      Ok(())
   }
   fn store_read(&mut self, queries: &[StoreQuery]) -> Result<u64, HostError> {
      self.next_req_id += 1;
      self.store_reads.push((self.next_req_id, queries.to_vec()));
      Ok(self.next_req_id)
   }
   fn cancel_request(&mut self, req_id: u64) -> Result<(), HostError> {
      self.cancelled.push(req_id);
      Ok(())
   }
}

fn gw_ev(name: &str, payload: serde_json::Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   }
}

#[test]
fn manifest_and_extract_server_info_match_native() {
   let m = ServerInfo::manifest_v2();
   assert_eq!(m.base.id, "serverInfo");
   assert_eq!(m.base.abi_version, 2);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::DynamicTheme,
      Grant::Notifications
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ContextMenus,
      GrantV2::DiscordStoreRead,
      GrantV2::SettingsPanelSnapshot
   ]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));

   let info = extract_server_info(&json!({
       "id": "80351110224678912",
       "name": "Phencord Lab",
       "owner_id": "123456789012345678",
       "verification_level": 3,
       "premium_tier": 2,
       "premium_subscription_count": 7,
       "member_count": 420,
       "icon": "a_1234abcd",
       "features": ["COMMUNITY"]
   }))
   .unwrap();
   assert_eq!(info.verification_level, "High");
   assert!(info.created_at_ms.is_some());
   assert_eq!(
      info.icon_url.as_deref(),
      Some("https://cdn.discordapp.com/icons/80351110224678912/a_1234abcd.gif?size=1024")
   );
}

#[test]
fn reads_live_store_preserves_owner_name_and_context_menu_selects_guild() {
   let mut host = MockServerHost::default();
   let mut p = ServerInfo::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert_eq!(host.menus, vec![MenuKind::Guild]);

   let (list_req, list_q) = host.store_reads.pop().unwrap();
   assert_eq!(list_q, vec![StoreQuery::GuildList]);
   p.on_store_response(
      &mut CxV2::new(&mut host),
      list_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(json!([GID_ALPHA, GID_PHOENIX, "short"]).to_string()),
      }]),
   );
   let (batch_req, batch_q) = host.store_reads.pop().unwrap();
   assert_eq!(batch_q.len(), 4);
   p.on_store_response(
      &mut CxV2::new(&mut host),
      batch_req,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(
               json!({ "id": GID_ALPHA, "name": "Alpha Server", "member_count": 10 }).to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some("[]".to_owned()),
         },
         StoreSnapshotEntry {
            query_index:   2,
            found:         true,
            snapshot_json: Some(
               json!({
                   "id": GID_PHOENIX,
                   "name": "Phoenix HQ",
                   "owner_id": UID_OWNER,
                   "icon": "abcdef1234",
                   "member_count": 320,
                   "premium_tier": 3,
                   "channel_ids": [1, 2, 3, 4]
               })
               .to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   3,
            found:         true,
            snapshot_json: Some(json!([{"id": "1"}]).to_string()),
         },
      ]),
   );

   let (guilds, selected, _) = p.picker_snapshot();
   assert_eq!(guilds.len(), 2);
   assert_eq!(guilds[0].id, GID_ALPHA);
   assert_eq!(selected.as_deref(), Some(GID_ALPHA));
   assert!(!host.panels.is_empty());

   let target = MenuTarget {
      kind:       MenuKind::Guild,
      guild_id:   Some(GID_PHOENIX.to_owned()),
      channel_id: None,
      message_id: None,
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   assert_eq!(
      p.build_menu_items(&mut CxV2::new(&mut host), &target).len(),
      1
   );
   let bad_target = MenuTarget {
      guild_id: Some("5050".to_owned()),
      ..target.clone()
   };
   assert!(
      p.build_menu_items(&mut CxV2::new(&mut host), &bad_target)
         .is_empty()
   );

   p.on_menu_click(&mut CxV2::new(&mut host), "phencord-server-info", &target);
   let (click_req, _) = host.store_reads.pop().unwrap();
   p.on_store_response(
      &mut CxV2::new(&mut host),
      click_req,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(
               json!({
                   "id": GID_PHOENIX,
                   "name": "Phoenix HQ",
                   "owner_id": UID_OWNER,
                   "member_count": 320,
                   "premium_tier": 3,
                   "channel_ids": [1, 2, 3, 4]
               })
               .to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some(json!([{"id": "1"}]).to_string()),
         },
      ]),
   );
   let (owner_req, owner_q) = host.store_reads.pop().unwrap();
   assert_eq!(owner_q, vec![StoreQuery::User(UID_OWNER.to_owned())]);
   p.on_store_response(
      &mut CxV2::new(&mut host),
      owner_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(
            json!({ "username": "dave", "global_name": "Dave Owner" }).to_string(),
         ),
      }]),
   );

   assert!(host.toasts.iter().any(|(msg, _)| {
      msg.contains("Phoenix HQ") && msg.contains("320 members") && msg.contains("Boost Tier 3")
   }));
   // Subsequent store refresh without owner_name must preserve previously
   // fetched owner_name.
   p.on_menu_click(&mut CxV2::new(&mut host), "phencord-server-info", &target);
   let (click_req2, _) = host.store_reads.pop().unwrap();
   p.on_store_response(
      &mut CxV2::new(&mut host),
      click_req2,
      Ok(&[
         StoreSnapshotEntry {
            query_index:   0,
            found:         true,
            snapshot_json: Some(
               json!({
                   "id": GID_PHOENIX,
                   "name": "Phoenix HQ",
                   "owner_id": UID_OWNER,
                   "member_count": 321,
                   "premium_tier": 3,
                   "channel_ids": [1, 2, 3, 4]
               })
               .to_string(),
            ),
         },
         StoreSnapshotEntry {
            query_index:   1,
            found:         true,
            snapshot_json: Some(json!([{"id": "1"}]).to_string()),
         },
      ]),
   );
   let (_, selected_after, extras) = p.picker_snapshot();
   assert_eq!(selected_after.as_deref(), Some(GID_PHOENIX));
   assert_eq!(
      extras
         .get(GID_PHOENIX)
         .and_then(|e| e.owner_name.as_deref()),
      Some("Dave Owner")
   );

   p.apply_disable(&mut CxV2::new(&mut host));
   assert!(p.picker_snapshot().0.is_empty());
   assert!(host.menus.is_empty());
   assert_eq!(host.cleared_panels, vec!["server-info"]);
}

#[test]
fn gateway_zero_dom_coalesces_storm_ignores_unavailable_delete_and_cancels_evicted() {
   let mut host = MockServerHost::default();
   let mut p = ServerInfo::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   // Initial GuildList is still in flight -> GUILD_CREATE storm must coalesce.
   for i in 0..12u64 {
      let gid = format!("{}", 110_000_000_000_000_000u64 + i);
      p.handle_gateway_event(
         &mut CxV2::new(&mut host),
         &gw_ev(
            "GUILD_CREATE",
            json!({
                "properties": {
                    "id": gid,
                    "name": format!("Guild {i}"),
                    "verification_level": 2,
                    "features": ["COMMUNITY", "DISCOVERABLE"]
                },
                "member_count": 50 + i,
                "channels": [{}, {}, {}],
                "roles": [{}, {}],
                "emojis": [{}]
            }),
         ),
      );
   }
   assert_eq!(host.panels.len(), 0);
   let (guilds, ..) = p.picker_snapshot();
   assert_eq!(guilds.len(), 12);
   assert_eq!(guilds[0].channel_count, 3);
   assert_eq!(guilds[0].role_count, 2);
   assert_eq!(guilds[0].emoji_count, 1);

   // Unavailable GUILD_DELETE keeps cached guild; permanent deletes it.
   let g0 = "110000000000000000";
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &gw_ev("GUILD_DELETE", json!({ "id": g0, "unavailable": true })),
   );
   assert!(p.picker_snapshot().0.iter().any(|g| g.id == g0));
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &gw_ev("GUILD_DELETE", json!({ "id": g0 })),
   );
   assert!(!p.picker_snapshot().0.iter().any(|g| g.id == g0));

   // Menu click floods cancel evicted entries and never deadlock
   // batch_in_flight.
   let target = MenuTarget {
      kind:       MenuKind::Guild,
      guild_id:   Some(GID_PHOENIX.to_owned()),
      channel_id: None,
      message_id: None,
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   for _ in 0..10 {
      p.on_menu_click(&mut CxV2::new(&mut host), "phencord-server-info", &target);
   }
   assert!(!host.cancelled.is_empty());
   assert!(p.batch_in_flight);
}

#[test]
fn compact_panel_fallback_preserves_selected_guild_and_extra() {
   let mut guilds = BTreeMap::new();
   let mut extras = BTreeMap::new();
   let big_features: Vec<String> = (0..64)
      .map(|i| format!("FEATURE_{i:02}_{}", "X".repeat(48)))
      .collect();
   let selected_id = "110000000000000099";
   for i in 0..20u64 {
      let id = if i == 19 {
         selected_id.to_owned()
      } else {
         format!("{}", 110_000_000_000_000_000u64 + i)
      };
      let name = if i == 19 {
         "Zzz Selected".to_owned()
      } else {
         format!("Aaa Guild {i:02}")
      };
      guilds.insert(id.clone(), ServerInfoSummary {
         id,
         name,
         owner_id: Some(UID_OWNER.to_owned()),
         created_at_ms: Some(1),
         verification_level: "High",
         boost_tier: 3,
         boost_count: 14,
         member_count: 999,
         channel_count: 10,
         role_count: 5,
         emoji_count: 20,
         icon_url: None,
         banner_url: None,
         features: big_features.clone(),
      });
   }
   extras.insert(selected_id.to_owned(), ServerInfoExtra {
      owner_name:       Some("Selected Owner".to_owned()),
      joined_at_ms:     Some(12345),
      preferred_locale: Some("en-US".to_owned()),
   });
   let compact = build_panel_snapshot_json(&guilds, Some(selected_id), &extras).unwrap();
   assert!(compact.len() <= 32 * 1024);
   assert!(compact.contains(selected_id));
   assert!(compact.contains("Selected Owner"));
}
