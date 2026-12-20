//! Unit tests ported from native `TypingIndicator` tests.

#[path = "tests_extra.rs"] mod tests_extra;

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
   UiColor,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiMenuItem,
   UiNodeSnapshot,
   UiOp,
   UiPanelItem,
   UiTarget,
   UiTextSnapshot,
   UiTextSpec,
};
use serde_json::json;

use crate::{
   TypingIndicator,
   TypingIndicatorMode,
   TypingIndicatorSettings,
   TypingUserInfo,
   filter_channel_typers,
   typing_indicator_element,
};

#[derive(Default)]
struct MockUiHost {
   unix_ms:          u64,
   settings:         BTreeMap<String, SettingValue>,
   ui_targets:       Vec<UiTarget>,
   ui_text_scopes:   Vec<UiTarget>,
   notified_views:   Vec<u64>,
   refresh_requests: usize,
   css:              Option<String>,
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
   fn notify_view(&mut self, view_id: u64) -> Result<(), HostError> {
      self.notified_views.push(view_id);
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

#[test]
fn manifest_and_filters_match_native_typing_indicator() {
   let m = TypingIndicator::manifest_v2();
   assert_eq!(m.base.id, "typingIndicator");
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::DynamicTheme,
      Grant::Time
   ]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout, GrantV2::UiTapText]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
   assert!(m.hooks.contains(ImplementedHooks::UI_TEXT));

   let settings = TypingIndicatorSettings {
      include_current_channel: false,
      include_muted_channels:  false,
      include_ignored_users:   false,
      include_blocked_users:   false,
      indicator_mode:          "2".to_owned(),
   };
   let typers = vec![
      TypingUserInfo {
         user_id:      "1".into(),
         display_name: "Alice".into(),
         avatar_url:   Some("https://cdn.discordapp.com/a.png".into()),
         role_color:   Some("#5865f2".into()),
         is_blocked:   false,
         is_ignored:   false,
      },
      TypingUserInfo {
         user_id:      "2".into(),
         display_name: "BlockedUser".into(),
         avatar_url:   None,
         role_color:   None,
         is_blocked:   true,
         is_ignored:   false,
      },
   ];
   assert!(filter_channel_typers("ch1", Some("ch1"), false, &typers, &settings).is_empty());
   let visible = filter_channel_typers("ch2", Some("ch1"), false, &typers, &settings);
   assert_eq!(visible.len(), 1);
   assert_eq!(visible[0].display_name, "Alice");
   assert_eq!(
      TypingIndicatorMode::from_setting(&settings.indicator_mode),
      TypingIndicatorMode::Avatars
   );
}

