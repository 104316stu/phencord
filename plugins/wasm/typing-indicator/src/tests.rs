//! Unit tests ported from native `TypingIndicator` tests.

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
   NarratorUtterance,
   PluginV2,
   SettingReader,
   SettingValue,
   TextContext,
   ThemeToken,
   UiAncestorInfo,
   UiBadge,
   UiElement,
   UiLeafElement,
   UiMenuItem,
   UiNodeSnapshot,
   UiOp,
   UiPanelItem,
   UiTarget,
   UiTextSnapshot,
};
use serde_json::json;

use crate::TypingIndicator;

#[derive(Default)]
struct MockUiHost {
   unix_ms:              u64,
   settings:             BTreeMap<String, SettingValue>,
   ui_targets:           Vec<UiTarget>,
   ui_text_scopes:       Vec<UiTarget>,
   notified_views:       Vec<u64>,
   refresh_requests:     usize,
   timers:               Vec<u64>,
   visible_channel_reqs: Vec<u64>,
}

impl SettingReader for MockUiHost {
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

impl HostApi for MockUiHost {
   fn log(&mut self, _: LogLevel, _: &str) {}
   fn now_ms(&mut self) -> Result<u64, HostError> {
      Ok(self.unix_ms)
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      Ok(self.unix_ms)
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
      self.refresh_requests += 1;
      Ok(())
   }
}

impl HostApiV2 for MockUiHost {
   fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.ui_targets = targets.to_vec();
      Ok(())
   }
   fn set_ui_text_scopes(&mut self, scopes: &[UiTarget]) -> Result<(), HostError> {
      self.ui_text_scopes = scopes.to_vec();
      Ok(())
   }
   fn set_timer(&mut self, interval_ms: u64, repeating: bool) -> Result<u64, HostError> {
      assert!(!repeating);
      self.timers.push(interval_ms);
      Ok(self.timers.len() as u64)
   }
   fn cancel_timer(&mut self, _: u64) -> Result<(), HostError> {
      self.timers.clear();
      Ok(())
   }
   fn notify_view(&mut self, view_id: u64) -> Result<(), HostError> {
      self.notified_views.push(view_id);
      Ok(())
   }
   fn request_visible_channel(&mut self) -> Result<u64, HostError> {
      let id = (self.visible_channel_reqs.len() + 1) as u64;
      self.visible_channel_reqs.push(id);
      Ok(id)
   }
}

fn ev(name: &str, payload: serde_json::Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: None,
   }
}

const LAB: u64 = 120_000_000_000_000_001;
const MIA: u64 = 110_000_000_000_000_002;
const LEO: u64 = 110_000_000_000_000_003;
const GENERAL: u64 = 130_000_000_000_000_002;
const RUST: u64 = 130_000_000_000_000_071;
const VOICE: u64 = 130_000_000_000_000_011;
const DM: u64 = 170_000_000_000_000_002;

fn typing(channel: u64, user: u64) -> GatewayEvent {
   let mut start = json!({
      "channel_id": channel.to_string(),
      "user_id": user.to_string(),
   });
   if channel != DM {
      start["guild_id"] = LAB.to_string().into();
      start["member"] = json!({ "user": { "id": user.to_string(), "avatar": "0af9" } });
   }
   ev("TYPING_START", start)
}

fn node(id_name: &str, number: u64, automation: Option<&str>) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some(id_name.to_owned()),
      id_number:          Some(number),
      automation_id:      automation.map(str::to_owned),
      label:              None,
      child_count:        5,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

/// The name in the row of a text channel, as Discord 2.0.102043 numbers it.
fn name_in_row(row: u64, end: &str) -> UiNodeSnapshot {
   let mut name = node(&format!("mh.kchannel-list.k74.0.{end}"), 0, None);
   name.id_number = None;
   name.ancestors = vec![UiAncestorInfo {
      id_name:       Some("el".to_owned()),
      id_number:     Some(row),
      automation_id: Some("sidebar-channel".to_owned()),
      label:         Some("rust (text channel)".to_owned()),
   }];
   name
}

fn row(number: u64) -> UiNodeSnapshot {
   node("el", number, Some("sidebar-channel"))
}

