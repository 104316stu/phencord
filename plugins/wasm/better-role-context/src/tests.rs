//! Unit tests ported from native `BetterRoleContext` tests.

use phencord_sdk::{
   CxV2,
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
   BetterRoleContext,
   PermissionFlag,
   build_role_context_actions,
   format_role_permissions_summary,
};

#[derive(Default)]
struct MockMenuHost {
   menus:       Vec<MenuKind>,
   clipboard:   Vec<String>,
   copy_ok:     Option<Result<bool, HostError>>,
   toasts:      Vec<(String, ToastKind)>,
   store_reads: Vec<(u64, Vec<StoreQuery>)>,
   cancelled:   Vec<u64>,
   next_req_id: u64,
}

impl SettingReader for MockMenuHost {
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

impl HostApi for MockMenuHost {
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

impl HostApiV2 for MockMenuHost {
   fn register_menu_contributor(&mut self, kinds: &[MenuKind]) -> Result<(), HostError> {
      self.menus = kinds.to_vec();
      Ok(())
   }
   fn unregister_menu_contributors(&mut self) -> Result<(), HostError> {
      self.menus.clear();
      Ok(())
   }
   fn copy_text(&mut self, text: &str) -> Result<bool, HostError> {
      if let Some(res) = self.copy_ok {
         return res;
      }
      self.clipboard.push(text.to_owned());
      Ok(true)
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

#[test]
fn manifest_helpers_and_permission_mask_bounds_match_native() {
   let m = BetterRoleContext::manifest_v2();
   assert_eq!(m.base.id, "betterRoleContext");
   assert_eq!(m.base.abi_version, 2);
   assert!(m.base.settings.is_empty());
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![Grant::Notifications]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ContextMenus,
      GrantV2::ClipboardWrite,
      GrantV2::DiscordStoreRead
   ]);
   assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));

   let actions = build_role_context_actions(
      "123456789012345678",
      0xE74C3C,
      Some("abc_123"),
      true,
      "webp",
   );
   assert_eq!(actions.copy_role_color.as_deref(), Some("#e74c3c"));
   assert_eq!(
      actions.view_role_icon_url.as_deref(),
      Some("https://cdn.discordapp.com/role-icons/123456789012345678/abc_123.webp?size=4096")
   );
   assert!(actions.can_edit_role);

   let oob = PermissionFlag {
      bit:  64,
      key:  "OUT_OF_RANGE",
      name: "Out of Range",
   };
   assert_eq!(oob.mask(), 0);
}

#[test]
fn registers_role_menu_items_handles_store_reads_and_cleans_up() {
   let mut host = MockMenuHost::default();
   let mut p = BetterRoleContext::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert_eq!(host.menus, vec![MenuKind::Role]);

   let rid = "150000000000424242";
   let gid = "110000000000000900";
   let target = MenuTarget {
      kind:       MenuKind::Role,
      guild_id:   None,
      channel_id: None,
      message_id: None,
      user_id:    None,
      role_id:    Some(rid.to_owned()),
      query_text: None,
      url:        None,
   };
   let bad_target = MenuTarget {
      role_id: Some("424242".to_owned()),
      ..target.clone()
   };
   assert!(
      p.build_menu_items(&mut CxV2::new(&mut host), &bad_target)
         .is_empty()
   );

   let items = p.build_menu_items(&mut CxV2::new(&mut host), &target);
   let ids: Vec<&str> = items.iter().map(|i| i.item_id.as_str()).collect();
   assert_eq!(ids, vec![
      "phencord-brc-copy-id",
      "phencord-brc-copy-color",
      "phencord-brc-view-permissions",
   ]);

   // 1. Copy Role ID (and verify copy_text failure reports Failure toast).
   p.on_menu_click(&mut CxV2::new(&mut host), "phencord-brc-copy-id", &target);
   assert_eq!(host.clipboard, vec![rid]);
   assert!(
      host
         .toasts
         .iter()
         .any(|(msg, k)| msg.contains("Copied Role ID") && *k == ToastKind::Success)
   );
   host.toasts.clear();
   host.copy_ok = Some(Err(HostError::LimitExceeded));
   p.on_menu_click(&mut CxV2::new(&mut host), "phencord-brc-copy-id", &target);
   assert!(matches!(host.toasts.as_slice(), [(_, ToastKind::Failure)]));
   host.copy_ok = None;

   // 2. Copy Role Color (no guild_id -> GuildList -> Role)
   host.clipboard.clear();
   host.toasts.clear();
   p.on_menu_click(
      &mut CxV2::new(&mut host),
      "phencord-brc-copy-color",
      &target,
   );
   let (list_req, list_q) = host.store_reads.pop().unwrap();
   assert_eq!(list_q, vec![StoreQuery::GuildList]);
   p.on_store_response(
      &mut CxV2::new(&mut host),
      list_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(json!([gid, "short"]).to_string()),
      }]),
   );
   let (role_req, role_q) = host.store_reads.pop().unwrap();
   assert_eq!(role_q, vec![StoreQuery::Role(
      gid.to_owned(),
      rid.to_owned()
   )]);
   p.on_store_response(
      &mut CxV2::new(&mut host),
      role_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(
            json!({
                "id": rid,
                "name": "Moderator",
                "permissions": ((1u64 << 3) | (1u64 << 13)).to_string(),
                "color": 0x5865F2,
                "primary_color": 0x5865F2
            })
            .to_string(),
         ),
      }]),
   );
   assert_eq!(host.clipboard, vec!["#5865f2"]);
   assert!(host.toasts.iter().any(|(msg, _)| msg.contains("#5865f2")));

   // 3. Copy Role Permissions (with guild_id present -> direct Role lookup)
   host.clipboard.clear();
   host.toasts.clear();
   let guild_target = MenuTarget {
      guild_id: Some(gid.to_owned()),
      ..target.clone()
   };
   p.on_menu_click(
      &mut CxV2::new(&mut host),
      "phencord-brc-view-permissions",
      &guild_target,
   );
   let (perm_req, perm_q) = host.store_reads.pop().unwrap();
   assert_eq!(perm_q, vec![StoreQuery::Role(
      gid.to_owned(),
      rid.to_owned()
   )]);
   p.on_store_response(
      &mut CxV2::new(&mut host),
      perm_req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(
            json!({
                "id": rid,
                "name": "Moderator",
                "permissions": (1u64 << 3) | (1u64 << 13),
                "color": 0
            })
            .to_string(),
         ),
      }]),
   );
   assert!(
      host.clipboard[0].contains("Administrator") && host.clipboard[0].contains("Manage Messages")
   );
   assert!(
      host
         .toasts
         .iter()
         .any(|(msg, _)| msg == "Copied 2 permissions of Moderator")
   );

   // 4. Scans > 64 guilds and cancels evicted pending requests.
   let gids: Vec<String> = (0..80u64)
      .map(|i| format!("{}", 110_000_000_000_000_000u64 + i))
      .collect();
   let scanned = crate::parse_guild_id_list(&json!(gids).to_string());
   assert_eq!(scanned.len(), 80);
   for _ in 0..10 {
      p.on_menu_click(
         &mut CxV2::new(&mut host),
         "phencord-brc-copy-color",
         &guild_target,
      );
   }
   assert!(!host.cancelled.is_empty());

   p.apply_disable(&mut CxV2::new(&mut host));
   assert!(host.menus.is_empty());
}

#[test]
fn a_single_permission_is_not_called_permissions() {
   let (_, notice) = format_role_permissions_summary("1", "Moderator", 1 << 13);
   assert_eq!(notice, "Copied 1 permission of Moderator");
}
