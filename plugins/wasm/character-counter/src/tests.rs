//! Unit tests for `CharacterCounter`: tiers, questions for the text, errors.

#![forbid(unsafe_code)]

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
   UiColor,
   UiElement,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
   testing::MockHost,
};

use crate::{
   CharacterCounter,
   character_counter_badge,
   character_counter_targets,
   evaluate_char_count,
};

struct TestHostV2 {
   inner:              MockHost,
   ui_targets:         Vec<UiTarget>,
   composer_reqs:      Vec<u64>,
   next_req:           u64,
   composer_available: bool,
}

impl TestHostV2 {
   fn new() -> Self {
      Self {
         inner:              MockHost::for_plugin::<CharacterCounter>(),
         ui_targets:         Vec::new(),
         composer_reqs:      Vec::new(),
         next_req:           1,
         composer_available: true,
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
      // Mirrors real host `REFRESH_GRANTS_V2`: `GrantV2::UiTapLayout`
      // authorizes `request_refresh`.
      self.inner.refresh_requests += 1;
      Ok(())
   }
}

impl HostApiV2 for TestHostV2 {
   fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.ui_targets = targets.to_vec();
      Ok(())
   }
   fn request_composer_text(&mut self) -> Result<u64, HostError> {
      if !self.composer_available {
         return Err(HostError::Unavailable);
      }
      let id = self.next_req;
      self.next_req += 1;
      self.composer_reqs.push(id);
      Ok(id)
   }
}

fn text_badge(text: &str, color: UiColor, bold: bool) -> UiElement {
   UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
      text: text.to_owned(),
      color: Some(color),
      font_size_px: Some(11.0),
      bold,
      tooltip: None,
   }))
}

#[test]
fn renders_badge_tiers_and_tracks_live_composer_text() {
   let m = <CharacterCounter as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "characterCounter");
   assert_eq!(m.base.needs, vec![Grant::Time]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::ComposerRead
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::UI_LAYOUT | ImplementedHooks::ASYNC_CALLBACKS
   );
   assert_eq!(character_counter_targets(), vec![UiTarget::ParentOf(
      ParentTarget {
         child: UiLeafTarget::Id("emoji-tooltip".to_owned()),
         depth: 1,
      }
   )]);

   assert_eq!(character_counter_badge(0, true, false), None);
   assert_eq!(
      character_counter_badge(42, true, false),
      Some(text_badge(
         "42 / 2000",
         UiColor::SemanticToken("muted".to_owned()),
         false
      ))
   );
   assert_eq!(
      character_counter_badge(1550, true, false),
      Some(text_badge("1550 / 2000", UiColor::Rgba(0xFAA6_1AFF), false))
   );
   assert_eq!(
      character_counter_badge(1900, true, false),
      Some(text_badge("1900 / 2000", UiColor::Rgba(0xF047_47FF), true))
   );
   assert_eq!(
      character_counter_badge(2050, false, false),
      Some(text_badge(
         "2050 / 2000",
         UiColor::SemanticToken("muted".to_owned()),
         true
      ))
   );
   assert_eq!(evaluate_char_count("abc", true).remaining, 1997);
}

/// The row of buttons in the message box.
fn buttons() -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            None,
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        5,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

fn shown(plugin: &mut CharacterCounter, host: &mut TestHostV2) -> Option<String> {
   match plugin.on_ui(&mut CxV2::new(host), &buttons()).as_slice() {
      [] => None,
      [
         UiOp::InsertElement(UiInsert {
            index: 0,
            element: UiElement::Leaf(UiLeafElement::Text(text)),
         }),
      ] => Some(text.text.clone()),
      other => panic!("{other:?}"),
   }
}

#[test]
fn the_last_letter_counts_when_typing_is_faster_than_the_answer() {
   let mut host = TestHostV2::new();
   let mut plugin = CharacterCounter::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   assert_eq!(host.ui_targets.len(), 1);

   assert_eq!(shown(&mut plugin, &mut host), None);
   assert_eq!(host.composer_reqs, [1]);
   // Two more letters come before the answer, and nothing after them.
   assert_eq!(shown(&mut plugin, &mut host), None);
   assert_eq!(shown(&mut plugin, &mut host), None);
   assert_eq!(host.composer_reqs, [1]);
   plugin.on_composer_text(&mut CxV2::new(&mut host), 1, Some("h"));
   assert_eq!(host.inner.refresh_requests, 1);
   assert_eq!(host.composer_reqs, [1, 2]);
   // The answer to an old question changes nothing.
   plugin.on_composer_text(&mut CxV2::new(&mut host), 1, Some("stale"));
   plugin.on_composer_text(&mut CxV2::new(&mut host), 2, Some("héy"));
   assert_eq!(plugin.last_observed_char_count(), 3);

   // The new number is drawn, which asks once more and then no longer.
   assert_eq!(shown(&mut plugin, &mut host).as_deref(), Some("3 / 2000"));
   assert_eq!(host.composer_reqs, [1, 2, 3]);
   plugin.on_composer_text(&mut CxV2::new(&mut host), 3, Some("héy"));
   assert_eq!(host.inner.refresh_requests, 2);
   assert_eq!(host.composer_reqs, [1, 2, 3]);

   // Sent. The box is empty again.
   shown(&mut plugin, &mut host);
   plugin.on_composer_text(&mut CxV2::new(&mut host), 4, None);
   assert_eq!(shown(&mut plugin, &mut host), None);
}

