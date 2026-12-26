//! WASM v0.2 port of `SendTimestamps` (`sendTimestamps`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod offset;
mod parser;

pub use offset::{
   ClosureOffsetProvider,
   FixedOffset,
   HostOffsetProvider,
   OffsetProvider,
};
pub use parser::rewrite_timestamps_at;
use phencord_sdk::{
   Cx,
   CxV2,
   HostApiV2,
   LogLevel,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   UiBoxSpec,
   UiColor,
   UiElement,
   UiIconButtonSpec,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
};
use serde_json::Value;

const SEND_TIMESTAMPS_CSS: &str = ".vc-st-modal { padding: 12px; border-radius: 8px; }\n\
     [class*=\"timestamp\"][data-phencord-ts=\"true\"] { font-variant-numeric: tabular-nums; }";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct SendTimestampsSettings {
   #[setting(
      key = "replaceMessageContents",
      label = "Replace Message Contents",
      description = "Turn times in backticks or after /ts into timestamps. The plugin does nothing when this is off.",
      default = true
   )]
   pub replace_message_contents: bool,
}

#[phencord_sdk::plugin_v2(
    id = "sendTimestamps",
    name = "SendTimestamps",
    description = "Turns a time you type into one that everyone sees in their own time zone. Type it in backticks or after /ts.",
    authors = ["aerosstube"],
    tags = ["Chat", "Commands"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, EditMessage, Time, DynamicTheme, UiSurface],
    needs_v2 = [LocalTimezone, UiTapLayout],
    hooks = [OutgoingMessage, EditMessage, UiLayout, UiAction],
)]
#[derive(Debug, Default)]
pub struct SendTimestamps;

/// The button in the chat bar. Phencord opens the timestamp picker on a click.
fn chat_bar_button() -> UiOp {
   UiOp::InsertElement(UiInsert {
      index:   0,
      // As wide as Discord's own buttons.
      element: UiElement::Row(UiBoxSpec {
         gap_px:     None,
         padding_px: Some(2.0),
         children:   vec![UiLeafElement::IconButton(UiIconButtonSpec {
            action_id:    "sendTimestamps.open".to_owned(),
            icon_name:    "Calendar".to_owned(),
            tooltip:      Some("Insert Timestamp".to_owned()),
            target_id:    None,
            payload_json: None,
            color:        Some(UiColor::SemanticToken("icon-default".to_owned())),
            active:       false,
         })],
      }),
   })
}

impl SendTimestamps {
   fn probe_zone(&self, host: &mut dyn HostApiV2) {
      let now_unix = host
         .unix_ms()
         .map(|ms| (ms / 1000).min(i64::MAX as u64) as i64)
         .unwrap_or(0);
      let available = host.local_utc_offset_at(now_unix).ok().flatten().is_some();
      if !available {
         host.log(
            LogLevel::Warn,
            "[sendTimestamps] local time zone unknown, times are left as typed",
         );
      }
   }

   pub fn enable_with_host(
      &mut self,
      cx: &mut Cx<'_, SendTimestampsSettings>,
      host: &mut dyn HostApiV2,
   ) -> Result<(), PluginError> {
      self.probe_zone(host);
      cx.ui().set_css(SEND_TIMESTAMPS_CSS)?;
      Ok(())
   }

   pub fn on_setting_changed_with_host(
      &mut self,
      cx: &mut Cx<'_, SendTimestampsSettings>,
      host: &mut dyn HostApiV2,
   ) {
      self.probe_zone(host);
      let _ = cx.ui().set_css(SEND_TIMESTAMPS_CSS);
   }

   pub fn on_outgoing_message_with_host(
      &mut self,
      settings: &SendTimestampsSettings,
      payload_json: &str,
      host: &mut dyn HostApiV2,
   ) -> Verdict {
      if !settings.replace_message_contents {
         return Verdict::Pass;
      }
      if !payload_json.contains('`') && !payload_json.contains("/ts ") {
         return Verdict::Pass;
      }
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(content) = msg.get("content").and_then(Value::as_str) else {
         return Verdict::Pass;
      };
      if !content.contains('`') && !content.contains("/ts ") {
         return Verdict::Pass;
      }
      let now_unix = host
         .unix_ms()
         .map(|ms| (ms / 1000).min(i64::MAX as u64) as i64)
         .unwrap_or(0);
      let mut provider = HostOffsetProvider::new(host);
      let Some(updated) = rewrite_timestamps_at(content, now_unix, Some(&mut provider)) else {
         return Verdict::Pass;
      };
      if updated == content {
         return Verdict::Pass;
      }
      if let Some(obj) = msg.as_object_mut() {
         obj.insert("content".to_owned(), Value::String(updated));
         if let Ok(encoded) = serde_json::to_string(&msg) {
            return Verdict::Modified(encoded);
         }
      }
      Verdict::Pass
   }

