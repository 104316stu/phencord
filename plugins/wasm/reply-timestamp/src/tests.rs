//! Unit tests for `ReplyTimestamp`.

#![forbid(unsafe_code)]

use std::{
   cell::RefCell,
   rc::Rc,
};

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
   ParentTarget,
   PluginV2,
   RestInterceptClass,
   SettingReader,
   ThemeToken,
   UiAncestorInfo,
   UiBadge,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiMenuItem,
   UiNodeSnapshot,
   UiOp,
   UiPanelItem,
   UiTarget,
   Verdict,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use super::{
   Clock,
   DISCORD_EPOCH_MS,
   ReplyTimestamp,
   cache::MAX_REPLY_REFS,
   civil_from_days,
   decode_snowflake_ms,
   format_reply_timestamp,
   reply_targets,
};

fn make_snowflake(ts_ms: u64, seq: u64) -> String {
   (((ts_ms.saturating_sub(DISCORD_EPOCH_MS)) << 22) | seq).to_string()
}

/// The line above a reply in Discord 2.0.102043, it has no id of its own.
fn quote_line(message: &str, label: &str) -> UiNodeSnapshot {
   let around = |name: &str, number: u64, label: Option<&str>| {
      UiAncestorInfo {
         id_name:       Some(name.to_owned()),
         id_number:     Some(number),
         automation_id: None,
         label:         label.map(str::to_owned),
      }
   };
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            None,
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        4,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         Some("el".to_owned()),
      ancestors:          vec![
         around("el", 15_578_793_397_670_542_880, None),
         around("chat-visit-{}", 10, None),
         around("msg", message.parse().unwrap(), Some(label)),
      ],
   }
}

#[test]
fn the_time_is_written_like_the_one_discord_shows() {
   for (label, clock) in [
      ("Mia , Hello , 7:50 PM", Some(Clock::Hours12)),
      ("Mia , Hello , Yesterday at 11:05 AM", Some(Clock::Hours12)),
      ("Mia , Hello , 19:50", Some(Clock::Hours24)),
      // A long message, its label is cut off before the time.
      ("Mia , See you at 7 PM", None),
      ("Mia , The score is 3:1", None),
      ("Mia , Hello", None),
   ] {
      assert_eq!(Clock::at_end_of(label), clock, "{label}");
   }
   let at = |hour: u64| {
      let ms = 1_741_478_400_000 + hour * 3_600_000 + 5 * 60_000;
      format_reply_timestamp(ms, ms, Clock::Hours12, |_| Some(0)).0
   };
   assert_eq!([at(0), at(11), at(12), at(23)], [
      "12:05 AM", "11:05 AM", "12:05 PM", "11:05 PM"
   ]);
}

/// Wrapper host supplying a custom per-timestamp UTC offset function to test
/// DST transitions.
struct DstHost {
   inner:     MockHostV2,
   offset_fn: Rc<RefCell<dyn FnMut(i64) -> Option<i32>>>,
}

impl SettingReader for DstHost {
   fn get_bool(&self, key: &str) -> Option<bool> {
      self.inner.get_bool(key)
   }
   fn get_string(&self, key: &str) -> Option<String> {
      self.inner.get_string(key)
   }
   fn get_number(&self, key: &str) -> Option<f64> {
      self.inner.get_number(key)
   }
}

impl HostApi for DstHost {
   fn log(&mut self, level: LogLevel, message: &str) {
      self.inner.log(level, message);
   }
   fn now_ms(&mut self) -> Result<u64, HostError> {
      self.inner.now_ms()
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      self.inner.unix_ms()
   }
   fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
      self.inner.store_get(key)
   }
   fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
      self.inner.store_set(key, value)
   }
   fn store_remove(&mut self, key: &str) -> Result<(), HostError> {
      self.inner.store_remove(key)
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      self.inner.store_clear()
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.current_user_id()
   }
   fn is_own_account(&mut self, user_id: &str) -> Result<bool, HostError> {
      self.inner.is_own_account(user_id)
   }
   fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, HostError> {
      self.inner.is_foreign_user(user_id)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.active_channel_id()
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      self.inner.active_guild_id()
   }
   fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), HostError> {
      self.inner.emit_local_notice(channel_id, body)
   }
   fn set_call_idle_policy(&mut self, dm: bool, afk: bool) -> Result<(), HostError> {
      self.inner.set_call_idle_policy(dm, afk)
   }
   fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), HostError> {
      self.inner.set_notification_volume_scale(scale)
   }
   fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), HostError> {
      self.inner.set_volume_boost(multiplier)
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      self.inner.os_double_click_ms()
   }
   fn request_streamer_mode(&mut self, enable: bool) -> Result<(), HostError> {
      self.inner.request_streamer_mode(enable)
   }
   fn narrator_speak(&mut self, utterance: &NarratorUtterance) -> Result<(), HostError> {
      self.inner.narrator_speak(utterance)
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      self.inner.narrator_stop()
   }
   fn show_toast(&mut self, title: &str, body: &str) -> Result<(), HostError> {
      self.inner.show_toast(title, body)
   }
   fn upsert_badge(&mut self, badge: &UiBadge) -> Result<(), HostError> {
      self.inner.upsert_badge(badge)
   }
   fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.remove_badge(id)
   }
   fn upsert_panel_item(&mut self, item: &UiPanelItem) -> Result<(), HostError> {
      self.inner.upsert_panel_item(item)
   }
   fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
      self.inner.remove_panel_item(id)
   }
   fn register_menu_item(&mut self, item: &UiMenuItem) -> Result<(), HostError> {
      self.inner.register_menu_item(item)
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
   fn set_semantic_tokens(&mut self, tokens: &[ThemeToken]) -> Result<(), HostError> {
      self.inner.set_semantic_tokens(tokens)
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      self.inner.clear_semantic_tokens()
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      self.inner.request_refresh()
   }
}