/// The pictures and texts of what is put into a row.
fn parts(ops: &[UiOp]) -> Vec<String> {
   let element = match ops {
      [] => return Vec::new(),
      [UiOp::PushElement(element)] => element,
      [UiOp::InsertElement(put)] => &put.element,
      other => panic!("{other:?}"),
   };
   let leaves = match element {
      UiElement::Leaf(leaf) => std::slice::from_ref(leaf),
      UiElement::Row(row) => &row.children,
      other => panic!("{other:?}"),
   };
   leaves
      .iter()
      .map(|leaf| {
         match leaf {
            UiLeafElement::Text(text) => text.text.clone(),
            UiLeafElement::Icon(icon) => icon.icon_name.clone(),
            other => panic!("{other:?}"),
         }
      })
      .collect()
}

struct Lab {
   host:   MockUiHost,
   plugin: TypingIndicator,
}

impl Lab {
   fn new() -> Self {
      let mut lab = Self {
         host:   MockUiHost {
            unix_ms: 50_000,
            ..Default::default()
         },
         plugin: TypingIndicator::default(),
      };
      lab.plugin
         .apply_enable(&mut CxV2::new(&mut lab.host))
         .unwrap();
      lab.send(ev(
         "READY",
         json!({
            "user": { "id": "1" },
            "users": [{ "id": LEO.to_string(), "avatar": "77" }],
            "guilds": [{ "id": LAB.to_string(), "channels": [
               { "id": GENERAL.to_string(), "name": "general" },
               { "id": RUST.to_string(), "name": "rust" }
            ] }]
         }),
      ));
      lab
   }

   fn send(&mut self, event: GatewayEvent) {
      self
         .plugin
         .handle_gateway_event(&mut CxV2::new(&mut self.host), &event);
   }

   fn lay_out(&mut self, node: &UiNodeSnapshot) -> Vec<UiOp> {
      self.plugin.on_ui(&mut CxV2::new(&mut self.host), node)
   }

   fn set(&mut self, key: &str, value: SettingValue) {
      self.host.settings.insert(key.to_owned(), value);
   }
}

#[test]
fn manifest_asks_for_what_the_dots_need() {
   let m = TypingIndicator::manifest_v2();
   assert_eq!(m.base.id, "typingIndicator");
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::Time,
      Grant::UiSurface
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::UiTapText,
      GrantV2::Navigation,
      GrantV2::Timers
   ]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::UI_TEXT));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
   assert!(m.hooks.contains(ImplementedHooks::TIMER_CALLBACK));
}

#[test]
fn the_row_of_a_text_channel_is_known_by_the_name_in_it() {
   let mut lab = Lab::new();
   lab.send(typing(RUST, MIA));
   lab.host.refresh_requests = 0;

   // The row comes before its name, so the first frame has no dots.
   assert!(lab.lay_out(&row(7)).is_empty());
   let name = name_in_row(7, "kch-130000000000000071.2");
   assert!(lab.lay_out(&name).is_empty());
   assert_eq!(lab.host.refresh_requests, 1);
   let ops = lab.lay_out(&row(7));
   assert!(matches!(ops[0], UiOp::PushElement(_)));
   assert_eq!(parts(&ops), ["avatar:110000000000000002/0af9", "•••"]);
   assert!(lab.lay_out(&name).is_empty());
   assert_eq!(lab.host.refresh_requests, 1);

   // Neither another row nor a category gets them.
   lab.lay_out(&name_in_row(8, "kch-130000000000000002.2"));
   lab.lay_out(&name_in_row(9, "kcat-130000000000000071.0"));
   for number in [8, 9] {
      assert!(lab.lay_out(&row(number)).is_empty());
   }
}

#[test]
fn voice_channels_servers_and_people_say_their_number() {
   let mut lab = Lab::new();
   for event in [typing(VOICE, MIA), typing(DM, LEO)] {
      lab.send(event);
   }
   let ops = lab.lay_out(&node("ch", VOICE, Some("sidebar-channel")));
   assert!(matches!(&ops[0], UiOp::InsertElement(put) if put.index == 3));
   assert_eq!(parts(&ops), ["avatar:110000000000000002/0af9", "•••"]);
   for place in [
      node("guild", LAB, Some("rail-guild")),
      node("udm", DM, Some("rail-dm")),
   ] {
      assert_eq!(parts(&lab.lay_out(&place)), ["⋮"], "{place:?}");
   }
   for place in [
      node("guild", LAB + 1, Some("rail-guild")),
      node("udm", DM + 1, Some("rail-dm")),
      node("ch", VOICE + 1, Some("sidebar-channel")),
   ] {
      assert!(lab.lay_out(&place).is_empty(), "{place:?}");
   }
}