#[test]
fn a_missing_box_and_a_late_answer_do_no_harm() {
   let mut host = TestHostV2::new();
   let mut plugin = CharacterCounter::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   host.composer_available = false;
   assert_eq!(shown(&mut plugin, &mut host), None);
   host.composer_available = true;
   assert_eq!(shown(&mut plugin, &mut host), None);
   assert_eq!(host.composer_reqs.len(), 1);

   plugin.apply_disable(&mut CxV2::new(&mut host));
   let late = host.composer_reqs[0];
   plugin.on_composer_text(&mut CxV2::new(&mut host), late, Some("late"));
   assert_eq!(plugin.last_observed_char_count(), 0);
   assert!(host.ui_targets.is_empty());
}

#[test]
fn a_narrow_message_box_gets_the_number_alone() {
   let mut host = TestHostV2::new();
   let mut plugin = CharacterCounter::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   shown(&mut plugin, &mut host);
   plugin.on_composer_text(&mut CxV2::new(&mut host), 1, Some("hey"));
   // Discord takes the GIF and sticker buttons out.
   let mut narrow = buttons();
   narrow.child_count = 3;
   let ops = plugin.on_ui(&mut CxV2::new(&mut host), &narrow);
   assert_eq!(ops, vec![UiOp::InsertElement(UiInsert {
      index:   0,
      element: text_badge("3", UiColor::SemanticToken("muted".to_owned()), false),
   })]);
}

#[test]
fn idle_repaints_slow_down_without_delaying_typing() {
   let mut host = TestHostV2::new();
   let mut plugin = CharacterCounter::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   // 60 fps idle frames over 1 second (GIF or scrolling while not typing) must
   // not trigger 60 composer reads.
   for frame in 0..60u64 {
      host.inner.now_ms = 1_000 + frame * 16;
      let before = host.composer_reqs.len();
      assert_eq!(shown(&mut plugin, &mut host), None);
      if let Some(&req_id) = host.composer_reqs.get(before) {
         plugin.on_composer_text(&mut CxV2::new(&mut host), req_id, Some(""));
      }
   }
   assert!(
      host.composer_reqs.len() <= 10,
      "expected throttled idle reads, got {}",
      host.composer_reqs.len()
   );

   // Once text changes on the next probe while repaints are still ongoing,
   // typing resumes with zero lag on back-to-back keystrokes.
   host.inner.now_ms = 1_980;
   let req_start = host.composer_reqs.len();
   shown(&mut plugin, &mut host);
   assert_eq!(host.composer_reqs.len(), req_start + 1);
   let r1 = *host.composer_reqs.last().unwrap();
   plugin.on_composer_text(&mut CxV2::new(&mut host), r1, Some("a"));
   assert_eq!(shown(&mut plugin, &mut host).as_deref(), Some("1 / 2000"));
   let r_echo = *host.composer_reqs.last().unwrap();
   host.inner.now_ms = 1_982;
   plugin.on_composer_text(&mut CxV2::new(&mut host), r_echo, Some("a"));

   // Next letter 20 ms later is read immediately.
   host.inner.now_ms = 2_002;
   let before_b = host.composer_reqs.len();
   shown(&mut plugin, &mut host);
   assert_eq!(host.composer_reqs.len(), before_b + 1);
   let r2 = *host.composer_reqs.last().unwrap();
   plugin.on_composer_text(&mut CxV2::new(&mut host), r2, Some("ab"));
   assert_eq!(plugin.last_observed_char_count(), 2);

   // Sparse idle repaints (cursor blinks 500 ms apart) never throttle the first
   // keystroke right after a blink.
   host.inner.now_ms = 3_000;
   let before_blink1 = host.composer_reqs.len();
   shown(&mut plugin, &mut host);
   assert_eq!(host.composer_reqs.len(), before_blink1 + 1);
   let rb1 = *host.composer_reqs.last().unwrap();
   plugin.on_composer_text(&mut CxV2::new(&mut host), rb1, Some("ab"));

   host.inner.now_ms = 3_500;
   let before_blink2 = host.composer_reqs.len();
   shown(&mut plugin, &mut host);
   assert_eq!(host.composer_reqs.len(), before_blink2 + 1);
   let rb2 = *host.composer_reqs.last().unwrap();
   plugin.on_composer_text(&mut CxV2::new(&mut host), rb2, Some("ab"));

   host.inner.now_ms = 3_510;
   let before_key = host.composer_reqs.len();
   shown(&mut plugin, &mut host);
   assert_eq!(host.composer_reqs.len(), before_key + 1);
}