impl HostApiV2 for DstHost {
   fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.inner.set_ui_targets(targets)
   }
   fn subscribe_rest_responses(&mut self, classes: &[RestInterceptClass]) -> Result<(), HostError> {
      self.inner.subscribe_rest_responses(classes)
   }
   fn local_utc_offset_at(&mut self, unix_secs: i64) -> Result<Option<i32>, HostError> {
      Ok((self.offset_fn.borrow_mut())(unix_secs))
   }
}

#[test]
fn manifest_matches_catalog_and_least_privilege() {
   let m = ReplyTimestamp::manifest_v2();
   assert_eq!(m.base.id, "replyTimestamp");
   assert_eq!(m.base.name, "ReplyTimestamp");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Chat", "Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![
      Grant::Gateway,
      Grant::IncomingMessage,
      Grant::Time,
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::LocalTimezone,
   ]);
   assert_eq!(m.gateway_events, vec!["MESSAGE_DELETE"]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::GATEWAY_EVENT
         | ImplementedHooks::INCOMING_MESSAGE
         | ImplementedHooks::UI_LAYOUT
   );
   assert_eq!(reply_targets().len(), 1);
}

#[test]
fn civil_dates_snowflake_and_dst_formatting() {
   assert_eq!(civil_from_days(0), (1970, 1, 1));
   assert_eq!(civil_from_days(19_782), (2024, 2, 29)); // leap day

   let ref_ms = 1_741_482_000_000u64; // 2025-03-09 01:00:00 UTC (before US spring-forward)
   let now_ms = 1_741_500_000_000u64; // 2025-03-09 06:00:00 UTC (after US spring-forward)
   let sf = make_snowflake(ref_ms, 5);
   assert_eq!(decode_snowflake_ms(&sf), Some(ref_ms));

   // Simulate America/New_York: UTC-5 before 07:00 UTC (or cutover at
   // 1_741_490_000), UTC-4 after.
   let (short, tip) = format_reply_timestamp(ref_ms, now_ms, Clock::Hours24, |ts| {
      if ts < 1_741_490_000 {
         Some(-5 * 3_600)
      } else {
         Some(-4 * 3_600)
      }
   });
   assert_eq!(short, "Yesterday at 20:00");
   assert_eq!(tip, "2025-03-08 20:00:00");

   // Same local day under UTC+2.
   let (same_day, _) = format_reply_timestamp(ref_ms, ref_ms + 3_600_000, Clock::Hours24, |_| {
      Some(2 * 3_600)
   });
   assert_eq!(same_day, "03:00");

   // Older date falls back to YYYY-MM-DD HH:MM; unknown tz appends UTC.
   let (older, older_tip) =
      format_reply_timestamp(ref_ms, ref_ms + 10 * 86_400_000, Clock::Hours12, |_| None);
   assert_eq!(older, "2025-03-09 1:00 AM UTC");
   assert_eq!(older_tip, "2025-03-09 01:00:00 UTC");
}

