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
   UiElement,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiMenuItem,
   UiNodeSnapshot,
   UiOp,
   UiPanelItem,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
};
use serde_json::json;

use crate::TypingTweaks;

#[derive(Default)]
struct MockTextHost {
   settings: BTreeMap<String, SettingValue>,
   scopes:   Vec<UiTarget>,
   targets:  Vec<UiTarget>,
   now_ms:   u64,
   refresh:  usize,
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
      Ok(self.now_ms)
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
      self.refresh += 1;
      Ok(())
   }
}

impl HostApiV2 for MockTextHost {
   fn set_ui_text_scopes(&mut self, scopes: &[UiTarget]) -> Result<(), HostError> {
      self.scopes = scopes.to_vec();
      Ok(())
   }
   fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.targets = targets.to_vec();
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

const LAB: u64 = 120_000_000_000_000_001;
const GENERAL: u64 = 130_000_000_000_000_002;

/// `chat-typing-channel:<id>` is what the host adds for the open channel.
fn open_line(channel: u64, guild: Option<u64>) -> Vec<String> {
   let mut path = vec![
      "chat-typing-channel".to_owned(),
      "chat-typing-guild".to_owned(),
      "typing-row".to_owned(),
      format!("chat-typing-channel:{channel}"),
   ];
   path.extend(guild.map(|g| format!("chat-typing-guild:{g}")));
   path
}

fn typing(user: u64, name: &str, avatar: Option<&str>) -> GatewayEvent {
   ev(
      "TYPING_START",
      json!({
         "guild_id": LAB.to_string(),
         "channel_id": GENERAL.to_string(),
         "user_id": user.to_string(),
         "member": {
            "user": { "id": user.to_string(), "username": name, "avatar": avatar },
            "roles": []
         }
      }),
   )
}

/// The line as Discord lays it out while no screen reader asks for more.
fn typing_line(line: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some("typing-row".to_owned()),
      id_number:          None,
      automation_id:      Some("typing-row".to_owned()),
      label:              Some(line.to_owned()),
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

/// The names of the pictures at the start of the line.
fn pictures(ops: &[UiOp]) -> Vec<String> {
   match ops {
      [] => Vec::new(),
      [
         UiOp::InsertElement(UiInsert {
            index: 0,
            element: UiElement::Row(row),
         }),
      ] => {
         row.children
            .iter()
            .map(|leaf| {
               match leaf {
                  UiLeafElement::Icon(icon) => icon.icon_name.clone(),
                  other => panic!("{other:?}"),
               }
            })
            .collect()
      },
      other => panic!("{other:?}"),
   }
}

#[test]
fn manifest_asks_for_what_the_line_needs() {
   let m = TypingTweaks::manifest_v2();
   assert_eq!(m.base.id, "typingTweaks");
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::Time,
      Grant::UiSurface
   ]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapText, GrantV2::UiTapLayout]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::UI_TEXT));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
}

#[test]
fn pictures_of_the_named_people_stand_at_the_start_of_the_line() {
   let mut host = MockTextHost::default();
   let mut p = TypingTweaks::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   // The box around the dots and the text is there for screen readers only.
   assert_eq!(host.targets, [UiTarget::Leaf(
      UiLeafTarget::IdOrAutomation("typing-row".to_owned())
   )]);
   let line = "Mia and Kai are typing...";

   // Nothing is known about the channel yet.
   assert!(
      p.on_ui(&mut CxV2::new(&mut host), &typing_line(line))
         .is_empty()
   );
   p.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap(&["Mia", " and ", "Kai"], open_line(GENERAL, Some(LAB))),
   );
   assert_eq!(host.refresh, 1);
   for event in [
      typing(5, "Kai", None),
      typing(2, "Mia", Some("a_0af9")),
      typing(3, "Leo", Some("77")),
   ] {
      p.on_gateway_event(&mut Cx::new(&mut host), &event);
   }
   assert_eq!(host.refresh, 4);
   let ops = p.on_ui(&mut CxV2::new(&mut host), &typing_line(line));
   assert_eq!(pictures(&ops), ["avatar:2/a_0af9", "avatar:5"]);

   // A blocked person is not in the line, nor somebody who has stopped.
   for event in [
      ev("RELATIONSHIP_ADD", json!({ "id": "5", "type": 2 })),
      ev(
         "MESSAGE_CREATE",
         json!({ "channel_id": GENERAL.to_string(), "author": { "id": "2" } }),
      ),
   ] {
      p.on_gateway_event(&mut Cx::new(&mut host), &event);
   }
   let all = typing_line("Mia, Kai and Leo are typing...");
   let ops = p.on_ui(&mut CxV2::new(&mut host), &all);
   assert_eq!(pictures(&ops), ["avatar:3/77"]);
   host.now_ms = 10_000;
   assert!(p.on_ui(&mut CxV2::new(&mut host), &all).is_empty());

   host.now_ms = 0;
   host
      .settings
      .insert("showAvatars".into(), SettingValue::Bool(false));
   assert!(p.on_ui(&mut CxV2::new(&mut host), &all).is_empty());
   p.apply_disable(&mut CxV2::new(&mut host));
   assert!(host.targets.is_empty());
}