   pub fn on_edit_message_with_host(
      &mut self,
      settings: &SendTimestampsSettings,
      content: &str,
      host: &mut dyn HostApiV2,
   ) -> Verdict {
      if !settings.replace_message_contents {
         return Verdict::Pass;
      }
      if !content.contains('`') && !content.contains("/ts ") {
         return Verdict::Pass;
      }
      let now_unix = host
         .unix_ms()
         .map(|ms| (ms / 1000).min(i64::MAX as u64) as i64)
         .unwrap_or(0);
      let mut provider = HostOffsetProvider::new(host);
      match rewrite_timestamps_at(content, now_unix, Some(&mut provider)) {
         Some(updated) if updated != content => Verdict::Modified(updated),
         _ => Verdict::Pass,
      }
   }
}

impl Plugin for SendTimestamps {
   type Settings = SendTimestampsSettings;

   fn manifest() -> PluginManifest {
      SendTimestamps::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui().set_css(SEND_TIMESTAMPS_CSS)?;
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      let _ = cx.ui().clear_css();
      let _ = cx.ui().clear_semantic_tokens();
   }
}

impl PluginV2 for SendTimestamps {
   fn manifest_v2() -> PluginManifestV2 {
      SendTimestamps::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      let now_unix = cx
         .time()
         .unix_ms()
         .map(|ms| (ms / 1000).min(i64::MAX as u64) as i64)
         .unwrap_or(0);
      if cx
         .system()
         .local_utc_offset_at(now_unix)
         .ok()
         .flatten()
         .is_none()
      {
         cx.log()
            .warn("[sendTimestamps] local time zone unknown, times are left as typed");
      }
      cx.ui().set_css(SEND_TIMESTAMPS_CSS)?;
      // The shortcuts work without the button.
      // The row of buttons has no name of its own.
      let row = UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Id("emoji-tooltip".to_owned()),
         depth: 1,
      });
      if cx.ui_tap().set_ui_targets(&[row]).is_err() {
         cx.log().warn("[sendTimestamps] no button in the chat bar");
      }
      let _ = cx.ui().request_refresh();
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui().clear_css();
      let _ = cx.ui().clear_semantic_tokens();
      let _ = cx.ui().request_refresh();
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, _node: &UiNodeSnapshot) -> Vec<UiOp> {
      vec![chat_bar_button()]
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      let now_unix = cx
         .time()
         .unix_ms()
         .map(|ms| (ms / 1000).min(i64::MAX as u64) as i64)
         .unwrap_or(0);
      if cx
         .system()
         .local_utc_offset_at(now_unix)
         .ok()
         .flatten()
         .is_none()
      {
         cx.log()
            .warn("[sendTimestamps] local time zone unknown, times are left as typed");
      }
      let _ = cx.ui().set_css(SEND_TIMESTAMPS_CSS);
   }

   fn on_outgoing_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !cx.settings().replace_message_contents {
         return Verdict::Pass;
      }
      if !payload_json.contains('`') && !payload_json.contains("/ts ") {
         return Verdict::Pass;
      }
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(content) = msg.get("content").and_then(Value::as_str) else {
         return Verdict::Pass;
      };
      if !content.contains('`') && !content.contains("/ts ") {
         return Verdict::Pass;
      }
      let now_unix = cx
         .time()
         .unix_ms()
         .map(|ms| (ms / 1000).min(i64::MAX as u64) as i64)
         .unwrap_or(0);
      let mut provider =
         ClosureOffsetProvider(|ts| cx.system().local_utc_offset_at(ts).ok().flatten());
      let Some(updated) = rewrite_timestamps_at(content, now_unix, Some(&mut provider)) else {
         return Verdict::Pass;
      };
      if updated == content {
         return Verdict::Pass;
      }
      if let Some(obj) = msg.as_object_mut() {
         obj.insert("content".to_owned(), Value::String(updated));
         if let Ok(encoded) = serde_json::to_string(&msg) {
            return Verdict::Modified(encoded);
         }
      }
      Verdict::Pass
   }

   fn on_edit_message_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, content: &str) -> Verdict {
      if !cx.settings().replace_message_contents {
         return Verdict::Pass;
      }
      if !content.contains('`') && !content.contains("/ts ") {
         return Verdict::Pass;
      }
      let now_unix = cx
         .time()
         .unix_ms()
         .map(|ms| (ms / 1000).min(i64::MAX as u64) as i64)
         .unwrap_or(0);
      let mut provider =
         ClosureOffsetProvider(|ts| cx.system().local_utc_offset_at(ts).ok().flatten());
      match rewrite_timestamps_at(content, now_unix, Some(&mut provider)) {
         Some(updated) if updated != content => Verdict::Modified(updated),
         _ => Verdict::Pass,
      }
   }
}

#[cfg(test)] mod tests;
