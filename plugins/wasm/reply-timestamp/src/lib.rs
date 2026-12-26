//! WASM `@0.2.0` port of `ReplyTimestamp` (`replyTimestamp`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
pub mod snowflake;

use cache::{
   FormatCache,
   MessagePayload,
   ReplyTimestampCache,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   NoSettings,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   UiAncestorInfo,
   UiColor,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
   Verdict,
};
pub use snowflake::{
   Clock,
   DISCORD_EPOCH_MS,
   civil_from_days,
   decode_snowflake_ms,
   decode_snowflake_u64_ms,
   format_reply_timestamp,
   parse_snowflake_u64,
};

/// The line above a reply that quotes the original, by the bent line at its
/// start.
pub fn reply_targets() -> Vec<UiTarget> {
   vec![UiTarget::ParentOf(ParentTarget {
      child: UiLeafTarget::IdOrAutomation("reply-glyph".to_owned()),
      depth: 1,
   })]
}

/// The row of the message `node` belongs to. Its number is the id of the
/// message, its label ends with the time.
fn row_around(node: &UiNodeSnapshot) -> Option<&UiAncestorInfo> {
   node
      .ancestors
      .iter()
      .find(|a| a.id_name.as_deref() == Some("msg"))
}

#[phencord_sdk::plugin_v2(
    id = "replyTimestamp",
    name = "ReplyTimestamp",
    description = "Shows above a reply when the original message was written",
    authors = ["aerosstube"],
    tags = ["Chat", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, Time],
    needs_v2 = [UiTapLayout, LocalTimezone],
    gateway_events = ["MESSAGE_DELETE"],
    hooks = [GatewayEvent, IncomingMessage, UiLayout],
)]
#[derive(Debug, Default)]
pub struct ReplyTimestamp {
   enabled:      bool,
   clock:        Clock,
   cache:        ReplyTimestampCache,
   format_cache: FormatCache,
}

impl ReplyTimestamp {
   pub fn reply_ref_count(&self) -> usize {
      self.cache.reply_ref_count()
   }

   pub fn timestamp_count(&self) -> usize {
      self.cache.timestamp_count()
   }

   pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
      self.enabled = true;
      cx.ui_tap().set_ui_targets(&reply_targets())?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
      self.enabled = false;
      self.cache.clear();
      self.format_cache.clear();
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn format_for_cx(&mut self, cx: &mut CxV2<'_, NoSettings>, target_ms: u64) -> (String, String) {
      let clock = self.clock;
      let Ok(now_ms) = cx.time().unix_ms() else {
         return format_reply_timestamp(target_ms, target_ms, clock, |unix_secs| {
            cx.system().local_utc_offset_at(unix_secs).ok().flatten()
         });
      };
      let target_secs = target_ms / 1_000;
      let now_secs = (now_ms / 1_000).min(i64::MAX as u64) as i64;
      let now_minute = now_ms / 60_000;
      if let Some(hit) = self.format_cache.get(target_secs, now_minute) {
         return hit;
      }
      let cached_now = self.format_cache.cached_now_offset(now_minute);
      let mut fetched_now: Option<Option<i32>> = None;
      let (short, tooltip) = format_reply_timestamp(target_ms, now_ms, clock, |unix_secs| {
         if unix_secs == now_secs {
            if let Some(off) = cached_now {
               return off;
            }
            let off = cx.system().local_utc_offset_at(unix_secs).ok().flatten();
            fetched_now = Some(off);
            return off;
         }
         cx.system().local_utc_offset_at(unix_secs).ok().flatten()
      });
      if let Some(off) = fetched_now {
         self.format_cache.set_now_offset(now_minute, off);
      }
      self
         .format_cache
         .insert(target_secs, now_minute, short.clone(), tooltip.clone());
      (short, tooltip)
   }
}

impl Plugin for ReplyTimestamp {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      ReplyTimestamp::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ReplyTimestamp {
   fn manifest_v2() -> PluginManifestV2 {
      ReplyTimestamp::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled || event.name != "MESSAGE_DELETE" {
         return;
      }
      let deleted = serde_json::from_str::<MessagePayload>(&event.payload_json).ok();
      if let Some(id) = deleted.and_then(|msg| parse_snowflake_u64(msg.id.as_deref()?)) {
         self.cache.remove_message(id);
      }
   }

   fn on_incoming_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if self.enabled {
         if let Ok(msg) = serde_json::from_str::<MessagePayload>(payload_json) {
            self.cache.ingest_message(&msg);
         }
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let Some(row) = row_around(node) else {
         return Vec::new();
      };
      let Some((_, target_ms)) = row
         .id_number
         .and_then(|id| self.cache.resolve_reply_timestamp(id))
      else {
         return Vec::new();
      };
      if let Some(clock) = row.label.as_deref().and_then(Clock::at_end_of) {
         if self.clock != clock {
            self.clock = clock;
            self.format_cache.clear();
         }
      }
      let (short, tooltip) = self.format_for_cx(cx, target_ms);
      vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
         UiTextSpec {
            text:         format!(" {short}"),
            color:        Some(UiColor::SemanticToken("muted".to_owned())),
            font_size_px: Some(11.0),
            bold:         false,
            tooltip:      Some(tooltip),
         },
      )))]
   }
}

#[cfg(test)] mod tests;
