//! Unit tests for `HideMedia` (`hideAttachments`) persistence, targets, and
//! media hiding.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use phencord_sdk::{
   CxV2,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   ParentTarget,
   PluginV2,
   SettingReader,
   UiActionEvent,
   UiAncestorInfo,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   testing::MockHost,
};

use crate::{
   ACTION_TOGGLE_HIDE,
   HideAttachments,
   MAX_HIDDEN,
   STORE_KEY,
   TARGET_HOVER_BAR,
   TARGET_MOSAIC,
   TARGET_STICKER,
   bar_button,
   hide_attachments_targets,
   insert_bounded,
   is_media,
   parse_store,
};

const GONE_VIEW: u64 = 99;

struct TestHostV2 {
   inner:      MockHost,
   ui_targets: Vec<UiTarget>,
   notified:   Vec<u64>,
}

impl TestHostV2 {
   fn new() -> Self {
      Self {
         inner:      MockHost::for_plugin::<HideAttachments>(),
         ui_targets: Vec::new(),
         notified:   Vec::new(),
      }
   }
}

impl SettingReader for TestHostV2 {
   fn get_bool(&self, k: &str) -> Option<bool> {
      self.inner.get_bool(k)
   }
   fn get_string(&self, k: &str) -> Option<String> {
      self.inner.get_string(k)
   }
   fn get_number(&self, k: &str) -> Option<f64> {
      self.inner.get_number(k)
   }
}

impl HostApi for TestHostV2 {
   fn log(&mut self, l: phencord_sdk::LogLevel, m: &str) {
      self.inner.log(l, m);
   }
   fn now_ms(&mut self) -> Result<u64, HostError> {
      self.inner.now_ms()
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      self.inner.unix_ms()
   }
   fn store_get(&mut self, k: &str) -> Result<Option<String>, HostError> {
      self.inner.store_get(k)
   }
   fn store_set(&mut self, k: &str, v: &str) -> Result<(), HostError> {
      self.inner.store_set(k, v)
   }
   fn store_remove(&mut self, k: &str) -> Result<(), HostError> {
      self.inner.store_remove(k)
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      self.inner.store_clear()
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.current_user_id()
   }
   fn is_own_account(&mut self, u: &str) -> Result<bool, HostError> {
      self.inner.is_own_account(u)
   }
   fn is_foreign_user(&mut self, u: &str) -> Result<bool, HostError> {
      self.inner.is_foreign_user(u)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.active_channel_id()
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.active_guild_id()
   }
   fn emit_local_notice(&mut self, c: &str, b: &str) -> Result<(), HostError> {
      self.inner.emit_local_notice(c, b)
   }
   fn set_call_idle_policy(&mut self, d: bool, a: bool) -> Result<(), HostError> {
      self.inner.set_call_idle_policy(d, a)
   }
   fn set_notification_volume_scale(&mut self, s: Option<f32>) -> Result<(), HostError> {
      self.inner.set_notification_volume_scale(s)
   }
   fn set_volume_boost(&mut self, m: Option<f64>) -> Result<(), HostError> {
      self.inner.set_volume_boost(m)
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      self.inner.os_double_click_ms()
   }
   fn request_streamer_mode(&mut self, e: bool) -> Result<(), HostError> {
      self.inner.request_streamer_mode(e)
   }
   fn narrator_speak(&mut self, u: &phencord_sdk::NarratorUtterance) -> Result<(), HostError> {
      self.inner.narrator_speak(u)
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      self.inner.narrator_stop()
   }
   fn show_toast(&mut self, t: &str, b: &str) -> Result<(), HostError> {
      self.inner.show_toast(t, b)
   }
   fn upsert_badge(&mut self, b: &phencord_sdk::UiBadge) -> Result<(), HostError> {
      self.inner.upsert_badge(b)
   }
   fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.remove_badge(id)
   }
   fn upsert_panel_item(&mut self, i: &phencord_sdk::UiPanelItem) -> Result<(), HostError> {
      self.inner.upsert_panel_item(i)
   }
   fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.remove_panel_item(id)
   }
   fn register_menu_item(&mut self, i: &phencord_sdk::UiMenuItem) -> Result<(), HostError> {
      self.inner.register_menu_item(i)
   }
   fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.unregister_menu_item(id)
   }
   fn set_css(&mut self, css: &str) -> Result<(), HostError> {
      self.inner.set_css(css)
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      self.inner.clear_css()
   }
   fn set_semantic_tokens(&mut self, t: &[phencord_sdk::ThemeToken]) -> Result<(), HostError> {
      self.inner.set_semantic_tokens(t)
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      self.inner.clear_semantic_tokens()
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      self.inner.request_refresh()
   }
}

