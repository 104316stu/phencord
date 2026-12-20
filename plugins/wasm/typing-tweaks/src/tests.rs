//! Unit tests ported from native `TypingTweaks` tests.

use std::collections::BTreeMap;

use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   NarratorUtterance,
   Plugin,
   PluginV2,
   SettingReader,
   SettingValue,
   TextContext,
   TextRunColor,
   TextRunSpan,
   ThemeToken,
   UiBadge,
   UiColor,
   UiLeafTarget,
   UiMenuItem,
   UiPanelItem,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
};
use serde_json::json;

use crate::{
   TypingTweaks,
   TypingTweaksSettings,
   TypingUserInfo,
   format_typing_user_style,
   format_typing_users,
};

#[derive(Default)]
struct MockTextHost {
   settings: BTreeMap<String, SettingValue>,
   scopes:   Vec<UiTarget>,
   css:      Option<String>,
}

impl SettingReader for MockTextHost {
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

impl HostApi for MockTextHost {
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

impl HostApiV2 for MockTextHost {
   fn set_ui_text_scopes(&mut self, scopes: &[UiTarget]) -> Result<(), HostError> {
      self.scopes = scopes.to_vec();
      Ok(())
   }
}

fn ev(name: &str, payload: serde_json::Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   }
}

fn make_snap(parts: &[&str], path: Vec<String>) -> UiTextSnapshot {
   let mut text = String::new();
   let mut runs = Vec::new();
   for (idx, part) in parts.iter().enumerate() {
      let start = text.len() as u32;
      text.push_str(part);
      runs.push(TextRunSpan {
         run_index:  idx as u32,
         start_byte: start,
         end_byte:   text.len() as u32,
         color_rgba: None,
      });
   }
   UiTextSnapshot {
      matched_scope_idx: 0,
      text,
      context: TextContext::TypingBar,
      has_plain_color: false,
      id_path: path,
      ancestor_divs: 2,
      runs,
   }
}

#[test]
fn manifest_and_formatting_helpers_match_native() {
   let m = TypingTweaks::manifest_v2();
   assert_eq!(m.base.id, "typingTweaks");
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::DynamicTheme]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapText]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::UI_TEXT));

   let settings = TypingTweaksSettings {
      show_avatars:           true,
      show_role_colors:       true,
      alternative_formatting: true,
   };
   let mk = |id: &str, name: &str| {
      TypingUserInfo {
         user_id:      id.into(),
         display_name: name.into(),
         avatar_url:   Some("https://cdn.discordapp.com/a.png".into()),
         role_color:   Some("#5865f2".into()),
         is_blocked:   false,
         is_ignored:   false,
      }
   };
   let style = format_typing_user_style(&mk("1", "Alice"), settings);
   assert_eq!(style.role_color_hex.as_deref(), Some("#5865f2"));
   assert!(style.avatar_url.is_some());

   let four = vec![
      mk("1", "Alice"),
      mk("2", "Bob"),
      mk("3", "Charlie"),
      mk("4", "Dana"),
   ];
   assert_eq!(
      format_typing_users(&four, settings),
      "Alice, Bob, and 2 others are typing..."
   );
   let alt_off = TypingTweaksSettings {
      alternative_formatting: false,
      ..settings
   };
   assert_eq!(
      format_typing_users(&four, alt_off),
      "Several people are typing..."
   );
}

#[test]
fn colors_only_name_runs_with_highest_role_color_and_respects_setting() {
   let mut host = MockTextHost::default();
   let mut p = TypingTweaks::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert_eq!(host.scopes, vec![UiTarget::Leaf(
      UiLeafTarget::IdOrAutomation("typing-row".to_owned())
   )]);

   let guild_id = 110_000_000_000_000_001u64;
   let channel_id = 120_000_000_000_000_001u64;
   let alice_id = 100_000_000_000_000_002u64;
   let bob_id = 100_000_000_000_000_003u64;

   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev(
         "READY",
         json!({
             "users": [
                 { "id": alice_id.to_string(), "username": "alice.login", "global_name": "Alice" },
                 { "id": bob_id.to_string(), "username": "bob_login", "global_name": "Bob" }
             ],
             "guilds": [{
                 "id": guild_id.to_string(),
                 "roles": [
                     { "id": "1", "name": "@everyone", "position": 0, "color": 0 },
                     { "id": "10", "name": "Member", "position": 1, "color": 0x3498db },
                     { "id": "20", "name": "Moderator", "position": 2, "color": 0x2ecc71 }
                 ]
             }]
         }),
      ),
   );
   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev(
         "TYPING_START",
         json!({
             "guild_id": guild_id.to_string(),
             "channel_id": channel_id.to_string(),
             "user_id": alice_id.to_string(),
             "member": { "nick": "Ally", "roles": ["10", "20"] }
         }),
      ),
   );
   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev(
         "TYPING_START",
         json!({
             "guild_id": guild_id.to_string(),
             "channel_id": channel_id.to_string(),
             "user_id": bob_id.to_string(),
             "member": { "nick": null, "roles": ["10"] }
         }),
      ),
   );

   let path = vec![
      format!("chat-typing-guild:{guild_id}"),
      format!("chat-typing-channel:{channel_id}"),
      "typing-row".to_owned(),
   ];
   let ops = p.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap(&["Ally", " and ", "Bob", " are typing..."], path.clone()),
   );
   assert_eq!(ops, vec![
      UiTextOp::SetRunColor(TextRunColor {
         run_index: 0,
         color:     UiColor::Rgba(0x2ECC_71FF),
      }),
      UiTextOp::SetRunColor(TextRunColor {
         run_index: 2,
         color:     UiColor::Rgba(0x3498_DBFF),
      }),
   ]);

   // Role colour update refreshes cached name colour immediately.
   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev(
         "GUILD_ROLE_UPDATE",
         json!({
             "guild_id": guild_id.to_string(),
             "role": { "id": "20", "position": 2, "color": 0xe74c3c }
         }),
      ),
   );
   let updated = p.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap(&["Ally", " is typing..."], path.clone()),
   );
   assert_eq!(updated, vec![UiTextOp::SetRunColor(TextRunColor {
      run_index: 0,
      color:     UiColor::Rgba(0xE74C_3CFF),
   })]);

   // Disabling showRoleColors leaves every run untouched.
   host
      .settings
      .insert("showRoleColors".into(), SettingValue::Bool(false));
   let untouched = p.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap(&["Ally", " is typing..."], path),
   );
   assert!(untouched.is_empty());

   p.apply_disable(&mut CxV2::new(&mut host));
   assert!(host.scopes.is_empty());
   assert!(host.css.is_none());
}

