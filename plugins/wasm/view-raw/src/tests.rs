//! Unit tests ported from native `ViewRaw` tests.

#[path = "tests_extra.rs"] mod tests_extra;

use std::collections::BTreeMap;

use phencord_sdk::{
   Cx,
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
   Plugin,
   PluginV2,
   SettingReader,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   ThemeToken,
   ToastKind,
   UiActionEvent,
   UiAncestorInfo,
   UiBadge,
   UiElement,
   UiInsert,
   UiLeafElement,
   UiMenuItem,
   UiNodeSnapshot,
   UiOp,
   UiPanelItem,
   UiTarget,
   Verdict,
};
use serde_json::json;

use crate::{
   MAX_RAW_MESSAGE_CACHE_TOTAL_BYTES,
   RawInspectKind,
   ViewRaw,
   ViewRawSettings,
   build_css,
   inspect_raw_object,
};

#[derive(Default)]
struct MockRawHost {
   settings:    BTreeMap<String, SettingValue>,
   ui_targets:  Vec<UiTarget>,
   menus:       Vec<MenuKind>,
   clipboard:   Vec<String>,
   copy_ok:     Option<Result<bool, HostError>>,
   toasts:      Vec<(String, ToastKind)>,
   store_reads: Vec<(u64, Vec<StoreQuery>)>,
   cancelled:   Vec<u64>,
   css:         Option<String>,
   next_req_id: u64,
}

impl SettingReader for MockRawHost {
   fn get_bool(&self, key: &str) -> Option<bool> {
      match self.settings.get(key) {
         Some(SettingValue::Bool(v)) => Some(*v),
         _ => None,
      }
   }
   fn get_string(&self, key: &str) -> Option<String> {
      match self.settings.get(key) {
         Some(SettingValue::String(v)) => Some(v.clone()),
         _ => None,
      }
   }
   fn get_number(&self, key: &str) -> Option<f64> {
      match self.settings.get(key) {
         Some(SettingValue::Number(v)) => Some(*v),
         _ => None,
      }
   }
}

impl HostApi for MockRawHost {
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

impl HostApiV2 for MockRawHost {
   fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.ui_targets = targets.to_vec();
      Ok(())
   }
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

fn default_settings() -> ViewRawSettings {
   ViewRawSettings {
      click_method:         "Left".to_owned(),
      message_context_menu: false,
      sort_keys:            true,
      strip_sensitive_data: true,
      show_raw_message:     true,
      show_raw_guild:       true,
      show_raw_user:        true,
   }
}

#[test]
fn sorts_keys_strips_sensitive_data_and_honors_target_toggles() {
   let m = ViewRaw::manifest_v2();
   assert_eq!(m.base.id, "viewRaw");
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.needs, vec![
      Grant::IncomingMessage,
      Grant::DynamicTheme,
      Grant::Notifications,
      Grant::UiSurface
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::ContextMenus,
      GrantV2::ClipboardWrite,
      GrantV2::DiscordStoreRead
   ]);
   assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
   assert!(!m.hooks.contains(ImplementedHooks::UI_MOUSE));
   assert!(m.hooks.contains(ImplementedHooks::INCOMING_MESSAGE));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));

   let settings = ViewRawSettings {
      click_method: "Right".to_owned(),
      show_raw_guild: false,
      ..default_settings()
   };
   let user_obj = json!({
       "z_field": 1,
       "email": "secret@example.com",
       "phone": "+15550001234",
       "a_field": "hello",
       "id": "123456789012345678"
   });
   let formatted = inspect_raw_object(RawInspectKind::User, &user_obj, &settings).unwrap();
   assert!(!formatted.contains("secret@example.com"));
   assert!(!formatted.contains("+15550001234"));
   let pos_a = formatted.find("\"a_field\"").unwrap();
   let pos_id = formatted.find("\"id\"").unwrap();
   let pos_z = formatted.find("\"z_field\"").unwrap();
   assert!(pos_a < pos_id && pos_id < pos_z);
   assert!(inspect_raw_object(RawInspectKind::Guild, &json!({"id": "1"}), &settings).is_none());
   assert!(build_css(&settings).contains("--phencord-viewraw-click: \"right\""));

   let sensitive = json!({
       "id": "msg_sens_1",
       "access_token": "tok1",
       "refresh_token": "tok2",
       "webhook_token": "tok3",
       "authorization": "Bearer xyz",
       "cookie": "sid=1",
       "session_id": "sess",
       "backup_codes": ["111"],
       "totp": "123456",
       "billing": { "card": "4242" },
       "payment": { "iban": "DE00" },
       "content": "public"
   });
   let rendered =
      inspect_raw_object(RawInspectKind::Message, &sensitive, &default_settings()).unwrap();
   for leak in [
      "tok1",
      "tok2",
      "tok3",
      "Bearer xyz",
      "sid=1",
      "sess",
      "111",
      "123456",
      "4242",
      "DE00",
   ] {
      assert!(!rendered.contains(leak), "leaked sensitive value {leak}");
   }
   assert!(rendered.contains("public"));
}

