//! WASM `@0.2.0` port of `SilentMessageToggle` (`silentMessageToggle`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   Settings,
   UiActionEvent,
   UiAncestorInfo,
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

pub const ACTION_TOGGLE_SILENT: &str = "toggle_silent";
/// The flag of a message that reaches people without a notification. Discord
/// sets it itself when somebody types `@silent` in front of a message.
pub const SUPPRESS_NOTIFICATIONS: u64 = 1 << 12;
const MAX_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct SilentMessageToggleSettings {
   #[setting(
      key = "persistState",
      label = "Persist State",
      description = "Keep sending silently after you open another channel",
      default = false
   )]
   pub persist_state: bool,
   #[setting(
      key = "autoDisable",
      label = "Auto Disable",
      description = "Go back to normal messages after one silent message",
      default = true
   )]
   pub auto_disable:  bool,
}

/// The row with the gift, GIF and emoji buttons in the message box.
pub fn silent_toggle_targets() -> Vec<UiTarget> {
   vec![UiTarget::ParentOf(ParentTarget {
      child: UiLeafTarget::Id("emoji-tooltip".to_owned()),
      depth: 1,
   })]
}

/// Builds the composer toggle button using `BellSlash` when silent and `Bell`
/// when inactive.
pub fn silent_toggle_button(silent: bool) -> UiElement {
   let (icon_name, tooltip, color) = if silent {
      (
         "BellSlash",
         "Disable Silent Message",
         UiColor::SemanticToken("error".to_owned()),
      )
   } else {
      (
         "Bell",
         "Send Silent Message",
         UiColor::SemanticToken("muted".to_owned()),
      )
   };
   UiElement::Leaf(UiLeafElement::IconButton(UiIconButtonSpec {
      action_id:    ACTION_TOGGLE_SILENT.to_owned(),
      icon_name:    icon_name.to_owned(),
      tooltip:      Some(tooltip.to_owned()),
      target_id:    None,
      payload_json: None,
      color:        Some(color),
      active:       silent,
   }))
}

fn hash_label(label: &str) -> u64 {
   let mut h: u64 = 0xCBF2_9CE4_8422_2325;
   for b in label.bytes() {
      h ^= u64::from(b);
      h = h.wrapping_mul(0x0100_0000_01B3);
   }
   h.max(1)
}

fn find_chat_pane_key(ancestors: &[UiAncestorInfo]) -> u64 {
   for anc in ancestors {
      if anc.id_name.as_deref() == Some("chat-pane")
         || anc.automation_id.as_deref() == Some("chat-pane")
      {
         if let Some(label) = anc.label.as_deref().filter(|s| !s.is_empty()) {
            return hash_label(label);
         }
         if let Some(num) = anc.id_number.filter(|&n| n != 0) {
            return num;
         }
      }
   }
   0
}

#[phencord_sdk::plugin_v2(
    id = "silentMessageToggle",
    name = "SilentMessageToggle",
    description = "Puts a bell button by the message box for sending without a notification",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, UiSurface],
    needs_v2 = [UiTapLayout],
    hooks = [OutgoingMessage, UiLayout, UiAction],
)]
#[derive(Debug, Default)]
pub struct SilentMessageToggle {
   enabled:       bool,
   silent:        bool,
   last_pane_key: u64,
}

impl SilentMessageToggle {
   pub fn is_silent(&self) -> bool {
      self.silent
   }

   pub fn apply_enable(
      &mut self,
      cx: &mut CxV2<'_, SilentMessageToggleSettings>,
   ) -> Result<(), PluginError> {
      self.enabled = true;
      self.silent = false;
      self.last_pane_key = 0;
      cx.ui_tap().set_ui_targets(&silent_toggle_targets())?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, SilentMessageToggleSettings>) {
      self.enabled = false;
      self.silent = false;
      self.last_pane_key = 0;
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }
}

impl Plugin for SilentMessageToggle {
   type Settings = SilentMessageToggleSettings;

   fn manifest() -> PluginManifest {
      SilentMessageToggle::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for SilentMessageToggle {
   fn manifest_v2() -> PluginManifestV2 {
      SilentMessageToggle::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      // Where one may not write, Discord leaves the row empty.
      if !self.enabled || node.matched_target_idx != 0 || node.child_count == 0 {
         return Vec::new();
      }
      let pane_key = find_chat_pane_key(&node.ancestors);
      if pane_key != 0 {
         if self.last_pane_key != 0
            && self.last_pane_key != pane_key
            && self.silent
            && !cx.settings().persist_state
         {
            self.silent = false;
         }
         self.last_pane_key = pane_key;
      }
      vec![UiOp::InsertElement(UiInsert {
         index:   0,
         element: silent_toggle_button(self.silent),
      })]
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled || action.action_id != ACTION_TOGGLE_SILENT {
         return;
      }
      self.silent = !self.silent;
      let _ = cx.ui().request_refresh();
   }

   fn on_outgoing_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled || !self.silent || payload_json.len() > MAX_PAYLOAD_BYTES {
         return Verdict::Pass;
      }
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(message) = msg
         .as_object_mut()
         .filter(|m| m.get("content").is_some_and(Value::is_string))
      else {
         return Verdict::Pass;
      };
      let flags = message.get("flags").and_then(Value::as_u64).unwrap_or(0);
      let verdict = if flags & SUPPRESS_NOTIFICATIONS != 0 {
         Verdict::Pass
      } else {
         message.insert("flags".to_owned(), (flags | SUPPRESS_NOTIFICATIONS).into());
         let Ok(encoded) = serde_json::to_string(&msg) else {
            return Verdict::Pass;
         };
         Verdict::Modified(encoded)
      };
      if cx.settings().auto_disable {
         self.silent = false;
         let _ = cx.ui().request_refresh();
      }
      verdict
   }
}

#[cfg(test)] mod tests;
