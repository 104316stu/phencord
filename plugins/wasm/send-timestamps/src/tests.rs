//! Unit tests ported from native `tests_timestamps.rs` plus host-offset DST
//! tests.

use phencord_sdk::{
   CachedPluginV2,
   Cx,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   PluginV2,
   SettingReader,
   Verdict,
   testing::MockHost,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   FixedOffset,
   OffsetProvider,
   SendTimestamps,
   SendTimestampsSettings,
   offset::{
      days_from_civil,
      days_in_month,
   },
   rewrite_timestamps_at,
};

const DAY: i64 = 86_400;

/// 2026-05-01 10:00 UTC, which is 13:00 in Moscow (UTC+3).
fn now() -> i64 {
   days_from_civil(2026, 5, 1) * DAY + 10 * 3600
}

/// UTC instant of `h:m` Moscow time on 2026-05-01 (+ `days`).
fn msk(days: i64, h: i64, m: i64) -> i64 {
   (days_from_civil(2026, 5, 1) + days) * DAY + (h - 3) * 3600 + m * 60
}

fn rewrite(text: &str) -> Option<String> {
   let mut zone = FixedOffset(3 * 3600);
   rewrite_timestamps_at(text, now(), Some(&mut zone))
}

/// Minimal `CET-1CEST,M3.5.0,M10.5.0/3` offset provider matching Europe/Berlin.
struct BerlinZone;

impl BerlinZone {
   fn last_sunday_day(year: i64, month: u32) -> u32 {
      let last = days_in_month(year, month);
      // 1970-01-01 was Thursday (4); Sunday is 0.
      let dow = (days_from_civil(year, month, last) + 4).rem_euclid(7) as u32;
      last - dow
   }

   fn year_from_days(days_since_epoch: i64) -> i64 {
      let z = days_since_epoch + 719_468;
      let era = z.div_euclid(146_097);
      let doe = z.rem_euclid(146_097);
      let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
      let y = yoe + era * 400;
      let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
      let mp = (5 * doy + 2) / 153;
      if mp < 10 { y } else { y + 1 }
   }
}

impl OffsetProvider for BerlinZone {
   fn utc_offset_at(&mut self, unix_secs: i64) -> Option<i32> {
      let year = Self::year_from_days(unix_secs.div_euclid(DAY));
      let start = days_from_civil(year, 3, Self::last_sunday_day(year, 3)) * DAY + 3600;
      let end = days_from_civil(year, 10, Self::last_sunday_day(year, 10)) * DAY + 3600;
      if unix_secs >= start && unix_secs < end {
         Some(2 * 3600)
      } else {
         Some(3600)
      }
   }
}

struct TzMockHost {
   inner:         MockHost,
   offset:        Option<i32>,
   berlin:        bool,
   unix_ms_calls: usize,
}

impl TzMockHost {
   fn fixed(offset: Option<i32>) -> Self {
      let mut inner = MockHost::for_plugin::<SendTimestamps>();
      inner.unix_ms = (now() as u64) * 1000;
      Self {
         inner,
         offset,
         berlin: false,
         unix_ms_calls: 0,
      }
   }

   fn berlin(unix_secs: i64) -> Self {
      let mut inner = MockHost::for_plugin::<SendTimestamps>();
      inner.unix_ms = (unix_secs as u64) * 1000;
      Self {
         inner,
         offset: None,
         berlin: true,
         unix_ms_calls: 0,
      }
   }
}