#[test]
fn shows_hover_button_only_for_cached_messages_and_uses_2_0_101686_anchor() {
   let mut host = MockRawHost::default();
   let mut p = ViewRaw::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let cached_id = 140_000_000_000_000_101u64;
   let uncached_id = 140_000_000_000_000_102u64;

   let hover_node = |ancestors: Vec<UiAncestorInfo>| {
      UiNodeSnapshot {
         node_handle: 0,
         matched_target_idx: 0,
         id_name: None,
         id_number: None,
         automation_id: None,
         label: None,
         child_count: 4,
         background_rgba: None,
         view_id: None,
         nearest_id: None,
         ancestors,
      }
   };

   assert!(
      p.on_ui(
         &mut CxV2::new(&mut host),
         &hover_node(vec![UiAncestorInfo {
            id_name:       None,
            id_number:     None,
            automation_id: Some(format!("message-row-{uncached_id}")),
            label:         None,
         }])
      )
      .is_empty()
   );

   let msg = json!({ "id": cached_id.to_string(), "content": "cached msg" }).to_string();
   assert_eq!(
      p.on_incoming_message(&mut Cx::new(&mut host), &msg),
      Verdict::Pass
   );
   assert!(p.has_cached_raw_message(cached_id));

   let ops = p.on_ui(
      &mut CxV2::new(&mut host),
      &hover_node(vec![UiAncestorInfo {
         id_name:       None,
         id_number:     None,
         automation_id: Some(format!("message-row-{cached_id}")),
         label:         None,
      }]),
   );
   assert!(matches!(ops.as_slice(), [UiOp::InsertElement(UiInsert {
      index:   3,
      element: UiElement::Leaf(UiLeafElement::IconButton(_)),
   })]));

   // Legacy `msg` named int still resolves cleanly.
   let legacy_ops = p.on_ui(
      &mut CxV2::new(&mut host),
      &hover_node(vec![UiAncestorInfo {
         id_name:       Some("msg".to_owned()),
         id_number:     Some(cached_id),
         automation_id: None,
         label:         None,
      }]),
   );
   assert_eq!(legacy_ops.len(), 1);
}

#[test]
fn click_uses_live_settings_and_uncached_toasts_error() {
   let mut host = MockRawHost::default();
   host
      .settings
      .insert("sortKeys".into(), SettingValue::Bool(false));
   host
      .settings
      .insert("stripSensitiveData".into(), SettingValue::Bool(false));
   let mut p = ViewRaw::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let msg_id = 140_000_000_000_000_242u64;
   let m1 = json!({
       "id": msg_id.to_string(),
       "content": "hello raw world",
       "author": { "id": "110000000000000002", "email": "leak@example.com" },
       "channel_id": "130000000000000002"
   })
   .to_string();
   let m2 = json!({
       "id": msg_id.to_string(),
       "content": "hello edited raw",
       "author": { "id": "110000000000000002", "token": "secret-token" },
       "channel_id": "130000000000000002"
   })
   .to_string();
   let _ = p.on_incoming_message(&mut Cx::new(&mut host), &m1);
   let _ = p.on_incoming_message(&mut Cx::new(&mut host), &m2);

   host
      .settings
      .insert("sortKeys".into(), SettingValue::Bool(true));
   host
      .settings
      .insert("stripSensitiveData".into(), SettingValue::Bool(true));
   p.copy_cached_message(&mut CxV2::new(&mut host), &msg_id.to_string());
   assert_eq!(host.clipboard.len(), 1);
   assert!(host.clipboard[0].contains("hello edited raw"));
   assert!(!host.clipboard[0].contains("secret-token"));
   assert!(!host.clipboard[0].contains("leak@example.com"));
   assert_eq!(host.toasts, vec![(
      "Copied to clipboard!".to_owned(),
      ToastKind::Success
   )]);

   host.clipboard.clear();
   host.toasts.clear();
   p.copy_cached_message(&mut CxV2::new(&mut host), "999000000000000991");
   assert!(host.clipboard.is_empty());
   assert!(matches!(host.toasts.as_slice(), [(_, ToastKind::Failure)]));

   host.toasts.clear();
   host
      .settings
      .insert("showRawMessage".into(), SettingValue::Bool(false));
   p.copy_cached_message(&mut CxV2::new(&mut host), &msg_id.to_string());
   assert!(host.clipboard.is_empty() && host.toasts.is_empty());
   let _ = UiActionEvent {
      action_id:    String::new(),
      target_id:    None,
      payload_json: None,
   };
}