#[test]
fn a_direct_message_has_a_picture_too() {
   let mut host = MockTextHost::default();
   let mut p = TypingTweaks::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   p.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap(&["Mia", " is typing..."], open_line(170, None)),
   );
   for event in [
      ev(
         "READY",
         json!({ "users": [{ "id": "2", "username": "mia.k", "global_name": "Mia", "avatar": "ab" }] }),
      ),
      ev(
         "TYPING_START",
         json!({ "channel_id": "170", "user_id": "2" }),
      ),
   ] {
      p.on_gateway_event(&mut Cx::new(&mut host), &event);
   }
   let line = typing_line("Mia is typing...");
   let ops = p.on_ui(&mut CxV2::new(&mut host), &line);
   assert_eq!(pictures(&ops), ["avatar:2/ab"]);
}

#[test]
fn several_people_get_their_names() {
   let mut host = MockTextHost::default();
   let mut p = TypingTweaks::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   p.on_gateway_event(
      &mut Cx::new(&mut host),
      &ev(
         "READY",
         json!({ "user": { "id": "1", "username": "robin" } }),
      ),
   );
   let several = make_snap(
      &["Several people are typing..."],
      open_line(GENERAL, Some(LAB)),
   );
   for (user, name) in [(1, "Robin"), (2, "Mia"), (3, "Leo"), (5, "Kai")] {
      p.on_gateway_event(&mut Cx::new(&mut host), &typing(user, name, None));
   }
   // Robin sits at this computer. Discord names three people itself.
   assert!(p.on_ui_text(&mut CxV2::new(&mut host), &several).is_empty());
   p.on_gateway_event(&mut Cx::new(&mut host), &typing(6, "Nora", None));
   assert_eq!(p.on_ui_text(&mut CxV2::new(&mut host), &several), [
      UiTextOp::SetText("Mia, Leo, and 2 others are typing...".to_owned())
   ]);
   let ops = p.on_ui(&mut CxV2::new(&mut host), &typing_line(&several.text));
   assert_eq!(pictures(&ops), ["avatar:2", "avatar:3", "avatar:5"]);

   host
      .settings
      .insert("alternativeFormatting".into(), SettingValue::Bool(false));
   assert!(p.on_ui_text(&mut CxV2::new(&mut host), &several).is_empty());
}

#[test]
fn short_names_inside_several_typing_line_keep_formatting_and_avatars() {
   let mut host = MockTextHost::default();
   let mut p = TypingTweaks::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   let several = make_snap(
      &["Several people are typing..."],
      open_line(GENERAL, Some(LAB)),
   );

   // Substring nicknames ("al" in "Several", "ping" in "typing") and a whole
   // word ("are") must not trick alternativeFormatting or avatar selection.
   for (user, name) in [(2, "al"), (3, "ping"), (4, "Mia"), (5, "Leo")] {
      p.on_gateway_event(&mut Cx::new(&mut host), &typing(user, name, None));
   }
   assert_eq!(p.on_ui_text(&mut CxV2::new(&mut host), &several), [
      UiTextOp::SetText("al, ping, and 2 others are typing...".to_owned())
   ]);
   let ops = p.on_ui(&mut CxV2::new(&mut host), &typing_line(&several.text));
   assert_eq!(pictures(&ops), ["avatar:2", "avatar:3", "avatar:4"]);

   // Same when one of the four typists is named "are" (whole word in the line).
   let mut host2 = MockTextHost::default();
   let mut p2 = TypingTweaks::default();
   p2.apply_enable(&mut CxV2::new(&mut host2)).unwrap();
   for (user, name) in [(10, "are"), (11, "Mia"), (12, "Leo"), (13, "Kai")] {
      p2.on_gateway_event(&mut Cx::new(&mut host2), &typing(user, name, None));
   }
   assert_eq!(p2.on_ui_text(&mut CxV2::new(&mut host2), &several), [
      UiTextOp::SetText("are, Mia, and 2 others are typing...".to_owned())
   ]);
   let ops = p2.on_ui(&mut CxV2::new(&mut host2), &typing_line(&several.text));
   assert_eq!(pictures(&ops), ["avatar:10", "avatar:11", "avatar:12"]);

   // Prefix nicknames ("al" vs "alex") keep the order Discord wrote them in.
   let mut host3 = MockTextHost::default();
   let mut p3 = TypingTweaks::default();
   p3.apply_enable(&mut CxV2::new(&mut host3)).unwrap();
   p3.on_ui_text(
      &mut CxV2::new(&mut host3),
      &make_snap(
         &["alex", " and ", "al", " are typing..."],
         open_line(GENERAL, Some(LAB)),
      ),
   );
   for (user, name) in [(20, "al"), (21, "alex")] {
      p3.on_gateway_event(&mut Cx::new(&mut host3), &typing(user, name, None));
   }
   let ops = p3.on_ui(
      &mut CxV2::new(&mut host3),
      &typing_line("alex and al are typing..."),
   );
   assert_eq!(pictures(&ops), ["avatar:21", "avatar:20"]);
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

#[test]
fn a_nickname_of_the_server_names_the_person_too() {
   let mut host = MockTextHost::default();
   let mut p = TypingTweaks::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   let line = "Captain is typing...";
   p.on_ui_text(
      &mut CxV2::new(&mut host),
      &make_snap(&["Captain", " is typing..."], open_line(GENERAL, Some(LAB))),
   );
   let start = json!({
      "guild_id": LAB.to_string(), "channel_id": GENERAL.to_string(), "user_id": "2",
      "member": { "nick": "Captain", "roles": [], "user": { "id": "2", "username": "mia", "global_name": "Mia" } },
   });
   p.on_gateway_event(&mut Cx::new(&mut host), &ev("TYPING_START", start));
   let ops = p.on_ui(&mut CxV2::new(&mut host), &typing_line(line));
   assert_eq!(pictures(&ops), ["avatar:2"]);
}