impl HostApiV2 for TestHostV2 {
   fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.ui_targets = targets.to_vec();
      Ok(())
   }
   fn notify_view(&mut self, view_id: u64) -> Result<(), HostError> {
      if view_id == GONE_VIEW {
         return Err(HostError::Unavailable);
      }
      self.notified.push(view_id);
      Ok(())
   }
}

#[test]
fn manifest_targets_and_store_roundtrip() {
   let m = <HideAttachments as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "hideAttachments");
   assert_eq!(m.base.name, "HideMedia");
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![Grant::LocalStore, Grant::UiSurface]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::UI_LAYOUT | ImplementedHooks::UI_ACTION
   );

   let targets = hide_attachments_targets();
   assert_eq!(targets.len(), 10);
   assert!(targets.contains(&UiTarget::ParentOf(ParentTarget {
      child: UiLeafTarget::Id("mh-upper".to_owned()),
      depth: 2,
   })));
   assert!(targets.contains(&UiTarget::Leaf(UiLeafTarget::Id("{}-{}".to_owned()))));

   let ids =
      parse_store(r#"{"hidden_ids":["0","2","not a snowflake",3,"1"],"revealed_ids":["9"]}"#);
   assert_eq!(ids.into_iter().collect::<Vec<_>>(), vec![1, 2]);
   assert!(parse_store("null").is_empty());

   let mut bounded = BTreeSet::new();
   for id in 1..=MAX_HIDDEN as u64 + 1 {
      insert_bounded(&mut bounded, id);
   }
   assert_eq!(bounded.len(), MAX_HIDDEN);
   assert!(!bounded.contains(&1));
   assert!(bounded.contains(&(MAX_HIDDEN as u64 + 1)));
}

#[test]
fn toggles_persists_hides_media_and_gates_stickers_and_text() {
   assert_eq!(bar_button(7, false, false), None);
   assert!(bar_button(7, false, true).is_some());
   assert!(bar_button(7, true, false).is_some());

   assert!(is_media(
      TARGET_STICKER,
      Some("Sticker, Wave, Hello"),
      false
   ));
   assert!(!is_media(TARGET_STICKER, None, false));
   assert!(!is_media(TARGET_STICKER, Some(""), false));
   assert!(is_media(1, None, false));
   assert!(!is_media(1, None, true));

   let mut host = TestHostV2::new();
   let msg = 1_580_000_000_000_000_101u64;
   host
      .inner
      .store
      .insert(STORE_KEY.to_owned(), format!(r#"["{msg}"]"#));
   let mut plugin = HideAttachments::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert_eq!(host.ui_targets.len(), 10);
   assert!(plugin.is_hidden(msg));

   // Media node under hidden `message-row-<id>` emits UiOp::Hide.
   let media_node = UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 4,
      id_name:            None,
      id_number:          None,
      automation_id:      Some("embed-article-1".to_owned()),
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       None,
         id_number:     None,
         automation_id: Some(format!("message-row-{msg}")),
         label:         None,
      }],
   };
   assert_eq!(plugin.on_ui(&mut CxV2::new(&mut host), &media_node), vec![
      UiOp::Hide
   ]);
   assert!(plugin.has_media(msg));

   // Node id_name / automation_id fallback works with static `message-row`
   // ancestor.
   let fallback_node = UiNodeSnapshot {
      node_handle:        2,
      matched_target_idx: 4,
      id_name:            Some(format!("embed-article-{msg}-0")),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       Some("message-row".to_owned()),
         id_number:     None,
         automation_id: None,
         label:         None,
      }],
   };
   // The first embed says so, on every frame; the others are only hidden.
   for _ in 0..2 {
      let ops = plugin.on_ui(&mut CxV2::new(&mut host), &fallback_node);
      assert!(matches!(ops.as_slice(), [
         UiOp::RemoveChild(0),
         UiOp::PushElement(_)
      ]));
   }
   for (target, id) in [
      (4, format!("embed-article-{msg}-1")),
      (4, format!("embed-frame-{msg}-0")),
      (4, format!("embed-{msg}-0")),
      (TARGET_MOSAIC, "el".to_owned()),
      (9, format!("gifv-{msg}")),
   ] {
      let node = UiNodeSnapshot {
         matched_target_idx: target,
         id_name: Some(id),
         ..UiNodeSnapshot {
            ancestors: media_node.ancestors.clone(),
            ..fallback_node.clone()
         }
      };
      assert_eq!(plugin.on_ui(&mut CxV2::new(&mut host), &node), vec![
         UiOp::Hide
      ]);
   }
   // The box around a video says so too, however much is in it.
   plugin.notices.clear();
   let video = UiNodeSnapshot {
      id_name: Some("el".to_owned()),
      id_number: Some(7),
      child_count: 2,
      ancestors: media_node.ancestors.clone(),
      ..fallback_node.clone()
   };
   for _ in 0..2 {
      let ops = plugin.on_ui(&mut CxV2::new(&mut host), &video);
      assert!(matches!(ops.as_slice(), [
         UiOp::RemoveChild(1),
         UiOp::RemoveChild(0),
         UiOp::PushElement(_)
      ]));
   }
   let chat_row_fallback = UiNodeSnapshot {
      matched_target_idx: 5,
      id_name: None,
      automation_id: Some(format!("chat-row-{msg}-0")),
      ..fallback_node
   };
   assert_eq!(
      plugin.on_ui(&mut CxV2::new(&mut host), &chat_row_fallback),
      vec![UiOp::Hide]
   );

   // Hover bar node injects Show Media button before More.
   let bar_node = UiNodeSnapshot {
      matched_target_idx: TARGET_HOVER_BAR,
      child_count: 4,
      ..media_node.clone()
   };
   let ops = plugin.on_ui(&mut CxV2::new(&mut host), &bar_node);
   assert!(matches!(ops.as_slice(), [UiOp::InsertElement(ins)] if ins.index == 3));

   // Toggle off persists empty list and requests refresh.
   plugin.on_ui_action_v2(&mut CxV2::new(&mut host), &UiActionEvent {
      action_id:    ACTION_TOGGLE_HIDE.to_owned(),
      target_id:    Some(msg.to_string()),
      payload_json: None,
   });
   assert!(!plugin.is_hidden(msg));
   assert_eq!(
      host.inner.store.get(STORE_KEY).map(String::as_str),
      Some("[]")
   );
   assert_eq!(host.inner.refresh_requests, 1);
   assert!(
      plugin
         .on_ui(&mut CxV2::new(&mut host), &media_node)
         .is_empty()
   );

   // Disable clears memory and unregisters targets.
   plugin.apply_disable(&mut CxV2::new(&mut host));
   assert!(!plugin.has_media(msg));
   assert!(host.ui_targets.is_empty());
}