#[test]
fn a_reply_shows_when_its_original_was_written() {
   let ref_ms = 1_741_482_000_000u64;
   let msg_ms = ref_ms + 60_000;
   let ref_sf = make_snowflake(ref_ms, 1);
   let msg_sf = make_snowflake(msg_ms, 2);

   let mut host = MockHostV2::for_plugin::<ReplyTimestamp>();
   host.v1.unix_ms = ref_ms + 120_000;
   host.local_utc_offset_secs = Some(0);
   let mut h = TestHarnessV2::<ReplyTimestamp>::with_host(host);
   h.enable().unwrap();
   assert_eq!(h.host().ui_targets, [UiTarget::ParentOf(ParentTarget {
      child: UiLeafTarget::IdOrAutomation("reply-glyph".to_owned()),
      depth: 1,
   })]);

   let payload = format!(r#"{{"id":"{msg_sf}","message_reference":{{"message_id":"{ref_sf}"}}}}"#);
   assert_eq!(h.dispatch_incoming(&payload), Verdict::Pass);
   assert_eq!(h.plugin().reply_ref_count(), 1);

   // The line of the quote gets the time at its end.
   let node = quote_line(&msg_sf, "Mia replying to Leo , Me , 7:50 PM");
   let ops = h.dispatch_ui(&node);
   match ops.as_slice() {
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec)))] => {
         assert_eq!(spec.text, " 1:00 AM");
         assert_eq!(spec.tooltip.as_deref(), Some("2025-03-09 01:00:00"));
      },
      other => panic!("unexpected ops: {other:?}"),
   }

   // The offset of the time zone is asked for once a minute.
   let mut dst_inner = MockHostV2::for_plugin::<ReplyTimestamp>();
   dst_inner.v1.unix_ms = ref_ms + 120_000;
   let offset_calls = Rc::new(RefCell::new(0usize));
   let offset_calls_ref = Rc::clone(&offset_calls);
   let mut dst_host = DstHost {
      inner:     dst_inner,
      offset_fn: Rc::new(RefCell::new(move |_| {
         *offset_calls_ref.borrow_mut() += 1;
         Some(3 * 3_600)
      })),
   };
   let mut p = ReplyTimestamp::default();
   p.enable_v2(&mut CxV2::new(&mut dst_host)).unwrap();
   let quoted = format!(r#"{{"id":"{msg_sf}","referenced_message":{{"id":"{ref_sf}"}}}}"#);
   let _ = p.on_incoming_message_v2(&mut CxV2::new(&mut dst_host), &quoted);
   let direct_node = quote_line(&msg_sf, "Mia replying to Leo , Me , 19:50");
   let direct_ops = p.on_ui(&mut CxV2::new(&mut dst_host), &direct_node);
   match direct_ops.as_slice() {
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec)))] => {
         assert_eq!(spec.text, " 04:00");
      },
      other => panic!("unexpected direct ops: {other:?}"),
   }
   assert_eq!(*offset_calls.borrow(), 2);

   // Repeated redraw within the same minute reuses cached formatting with zero
   // offset calls.
   let cached_ops = p.on_ui(&mut CxV2::new(&mut dst_host), &direct_node);
   assert_eq!(cached_ops, direct_ops);
   assert_eq!(*offset_calls.borrow(), 2);

   // Advancing to the next day invalidates the per-minute cache entry.
   dst_host.inner.v1.unix_ms = ref_ms + 86_400_000;
   let next_day_ops = p.on_ui(&mut CxV2::new(&mut dst_host), &direct_node);
   match next_day_ops.as_slice() {
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec)))] => {
         assert_eq!(spec.text, " Yesterday at 04:00");
      },
      other => panic!("unexpected next-day ops: {other:?}"),
   }
   assert_eq!(*offset_calls.borrow(), 4);

   // Of a deleted message nothing is left.
   h.dispatch_gateway(&GatewayEvent {
      name:            "MESSAGE_DELETE".to_owned(),
      payload_json:    format!(r#"{{"id":"{msg_sf}"}}"#),
      current_user_id: None,
   });
   assert!(h.dispatch_ui(&node).is_empty());

   // Cache remains bounded.
   for i in 0..(MAX_REPLY_REFS + 32) {
      let m = make_snowflake(ref_ms + i as u64, 1);
      let r = make_snowflake(ref_ms + i as u64, 2);
      let _ = h.dispatch_incoming(&format!(
         r#"{{"id":"{m}","message_reference":{{"message_id":"{r}"}}}}"#
      ));
   }
   assert_eq!(h.plugin().reply_ref_count(), MAX_REPLY_REFS);

   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert_eq!(h.plugin().reply_ref_count(), 0);
}

#[test]
fn a_time_is_written_anew_once_the_clock_is_known() {
   let ref_ms = 1_741_482_000_000u64;
   let quoted = make_snowflake(ref_ms, 1);
   let answer = make_snowflake(ref_ms + 60_000, 2);
   let mut host = MockHostV2::for_plugin::<ReplyTimestamp>();
   host.v1.unix_ms = ref_ms + 120_000;
   host.local_utc_offset_secs = Some(0);
   let mut h = TestHarnessV2::<ReplyTimestamp>::with_host(host);
   h.enable().unwrap();
   let _ = h.dispatch_incoming(&format!(
      r#"{{"id":"{answer}","message_reference":{{"message_id":"{quoted}"}}}}"#
   ));
   // The label of a long message is cut off before the time.
   for (label, time) in [("Mia , So I", " 01:00"), ("Mia , Me , 7:50 PM", " 1:00 AM")] {
      let ops = h.dispatch_ui(&quote_line(&answer, label));
      let [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(shown)))] = &ops[..] else {
         panic!("{ops:?}");
      };
      assert_eq!(shown.text, time);
   }
}