#[test]
fn the_mode_chooses_between_pictures_and_dots() {
   let mut lab = Lab::new();
   for user in [LEO, 4, 5, 6] {
      let mut start = typing(VOICE, user);
      if user != LEO {
         start.payload_json = start.payload_json.replace("\"0af9\"", "null");
      }
      lab.send(start);
   }
   let place = node("ch", VOICE, Some("sidebar-channel"));
   for (mode, wanted) in [
      ("1", vec!["•••"]),
      ("2", vec![
         "avatar:110000000000000003/0af9",
         "avatar:4",
         "avatar:5",
      ]),
   ] {
      lab.set("indicatorMode", SettingValue::String(mode.to_owned()));
      assert_eq!(parts(&lab.lay_out(&place)), wanted);
   }
}

#[test]
fn dots_go_after_a_message_or_ten_seconds() {
   let mut lab = Lab::new();
   let place = node("ch", VOICE, Some("sidebar-channel"));
   lab.send(typing(VOICE, MIA));
   assert_eq!(lab.host.timers, [10_000]);
   lab.host.unix_ms += 4_000;
   lab.send(typing(VOICE, LEO));
   let refreshed = lab.host.refresh_requests;
   // Discord repeats the event, that is nothing new to draw.
   lab.send(typing(VOICE, LEO));
   // Nor is what the person at this computer does.
   lab.send(typing(VOICE, 1));
   assert_eq!(lab.host.refresh_requests, refreshed);
   assert_eq!(lab.host.timers.len(), 1);

   lab.host.unix_ms += 6_000;
   lab.plugin.on_timer(&mut CxV2::new(&mut lab.host), 1, 0);
   assert_eq!(lab.host.refresh_requests, refreshed + 1);
   assert_eq!(parts(&lab.lay_out(&place)), [
      "avatar:110000000000000003/0af9",
      "•••"
   ]);
   // Leo has four seconds left.
   assert_eq!(lab.host.timers, [10_000, 4_000]);

   let message = |user: u64| {
      ev(
         "MESSAGE_CREATE",
         json!({ "channel_id": VOICE.to_string(), "author": { "id": user.to_string() } }),
      )
   };
   lab.send(message(MIA));
   assert!(!lab.lay_out(&place).is_empty());
   lab.send(message(LEO));
   assert!(lab.lay_out(&place).is_empty());
   lab.plugin.on_timer(&mut CxV2::new(&mut lab.host), 2, 0);
   assert_eq!(lab.host.timers.len(), 2);
}

#[test]
fn hidden_people_and_channels_follow_the_settings() {
   let mut lab = Lab::new();
   lab.send(ev(
      "READY",
      json!({
         "guilds": [{ "id": LAB.to_string(), "channels": [{ "id": VOICE.to_string() }] }],
         "relationships": [
            { "id": MIA.to_string(), "type": 2 },
            { "user_id": LEO.to_string(), "type": 0, "user_ignored": true }
         ],
         "user_guild_settings": { "entries": [{
            "guild_id": LAB.to_string(),
            "channel_overrides": [{ "channel_id": RUST.to_string(), "muted": true }]
         }] }
      }),
   ));
   lab.lay_out(&name_in_row(7, "kch-130000000000000071.2"));
   let voice = node("ch", VOICE, Some("sidebar-channel"));
   for event in [typing(VOICE, MIA), typing(VOICE, LEO), typing(RUST, 9)] {
      lab.send(event);
   }
   assert!(lab.lay_out(&voice).is_empty());
   assert!(lab.lay_out(&row(7)).is_empty());
   let server = node("guild", LAB, Some("rail-guild"));
   assert!(lab.lay_out(&server).is_empty());

   lab.set("includeBlockedUsers", SettingValue::Bool(true));
   assert_eq!(parts(&lab.lay_out(&voice)).len(), 2);
   lab.set("includeIgnoredUsers", SettingValue::Bool(true));
   assert_eq!(parts(&lab.lay_out(&voice)).len(), 3);
   lab.set("includeMutedChannels", SettingValue::Bool(true));
   assert_eq!(parts(&lab.lay_out(&row(7))).len(), 2);

   // The host adds the open channel to the line about typing.
   let line = UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "Mia is typing...".to_owned(),
      context:           TextContext::TypingBar,
      has_plain_color:   false,
      id_path:           vec![
         "chat-typing-channel".to_owned(),
         format!("chat-typing-channel:{VOICE}"),
      ],
      ancestor_divs:     2,
      runs:              vec![],
   };
   lab.plugin.on_ui_text(&mut CxV2::new(&mut lab.host), &line);
   assert!(!lab.lay_out(&voice).is_empty());
   lab.set("includeCurrentChannel", SettingValue::Bool(false));
   assert!(lab.lay_out(&voice).is_empty());
   assert!(!lab.lay_out(&row(7)).is_empty());
}