impl SettingReader for TzMockHost {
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

impl HostApi for TzMockHost {
   fn log(&mut self, l: LogLevel, m: &str) {
      self.inner.log(l, m);
   }
   fn now_ms(&mut self) -> Result<u64, HostError> {
      self.inner.now_ms()
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      self.unix_ms_calls += 1;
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
   fn is_own_account(&mut self, id: &str) -> Result<bool, HostError> {
      self.inner.is_own_account(id)
   }
   fn is_foreign_user(&mut self, id: &str) -> Result<bool, HostError> {
      self.inner.is_foreign_user(id)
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
   fn set_call_idle_policy(&mut self, a: bool, b: bool) -> Result<(), HostError> {
      self.inner.set_call_idle_policy(a, b)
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

impl HostApiV2 for TzMockHost {
   fn local_utc_offset_at(&mut self, unix_secs: i64) -> Result<Option<i32>, HostError> {
      if self.berlin {
         Ok(BerlinZone.utc_offset_at(unix_secs))
      } else {
         Ok(self.offset)
      }
   }
}

#[test]
fn manifest_v2_declares_expected_metadata_and_capabilities() {
   let manifest = <SendTimestamps as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.id, "sendTimestamps");
   assert_eq!(manifest.base.abi_version, 2);
   assert_eq!(manifest.base.needs, vec![
      Grant::OutgoingMessage,
      Grant::EditMessage,
      Grant::Time,
      Grant::DynamicTheme,
      Grant::UiSurface,
   ]);
   assert_eq!(manifest.needs_v2, vec![
      GrantV2::LocalTimezone,
      GrantV2::UiTapLayout,
   ]);
   assert!(manifest.hooks.contains(ImplementedHooks::OUTGOING_MESSAGE));
   assert!(manifest.hooks.contains(ImplementedHooks::EDIT_MESSAGE));
   assert_eq!(manifest.base.settings.len(), 1);
   assert_eq!(manifest.base.settings[0].key, "replaceMessageContents");
}

#[test]
fn backticked_times_become_local_timestamps() {
   assert_eq!(
      rewrite("Meet at `14:30`, ok?").as_deref(),
      Some(format!("Meet at <t:{}:t>, ok?", msk(0, 14, 30)).as_str())
   );
   let cases = [
      ("`13:00`", msk(0, 13, 0)),
      ("`12:59`", msk(1, 12, 59)),
      ("`9:05`", msk(1, 9, 5)),
      ("`0:00`", msk(1, 0, 0)),
      ("`23:59`", msk(0, 23, 59)),
      ("`24:00`", msk(1, 0, 0)),
      ("`12:00 AM`", msk(1, 0, 0)),
      ("`12:30pm`", msk(1, 12, 30)),
      ("`1:30pm`", msk(0, 13, 30)),
      ("`0:13PM`", msk(1, 12, 13)),
      ("`3:51 am`", msk(1, 3, 51)),
      ("`11:15 Pm`", msk(0, 23, 15)),
   ];
   for (input, unix) in cases {
      assert_eq!(rewrite(input), Some(format!("<t:{unix}:t>")), "{input}");
   }
}

#[test]
fn plain_times_scores_dates_and_offsets_stay_as_typed() {
   for text in [
      "Meet at 12:30",
      "The score was 2:1 and 3:21",
      "John 3:16, video 1:15:30",
      "Deadline 2026-05-01 14:30",
      "-5m +2h -10d +1d3h",
      "||12:30|| **12:30** (12:30)",
      "https://x.test:8080/a <t:123:f>",
   ] {
      assert_eq!(rewrite(text), None, "{text:?}");
   }
   for code in [
      "```12:30```",
      "``12:30``",
      "`12:60`",
      "`25:00`",
      "`24:30`",
      "`13:00 PM`",
      "`12:30 xm`",
      "`1230`",
      "`12:3`",
      "`123:00`",
      "`12:30  PM`",
      "` 12:30`",
   ] {
      assert_eq!(rewrite(code), None, "{code:?}");
   }
}

#[test]
fn local_date_dst_transition_and_missing_zone() {
   // 23:30 UTC on April 30 is already May 1 in Moscow.
   let late = days_from_civil(2026, 4, 30) * DAY + 23 * 3600 + 30 * 60;
   let mut zone = FixedOffset(3 * 3600);
   assert_eq!(
      rewrite_timestamps_at("`8:00`", late, Some(&mut zone)),
      Some(format!("<t:{}:t>", msk(0, 8, 0)))
   );

   // Daylight saving zone uses the offset valid on that day.
   let mut berlin = BerlinZone;
   let summer = days_from_civil(2026, 7, 1) * DAY + 8 * 3600;
   assert_eq!(
      rewrite_timestamps_at("`12:00`", summer, Some(&mut berlin)),
      Some(format!(
         "<t:{}:t>",
         days_from_civil(2026, 7, 1) * DAY + 10 * 3600
      ))
   );

   // Summer time ends on 2026-10-25: 09:00 is 08:00 UTC asked the evening
   // before.
   let evening = days_from_civil(2026, 10, 24) * DAY + 18 * 3600;
   assert_eq!(
      rewrite_timestamps_at("`9:00`", evening, Some(&mut berlin)),
      Some(format!(
         "<t:{}:t>",
         days_from_civil(2026, 10, 25) * DAY + 8 * 3600
      ))
   );

   // Without a known zone local times are left untouched while relative still
   // works.
   assert_eq!(rewrite_timestamps_at("`12:30`", now(), None), None);
   assert_eq!(rewrite_timestamps_at("/ts 12:30", now(), None), None);
   assert_eq!(
      rewrite_timestamps_at("/ts +2h", now(), None),
      Some(format!("<t:{}:R>", now() + 7200))
   );
}

#[test]
fn slash_ts_command_uses_local_time_unless_z_is_given() {
   assert_eq!(
      rewrite("/ts 14:30").as_deref(),
      Some(format!("<t:{}:t>", msk(0, 14, 30)).as_str())
   );
   assert_eq!(
      rewrite("/ts 2026-05-02 14:30").as_deref(),
      Some(format!("<t:{}:f>", msk(1, 14, 30)).as_str())
   );
   assert_eq!(
      rewrite("/ts 2026-05-02 14:30Z:R").as_deref(),
      Some(
         format!(
            "<t:{}:R>",
            days_from_civil(2026, 5, 2) * DAY + 14 * 3600 + 1800
         )
         .as_str()
      )
   );
   assert_eq!(
      rewrite("see /ts +2h:t and /ts now").as_deref(),
      Some(format!("see <t:{}:t> and <t:{}:f>", now() + 7200, now()).as_str())
   );
   assert_eq!(
      rewrite("/ts 1700000000:R").as_deref(),
      Some("<t:1700000000:R>")
   );
}

#[test]
fn plugin_hooks_respect_setting_dst_and_missing_zone_warning() {
   let mut plugin = SendTimestamps;
   let mut host = TzMockHost::fixed(Some(3 * 3600));
   host.inner.set_bool("replaceMessageContents", false);

   let mut cx_host = host.inner.clone();
   let mut cx = Cx::new(&mut cx_host);
   let mut call_host = TzMockHost::fixed(Some(3 * 3600));
   plugin.enable_with_host(&mut cx, &mut call_host).unwrap();
   assert!(call_host.inner.logs.is_empty());

   let msg_json = json!({ "content": "See you at `14:30`", "nonce": "77" }).to_string();
   let disabled = SendTimestampsSettings {
      replace_message_contents: false,
   };
   assert_eq!(
      plugin.on_outgoing_message_with_host(&disabled, &msg_json, &mut call_host),
      Verdict::Pass
   );

   let enabled = SendTimestampsSettings {
      replace_message_contents: true,
   };
   let Verdict::Modified(out_json) =
      plugin.on_outgoing_message_with_host(&enabled, &msg_json, &mut call_host)
   else {
      panic!("expected modified verdict");
   };
   let decoded: Value = serde_json::from_str(&out_json).unwrap();
   assert_eq!(decoded["nonce"], "77");
   assert_eq!(
      decoded["content"],
      format!("See you at <t:{}:t>", msk(0, 14, 30))
   );

   assert_eq!(
      plugin.on_edit_message_with_host(&enabled, "score 2:1 at 12:30", &mut call_host),
      Verdict::Pass
   );
   assert_eq!(
      plugin.on_edit_message_with_host(&enabled, "`9:00`", &mut call_host),
      Verdict::Modified(format!("<t:{}:t>", msk(1, 9, 0)))
   );

   // DST transition through HostApiV2::local_utc_offset_at.
   let mut berlin_host = TzMockHost::berlin(days_from_civil(2026, 10, 24) * DAY + 18 * 3600);
   assert_eq!(
      plugin.on_edit_message_with_host(&enabled, "`9:00`", &mut berlin_host),
      Verdict::Modified(format!(
         "<t:{}:t>",
         days_from_civil(2026, 10, 25) * DAY + 8 * 3600
      ))
   );

   // Unknown timezone logs a warning on enable and leaves local times
   // untouched.
   let mut unknown_host = TzMockHost::fixed(None);
   let mut cx_unknown_host = MockHost::for_plugin::<SendTimestamps>();
   let mut cx_unknown = Cx::new(&mut cx_unknown_host);
   plugin
      .enable_with_host(&mut cx_unknown, &mut unknown_host)
      .unwrap();
   assert!(
      unknown_host
         .inner
         .logs
         .iter()
         .any(|(lvl, msg)| *lvl == LogLevel::Warn && msg.contains("local time zone unknown"))
   );
   assert_eq!(
      plugin.on_edit_message_with_host(&enabled, "`12:30`", &mut unknown_host),
      Verdict::Pass
   );

   let cached = CachedPluginV2::enable(SendTimestamps, &mut call_host).unwrap();
   cached.disable(&mut call_host);
   assert!(call_host.inner.css.is_none());
}

#[test]
fn fast_path_angle_flood_and_missing_today_offset_are_safe() {
   let mut plugin = SendTimestamps;
   let mut host = TzMockHost::fixed(Some(3 * 3600));
   let enabled = SendTimestampsSettings {
      replace_message_contents: true,
   };
   let before = host.unix_ms_calls;
   let plain = json!({ "content": "plain message without shortcuts" }).to_string();
   assert_eq!(
      plugin.on_outgoing_message_with_host(&enabled, &plain, &mut host),
      Verdict::Pass
   );
   assert_eq!(
      plugin.on_edit_message_with_host(&enabled, "plain edit", &mut host),
      Verdict::Pass
   );
   assert_eq!(host.unix_ms_calls, before);

   assert_eq!(rewrite(&"<".repeat(5_000)), None);
   assert_eq!(rewrite(&"<t:".repeat(2_000)), None);

   // Return None for `now`, Some(0) for 1970 wall clock to prove missing
   // `today` stays untouched.
   struct EpochOnlyZone;
   impl OffsetProvider for EpochOnlyZone {
      fn utc_offset_at(&mut self, unix_secs: i64) -> Option<i32> {
         (unix_secs < DAY * 2).then_some(0)
      }
   }
   assert_eq!(
      rewrite_timestamps_at("/ts 12:30", now(), Some(&mut EpochOnlyZone)),
      None
   );
}

#[test]
fn chat_bar_button_opens_the_picker() {
   use phencord_sdk::{
      UiElement,
      UiLeafElement,
      UiOp,
   };

   let UiOp::InsertElement(insert) = crate::chat_bar_button() else {
      panic!("no button");
   };
   let UiElement::Row(row) = insert.element else {
      panic!("no row");
   };
   assert_eq!(insert.index, 0);
   assert!(matches!(&row.children[..], [UiLeafElement::IconButton(b)]
      if b.action_id == "sendTimestamps.open"
         && b.icon_name == "Calendar"
         && b.tooltip.as_deref() == Some("Insert Timestamp")));
}