#[test]
fn updates_role_color_and_nickname_on_guild_member_update() {
   let mut host = MockTextHost::default();
   let mut p = TypingTweaks::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let guild_id = 110_000_000_000_000_001u64;
   let alice_id = 100_000_000_000_000_002u64;
   let path = vec![
      format!("chat-typing-guild:{guild_id}"),
      "typing-row".to_owned(),
   ];

   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev(
         "READY",
         json!({
             "guilds": [{
                 "id": guild_id.to_string(),
                 "roles": [
                     { "id": "10", "position": 1, "color": 0x3498db },
                     { "id": "20", "position": 2, "color": 0x2ecc71 }
                 ]
             }]
         }),
      ),
   );
   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev(
         "GUILD_MEMBER_UPDATE",
         json!({
             "guild_id": guild_id.to_string(),
             "user": { "id": alice_id.to_string(), "username": "alice", "global_name": "Alice" },
             "nick": "OldAlly",
             "roles": ["10"]
         }),
      ),
   );
   let ops1 = p.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap(&["OldAlly", " is typing..."], path.clone()),
   );
   assert_eq!(ops1, vec![UiTextOp::SetRunColor(TextRunColor {
      run_index: 0,
      color:     UiColor::Rgba(0x3498_DBFF),
   })]);

   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev(
         "GUILD_MEMBER_UPDATE",
         json!({
             "guild_id": guild_id.to_string(),
             "user": { "id": alice_id.to_string(), "username": "alice", "global_name": "Alice" },
             "nick": "NewAlly",
             "roles": ["10", "20"]
         }),
      ),
   );
   let ops2 = p.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap(&["NewAlly", " and ", "OldAlly"], path),
   );
   assert_eq!(ops2, vec![UiTextOp::SetRunColor(TextRunColor {
      run_index: 0,
      color:     UiColor::Rgba(0x2ECC_71FF),
   })]);
}

#[test]
fn caps_ui_text_ops_prunes_guild_delete_and_clears_all_on_disable() {
   let mut host = MockTextHost::default();
   let mut p = TypingTweaks::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let gid = 110_000_000_000_000_009u64;
   let uid = 100_000_000_000_000_009u64;
   let long_nick = format!("{}éé", "A".repeat(127));
   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev(
         "READY",
         json!({
             "guilds": [{
                 "id": gid.to_string(),
                 "roles": [{ "id": "10", "position": 1, "color": 0x112233 }],
                 "members": [{
                     "user": { "id": uid.to_string(), "username": "bob" },
                     "nick": long_nick,
                     "roles": ["10", 10, null, "bad"]
                 }]
             }]
         }),
      ),
   );
   let path = vec![format!("chat-typing-guild:{gid}"), "typing-row".to_owned()];
   let many = [
      "bob", " ", "bob", " ", "bob", " ", "bob", " ", "bob", " ", "bob",
   ];
   let ops = p.on_ui_text(&mut CxV2::new(&mut host), &make_snap(&many, path.clone()));
   assert_eq!(ops.len(), 4);

   // Unavailable GUILD_DELETE keeps guild; permanent delete prunes colors.
   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev(
         "GUILD_DELETE",
         json!({ "id": gid.to_string(), "unavailable": true }),
      ),
   );
   assert_eq!(
      p.on_ui_text(
         &mut CxV2::new(&mut host),
         &make_snap(&["bob"], path.clone())
      )
      .len(),
      1
   );
   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev("GUILD_DELETE", json!({ "id": gid.to_string() })),
   );
   assert!(
      p.on_ui_text(
         &mut CxV2::new(&mut host),
         &make_snap(&["bob"], path.clone())
      )
      .is_empty()
   );

   // Disable clears all cached maps including user_names/guild_roles.
   p.on_gateway_event(
        &mut Cx::new(&mut host),
        &ev("READY", json!({
            "guilds": [{
                "id": gid.to_string(),
                "roles": [{ "id": "10", "position": 1, "color": 0x445566 }],
                "members": [{ "user": { "id": uid.to_string(), "username": "bob" }, "roles": ["10"] }]
            }]
        })),
    );
   assert_eq!(
      p.on_ui_text(
         &mut CxV2::new(&mut host),
         &make_snap(&["bob"], path.clone())
      )
      .len(),
      1
   );
   p.apply_disable(&mut CxV2::new(&mut host));
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert!(
      p.on_ui_text(&mut CxV2::new(&mut host), &make_snap(&["bob"], path))
         .is_empty()
   );
}