#[test]
fn clears_only_author_on_message_create_and_handles_unignore() {
   let mut host = MockUiHost {
      unix_ms: 10_000,
      ..Default::default()
   };
   let mut p = TypingIndicator::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert!(
      host
         .ui_targets
         .contains(&UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            "rail-guild".to_owned()
         )))
   );
   assert!(
      host
         .ui_targets
         .contains(&UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "rail-dm-".to_owned()
         )))
   );

   let ch = 120_000_000_000_000_021u64;
   let alice = 100_000_000_000_000_002u64;
   let bob = 100_000_000_000_000_003u64;
   let carol = 100_000_000_000_000_004u64;
   let row_view = (700u64 << 32) | 1u64;

   let _ = p.on_ui(&mut CxV2::new(&mut host), &UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 1,
      id_name:            Some("ch-wrap".to_owned()),
      id_number:          Some(ch),
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            Some(row_view),
      nearest_id:         None,
      ancestors:          vec![],
   });

   for uid in [alice, bob] {
      p.handle_gateway_event(
         &mut CxV2::new(&mut host),
         &ev(
            "TYPING_START",
            json!({ "channel_id": ch.to_string(), "user_id": uid.to_string() }),
         ),
      );
   }
   host.notified_views.clear();
   assert_eq!(p.active_typers_in_channel(&ch.to_string(), 10_000).len(), 2);

   // Non-typer sending a message must NOT clear active typers or notify view.
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "MESSAGE_CREATE",
         json!({ "channel_id": ch.to_string(), "author": { "id": carol.to_string() } }),
      ),
   );
   assert!(host.notified_views.is_empty());
   assert_eq!(p.active_typers_in_channel(&ch.to_string(), 10_000).len(), 2);

   // Alice sending clears only Alice and notifies row_view.
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "MESSAGE_CREATE",
         json!({ "channel_id": ch.to_string(), "author": { "id": alice.to_string() } }),
      ),
   );
   assert_eq!(host.notified_views, vec![row_view]);
   assert_eq!(p.active_typers_in_channel(&ch.to_string(), 10_000), vec![
      bob.to_string()
   ]);

   // Bob sending clears channel completely.
   host.notified_views.clear();
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "MESSAGE_CREATE",
         json!({ "channel_id": ch.to_string(), "author": { "id": bob.to_string() } }),
      ),
   );
   assert_eq!(host.notified_views, vec![row_view]);
   assert!(
      p.active_typers_in_channel(&ch.to_string(), 10_000)
         .is_empty()
   );

   // Ignore -> unignore -> ignore -> remove updates visibility.
   let def = TypingIndicatorSettings {
      include_current_channel: true,
      include_muted_channels:  false,
      include_ignored_users:   false,
      include_blocked_users:   false,
      indicator_mode:          "3".to_owned(),
   };
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "TYPING_START",
         json!({ "channel_id": ch.to_string(), "user_id": carol.to_string() }),
      ),
   );
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "RELATIONSHIP_ADD",
         json!({ "user_id": carol.to_string(), "type": 0, "user_ignored": true }),
      ),
   );
   assert!(p.visible_typers_for_channel(ch, 10_000, &def).is_empty());
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "RELATIONSHIP_UPDATE",
         json!({ "user_id": carol.to_string(), "type": 0, "user_ignored": false }),
      ),
   );
   assert_eq!(p.visible_typers_for_channel(ch, 10_000, &def).len(), 1);
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "RELATIONSHIP_ADD",
         json!({ "user_id": carol.to_string(), "type": 0, "user_ignored": true }),
      ),
   );
   assert!(p.visible_typers_for_channel(ch, 10_000, &def).is_empty());
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "RELATIONSHIP_REMOVE",
         json!({ "user_id": carol.to_string() }),
      ),
   );
   assert_eq!(p.visible_typers_for_channel(ch, 10_000, &def).len(), 1);

   p.apply_disable(&mut CxV2::new(&mut host));
   assert!(host.ui_targets.is_empty());
   assert!(host.css.is_none());
}