#[test]
fn nothing_stays_after_the_plugin_is_turned_off() {
   let mut lab = Lab::new();
   lab.send(typing(VOICE, MIA));
   lab.plugin.apply_disable(&mut CxV2::new(&mut lab.host));
   assert!(lab.host.ui_targets.is_empty());
   assert!(lab.host.ui_text_scopes.is_empty());
   assert!(lab.host.timers.is_empty());
   assert!(
      lab.lay_out(&node("ch", VOICE, Some("sidebar-channel")))
         .is_empty()
   );
}

#[test]
fn a_row_that_shows_another_channel_follows_it() {
   let mut lab = Lab::new();
   lab.lay_out(&name_in_row(7, "kch-130000000000000071.2"));
   lab.lay_out(&name_in_row(7, "kch-130000000000000002.2"));
   let refreshed = lab.host.refresh_requests;
   lab.send(typing(GENERAL, MIA));
   // Nothing else would draw the dots.
   assert_eq!(lab.host.refresh_requests, refreshed + 1);
   assert!(!lab.lay_out(&row(7)).is_empty());
}

#[test]
fn switching_to_a_quiet_channel_updates_current_channel_and_refreshes() {
   let mut lab = Lab::new();
   lab.lay_out(&name_in_row(7, "kch-130000000000000002.2"));
   lab.lay_out(&name_in_row(8, "kch-130000000000000071.2"));

   // Turning off includeCurrentChannel asks the host for the open channel.
   lab.set("includeCurrentChannel", SettingValue::Bool(false));
   lab.plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut lab.host),
      "includeCurrentChannel",
      &SettingValue::Bool(false),
   );
   let req1 = *lab.host.visible_channel_reqs.last().expect("visible req");
   lab.plugin.on_visible_channel(
      &mut CxV2::new(&mut lab.host),
      req1,
      Some(&GENERAL.to_string()),
   );

   lab.send(typing(GENERAL, MIA));
   assert!(lab.lay_out(&row(7)).is_empty());

   // Switching to quiet channel RUST lays out channel-header and updates
   // current_channel so GENERAL shows its indicator again.
   lab.host.unix_ms += 500;
   let header = node("channel-header", 0, None);
   let refreshed = lab.host.refresh_requests;
   assert!(lab.lay_out(&header).is_empty());
   let req2 = *lab.host.visible_channel_reqs.last().expect("second req");
   assert_ne!(req2, req1);
   lab.plugin
      .on_visible_channel(&mut CxV2::new(&mut lab.host), req2, Some(&RUST.to_string()));
   assert_eq!(lab.host.refresh_requests, refreshed + 1);
   assert!(!lab.lay_out(&row(7)).is_empty());

   // Typing in RUST stays hidden while RUST is open, then shows if the user
   // leaves to Home (no visible chat pane).
   lab.host.unix_ms += 500;
   lab.send(typing(RUST, LEO));
   assert!(lab.lay_out(&row(8)).is_empty());
   let req3 = *lab.host.visible_channel_reqs.last().expect("third req");
   assert_ne!(req3, req2);
   let refreshed = lab.host.refresh_requests;
   lab.plugin
      .on_visible_channel(&mut CxV2::new(&mut lab.host), req3, None);
   assert_eq!(lab.host.refresh_requests, refreshed + 1);
   assert!(!lab.lay_out(&row(8)).is_empty());

   // Learning current_channel from typing-row also refreshes the sidebar row.
   let refreshed = lab.host.refresh_requests;
   let line = UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "Leo is typing...".to_owned(),
      context:           TextContext::TypingBar,
      has_plain_color:   false,
      id_path:           vec![format!("chat-typing-channel:{RUST}")],
      ancestor_divs:     2,
      runs:              vec![],
   };
   lab.plugin.on_ui_text(&mut CxV2::new(&mut lab.host), &line);
   assert_eq!(lab.host.refresh_requests, refreshed + 1);
   assert!(lab.lay_out(&row(8)).is_empty());
}