#[test]
fn cache_enforces_256_entry_and_2mib_byte_caps_and_deduplicates_edits() {
   let mut host = MockRawHost::default();
   let mut p = ViewRaw::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let base = 140_000_000_000_001_000u64;
   for i in 0..256u64 {
      let msg = json!({ "id": (base + i).to_string(), "content": format!("m{i}") }).to_string();
      let _ = p.on_incoming_message(&mut Cx::new(&mut host), &msg);
   }
   assert!(p.has_cached_raw_message(base));
   assert!(p.has_cached_raw_message(base + 255));

   let dup = json!({ "id": (base + 10).to_string(), "content": "edited-10" }).to_string();
   let _ = p.on_incoming_message(&mut Cx::new(&mut host), &dup);
   assert!(p.has_cached_raw_message(base));
   assert!(
      p.cached_raw_message(&(base + 10).to_string(), &default_settings())
         .unwrap()
         .contains("edited-10")
   );

   let overflow = json!({ "id": (base + 256).to_string(), "content": "m256" }).to_string();
   let _ = p.on_incoming_message(&mut Cx::new(&mut host), &overflow);
   assert!(!p.has_cached_raw_message(base));
   assert!(p.has_cached_raw_message(base + 1));
   assert!(p.has_cached_raw_message(base + 256));

   // Total cache bytes stay strictly <= 2 MiB even under 15 KiB messages.
   let big_content = "x".repeat(15 * 1024);
   for i in 0..200u64 {
      let big = json!({ "id": (base + 1000 + i).to_string(), "content": big_content }).to_string();
      let _ = p.on_incoming_message(&mut Cx::new(&mut host), &big);
   }
   assert!(p.cache_bytes() <= MAX_RAW_MESSAGE_CACHE_TOTAL_BYTES);
   assert!(p.cache_len() < 200);
}

#[test]
fn upgrades_message_guild_channel_and_user_menus_honoring_settings() {
   let mut host = MockRawHost::default();
   host
      .settings
      .insert("messageContextMenu".into(), SettingValue::Bool(true));
   let mut p = ViewRaw::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert_eq!(host.menus.len(), 4);

   let msg =
      json!({ "id": "140000000000088001", "content": "hello raw", "token": "secret" }).to_string();
   let _ = p.on_incoming_message(&mut Cx::new(&mut host), &msg);

   let target = |kind: MenuKind,
                 mid: Option<&str>,
                 gid: Option<&str>,
                 cid: Option<&str>,
                 uid: Option<&str>| {
      MenuTarget {
         kind,
         guild_id: gid.map(str::to_owned),
         channel_id: cid.map(str::to_owned),
         message_id: mid.map(str::to_owned),
         user_id: uid.map(str::to_owned),
         role_id: None,
         query_text: None,
         url: None,
      }
   };

   let mt = target(
      MenuKind::Message,
      Some("140000000000088001"),
      None,
      None,
      None,
   );
   assert_eq!(
      p.build_menu_items(&mut CxV2::new(&mut host), &mt)[0].item_id,
      "phencord-view-raw-message"
   );
   p.on_menu_click(&mut CxV2::new(&mut host), "phencord-view-raw-message", &mt);
   assert!(host.clipboard[0].contains("hello raw") && !host.clipboard[0].contains("secret"));

   let gt = target(
      MenuKind::Guild,
      None,
      Some("110000000000001001"),
      None,
      None,
   );
   p.on_menu_click(&mut CxV2::new(&mut host), "phencord-view-raw-guild", &gt);
   let (greq, _) = host.store_reads.pop().unwrap();
   p.on_store_response(
      &mut CxV2::new(&mut host),
      greq,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(
            json!({ "id": "110000000000001001", "name": "Dev Server" }).to_string(),
         ),
      }]),
   );
   assert!(host.clipboard.last().unwrap().contains("Dev Server"));

   let ct = target(
      MenuKind::Channel,
      None,
      None,
      Some("130000000000002002"),
      None,
   );
   p.on_menu_click(&mut CxV2::new(&mut host), "phencord-view-raw-channel", &ct);
   let (creq, _) = host.store_reads.pop().unwrap();
   p.on_store_response(
      &mut CxV2::new(&mut host),
      creq,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(json!({ "id": "130000000000002002", "name": "dev-chat" }).to_string()),
      }]),
   );
   assert!(host.clipboard.last().unwrap().contains("dev-chat"));

   let ut = target(MenuKind::User, None, None, None, Some("100000000000003003"));
   p.on_menu_click(&mut CxV2::new(&mut host), "phencord-view-raw-user", &ut);
   let (ureq, _) = host.store_reads.pop().unwrap();
   p.on_store_response(
      &mut CxV2::new(&mut host),
      ureq,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(
            json!({ "id": "100000000000003003", "username": "alice" }).to_string(),
         ),
      }]),
   );
   assert!(host.clipboard.last().unwrap().contains("alice"));

   host
      .settings
      .insert("messageContextMenu".into(), SettingValue::Bool(false));
   p.apply_setting_change(&mut CxV2::new(&mut host));
   assert!(
      p.build_menu_items(&mut CxV2::new(&mut host), &mt)
         .is_empty()
   );
   assert_eq!(p.build_menu_items(&mut CxV2::new(&mut host), &gt).len(), 1);
   assert!(!host.menus.contains(&MenuKind::Message));

   p.apply_disable(&mut CxV2::new(&mut host));
   assert!(host.menus.is_empty());
   assert_eq!(p.cache_len(), 0);
}