#[test]
fn a_click_lays_out_only_the_message_when_its_views_are_known() {
   const BAR: u64 = 11;
   const ROW: u64 = 12;
   let node = |msg: u64, target: u16, view: Option<u64>| {
      UiNodeSnapshot {
         node_handle:        1,
         matched_target_idx: target,
         id_name:            Some(format!("embed-{msg}-0")),
         id_number:          None,
         automation_id:      None,
         label:              None,
         child_count:        2,
         background_rgba:    None,
         view_id:            view,
         nearest_id:         None,
         ancestors:          vec![UiAncestorInfo {
            id_name:       None,
            id_number:     None,
            automation_id: Some(format!("message-row-{msg}")),
            label:         None,
         }],
      }
   };
   let base = 1_580_000_000_000_000_200u64;
   // What was drawn of a message, what is laid out after a click on its button,
   // and whether that is the whole window.
   type Case = (&'static [(u16, Option<u64>)], &'static [u64], usize);
   let cases: [Case; 5] = [
      (
         &[(4, Some(ROW)), (0, Some(BAR)), (4, Some(ROW))],
         &[BAR, ROW],
         0,
      ),
      (&[(0, Some(BAR))], &[], 1),
      (&[(4, Some(ROW)), (4, None)], &[], 1),
      (&[(4, Some(ROW)), (0, None)], &[ROW], 0),
      (&[(4, Some(ROW)), (4, Some(GONE_VIEW))], &[ROW], 1),
   ];
   for (msg, (drawn, notified, refreshes)) in (base..).zip(cases) {
      let mut host = TestHostV2::new();
      let mut plugin = HideAttachments::default();
      plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
      for &(target, view) in drawn {
         plugin.on_ui(&mut CxV2::new(&mut host), &node(msg, target, view));
      }
      plugin.on_ui_action_v2(&mut CxV2::new(&mut host), &UiActionEvent {
         action_id:    ACTION_TOGGLE_HIDE.to_owned(),
         target_id:    Some(msg.to_string()),
         payload_json: None,
      });
      assert!(plugin.is_hidden(msg));
      assert_eq!(host.notified, notified);
      assert_eq!(host.inner.refresh_requests, refreshes);
   }
}