#[test]
fn reused_row_leaving_an_active_channel_for_a_quiet_one_requests_refresh() {
   let mut lab = Lab::new();
   lab.lay_out(&name_in_row(7, "kch-130000000000000071.2"));
   lab.send(typing(RUST, MIA));
   assert!(!lab.lay_out(&row(7)).is_empty());

   // The virtualized row now shows quiet GENERAL: its parent row drew stale
   // RUST dots first, so learning the new channel must request a refresh.
   let refreshed = lab.host.refresh_requests;
   assert!(
      lab.lay_out(&name_in_row(7, "kch-130000000000000002.2"))
         .is_empty()
   );
   assert_eq!(lab.host.refresh_requests, refreshed + 1);
   assert!(lab.lay_out(&row(7)).is_empty());
}

#[test]
fn channel_actions_shows_dots_immediately_and_avoids_mh_duplicate() {
   let mut lab = Lab::new();
   lab.send(typing(RUST, MIA));

   let mut actions = node("el", 42, Some(&format!("channel-actions-{RUST}")));
   actions.view_id = Some(99);
   let ops = lab.lay_out(&actions);
   assert!(matches!(&ops[0], UiOp::InsertElement(put) if put.index == 0));
   assert_eq!(parts(&ops), ["avatar:110000000000000002/0af9", "•••"]);

   // Invalid or zero channel-actions suffixes are ignored.
   for bad in [
      "channel-actions-0",
      "channel-actions-abc",
      "channel-actions-",
   ] {
      assert!(lab.lay_out(&node("el", 1, Some(bad))).is_empty(), "{bad}");
   }

   // Once channel-actions-* has been observed, legacy mh.kchannel-list. nodes
   // must not learn rows or draw a duplicate indicator on the parent row.
   let refreshed = lab.host.refresh_requests;
   assert!(
      lab.lay_out(&name_in_row(7, "kch-130000000000000071.2"))
         .is_empty()
   );
   assert_eq!(lab.host.refresh_requests, refreshed);
   assert!(lab.lay_out(&row(7)).is_empty());
}

#[test]
fn guild_rail_notify_does_not_suppress_channel_list_refresh() {
   let mut lab = Lab::new();
   let other_guild = LAB + 1;
   let other_ch: u64 = 130000000000000099;
   lab.send(ev(
      "GUILD_CREATE",
      json!({ "id": other_guild.to_string(), "channels": [{ "id": other_ch.to_string() }] }),
   ));

   // Server rail views are observed before any channel row has been seen.
   let mut rail_lab = node("guild", LAB, Some("rail-guild"));
   rail_lab.view_id = Some(41);
   assert!(lab.lay_out(&rail_lab).is_empty());
   let mut rail_other = node("guild", other_guild, Some("rail-guild"));
   rail_other.view_id = Some(42);
   assert!(lab.lay_out(&rail_other).is_empty());

   // Typing in RUST has no tracked channel view yet: notifying the guild rail
   // must still trigger a refresh so the channel list paints.
   lab.host.notified_views.clear();
   let refreshed = lab.host.refresh_requests;
   lab.send(typing(RUST, MIA));
   assert_eq!(lab.host.notified_views, vec![41]);
   assert_eq!(lab.host.refresh_requests, refreshed + 1);

   // Once RUST's channel-actions view is recorded, the channel list is notified
   // directly and no full-window refresh is needed.
   let mut actions = node("el", 42, Some(&format!("channel-actions-{RUST}")));
   actions.view_id = Some(99);
   assert!(!lab.lay_out(&actions).is_empty());
   lab.host.notified_views.clear();
   let refreshed = lab.host.refresh_requests;
   lab.send(typing(RUST, LEO));
   assert_eq!(lab.host.notified_views, vec![99, 41]);
   assert_eq!(lab.host.refresh_requests, refreshed);

   // Typing in another (non-visible) guild notifies its rail view without a
   // full-window refresh.
   lab.host.notified_views.clear();
   let refreshed = lab.host.refresh_requests;
   lab.send(ev(
      "TYPING_START",
      json!({
         "channel_id": other_ch.to_string(),
         "guild_id": other_guild.to_string(),
         "user_id": MIA.to_string(),
      }),
   ));
   assert_eq!(lab.host.notified_views, vec![42]);
   assert_eq!(lab.host.refresh_requests, refreshed);
}