#[test]
fn tracks_view_id_maps_channel_rows_and_honors_filters() {
   let mut host = MockUiHost {
      unix_ms: 20_000,
      ..Default::default()
   };
   host
      .settings
      .insert("includeCurrentChannel".into(), SettingValue::Bool(false));
   host
      .settings
      .insert("includeMutedChannels".into(), SettingValue::Bool(false));
   host
      .settings
      .insert("includeBlockedUsers".into(), SettingValue::Bool(false));

   let mut p = TypingIndicator::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let guild_id = 110_000_000_000_000_001u64;
   let general_id = 120_000_000_000_000_001u64;
   let links_id = 120_000_000_000_000_002u64;
   let muted_id = 120_000_000_000_000_003u64;
   let alice_id = 100_000_000_000_000_002u64;
   let blocked_id = 100_000_000_000_000_004u64;

   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "READY",
         json!({
             "guilds": [{
                 "id": guild_id.to_string(),
                 "channels": [
                     { "id": general_id.to_string(), "name": "general" },
                     { "id": links_id.to_string(), "name": "links" },
                     { "id": muted_id.to_string(), "name": "muted-ch" }
                 ]
             }],
             "relationships": [{ "user_id": blocked_id.to_string(), "type": 2 }],
             "user_guild_settings": {
                 "entries": [{
                     "guild_id": guild_id.to_string(),
                     "muted": false,
                     "channel_overrides": [{ "channel_id": muted_id.to_string(), "muted": true }]
                 }]
             }
         }),
      ),
   );

   let links_el_hash = 987_654_321u64;
   let _ = p.on_ui_text(&mut CxV2::new(&mut host), &UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "links".to_owned(),
      context:           TextContext::ChannelName,
      has_plain_color:   false,
      id_path:           vec![
         format!("channel-list-box:{guild_id}"),
         format!("el:{links_el_hash}"),
      ],
      ancestor_divs:     2,
      runs:              vec![],
   });

   for (cid, uid) in [
      (links_id, alice_id),
      (muted_id, alice_id),
      (links_id, blocked_id),
   ] {
      p.handle_gateway_event(
         &mut CxV2::new(&mut host),
         &ev(
            "TYPING_START",
            json!({
                "guild_id": guild_id.to_string(),
                "channel_id": cid.to_string(),
                "user_id": uid.to_string()
            }),
         ),
      );
   }
   assert_eq!(
      p.active_typers_in_channel(&links_id.to_string(), 20_000)
         .len(),
      2
   );

   let row_view = (625u64 << 32) | 1u64;
   let ops = p.on_ui(&mut CxV2::new(&mut host), &UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some("el".to_owned()),
      id_number:          Some(links_el_hash),
      automation_id:      None,
      label:              None,
      child_count:        3,
      background_rgba:    None,
      view_id:            Some(row_view),
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       Some("channel-list-box".to_owned()),
         id_number:     Some(guild_id),
         automation_id: None,
         label:         None,
      }],
   });
   assert_eq!(p.tracked_channel_view(links_id), Some(row_view));
   assert_eq!(ops, vec![UiOp::PushElement(UiElement::Leaf(
      UiLeafElement::Text(UiTextSpec {
         text:         "•••".to_owned(),
         color:        Some(UiColor::SemanticToken("strong".to_owned())),
         font_size_px: Some(12.0),
         bold:         true,
         tooltip:      None,
      })
   ))]);

   let settings = TypingIndicatorSettings {
      include_current_channel: false,
      include_muted_channels:  false,
      include_ignored_users:   false,
      include_blocked_users:   false,
      indicator_mode:          "3".to_owned(),
   };
   let vis_links = p.visible_typers_for_channel(links_id, 20_000, &settings);
   assert_eq!(vis_links.len(), 1);
   assert_eq!(vis_links[0].user_id, alice_id.to_string());
   assert!(
      p.visible_typers_for_channel(muted_id, 20_000, &settings)
         .is_empty()
   );

   p.record_current_channel(links_id);
   assert!(
      p.visible_typers_for_channel(links_id, 20_000, &settings)
         .is_empty()
   );
   assert_eq!(
      typing_indicator_element(TypingIndicatorMode::Dots, 1),
      UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
         text:         "•••".to_owned(),
         color:        Some(UiColor::SemanticToken("strong".to_owned())),
         font_size_px: Some(12.0),
         bold:         true,
         tooltip:      None,
      }))
   );

   // Tracked channel TYPING_START notifies exact view; untracked falls back to
   // refresh.
   host.notified_views.clear();
   host.refresh_requests = 0;
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "TYPING_START",
         json!({ "channel_id": links_id.to_string(), "user_id": alice_id.to_string() }),
      ),
   );
   assert_eq!(host.notified_views, vec![row_view]);
   assert_eq!(host.refresh_requests, 0);

   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev(
         "TYPING_START",
         json!({ "channel_id": "120000000000000099", "user_id": alice_id.to_string() }),
      ),
   );
   assert_eq!(host.refresh_requests, 1);

   p.apply_disable(&mut CxV2::new(&mut host));
   assert!(
      p.active_typers_in_channel(&links_id.to_string(), 20_000)
         .is_empty()
   );
   assert_eq!(p.tracked_channel_view(links_id), None);
}
