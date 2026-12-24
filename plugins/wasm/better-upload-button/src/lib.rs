//! WASM `@0.3.0` port of `BetterUploadButton` (`betterUploadButton`).
//!
//! Attaches capture-phase mouse listeners on Discord Phoenix's verified
//! `"composer-attach"` `+` button anchor (not the `"channel-attach"` popup
//! menu ID). On left-click, returns `stop_propagation: true` so the owner-gated
//! host bridge dispatches the zero-sized `nav::UploadFile` action (or falls
//! back to letting the native click propagate if native dispatch is
//! unavailable). Hold Shift/Ctrl/Alt/Meta while left-clicking to pass through
//! to Discord's native attach popover (`channel_attach_open_rva`'s ABI is not
//! yet wired).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   DispatchPhase,
   MouseButton,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   UiLeafTarget,
   UiMouseBinding,
   UiMouseEvent,
   UiMouseVerdict,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
};

/// Verified Discord Phoenix composer `+` attach button anchor (`2.0.101686`).
/// Note: `"channel-attach"` is the popup menu ID, not the button.
pub const ANCHOR_COMPOSER_ATTACH: &str = "composer-attach";
/// Mouse action ID for left-click upload trigger (matched by host bridge).
pub const ACTION_UPLOAD_LEFT: &str = "better-upload-button-upload";
/// Mouse action ID for right-click attach menu trigger.
pub const ACTION_MENU_RIGHT: &str = "better-upload-button-menu";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachTrigger {
   LeftUpload,
   RightMenu,
}

#[phencord_sdk::plugin_v2(
    id = "betterUploadButton",
    name = "BetterUploadButton",
    description = "Upload with a single click (hold Shift/Ctrl/Alt/Meta for attach menu)",
    authors = ["aerosstube"],
    tags = ["Utility", "Shortcuts"],
    default_enabled = false,
    requires_restart = false,
    deps = [],
    needs = [],
    needs_v2 = [UiTapLayout, UiTapMouse],
    hooks = [UiLayout, UiMouse],
)]
#[derive(Debug, Default)]
pub struct BetterUploadButton {
   enabled:       bool,
   last_trigger:  Option<AttachTrigger>,
   trigger_count: u64,
}

impl BetterUploadButton {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }

   pub fn last_trigger(&self) -> Option<AttachTrigger> {
      self.last_trigger
   }

   pub fn trigger_count(&self) -> u64 {
      self.trigger_count
   }

   fn attach_target() -> UiTarget {
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
         ANCHOR_COMPOSER_ATTACH.to_owned(),
      ))
   }

   fn mouse_binding(action_id: &str, button: MouseButton) -> UiMouseBinding {
      UiMouseBinding {
         action_id: action_id.to_owned(),
         button,
         phase: DispatchPhase::Capture,
         target_id: Some(ANCHOR_COMPOSER_ATTACH.to_owned()),
         payload_json: None,
      }
   }
}

impl Plugin for BetterUploadButton {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      BetterUploadButton::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for BetterUploadButton {
   fn manifest_v2() -> PluginManifestV2 {
      BetterUploadButton::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui_tap().set_ui_targets(&[Self::attach_target()])?;
      self.enabled = true;
      self.last_trigger = None;
      self.trigger_count = 0;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.last_trigger = None;
      self.trigger_count = 0;
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || node.matched_target_idx != 0 {
         return Vec::new();
      }
      vec![
         UiOp::AttachMouseDown(Self::mouse_binding(ACTION_UPLOAD_LEFT, MouseButton::Left)),
         UiOp::AttachMouseDown(Self::mouse_binding(ACTION_MENU_RIGHT, MouseButton::Right)),
      ]
   }

   fn on_ui_mouse_action(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      ev: &UiMouseEvent,
   ) -> UiMouseVerdict {
      if !self.enabled
         || ev.phase != DispatchPhase::Capture
         || ev.target_id.as_deref() != Some(ANCHOR_COMPOSER_ATTACH)
      {
         return UiMouseVerdict::default();
      }
      match (ev.action_id.as_str(), ev.button) {
         (ACTION_UPLOAD_LEFT, MouseButton::Left) => {
            if ev.shift || ev.ctrl || ev.alt || ev.meta {
               return UiMouseVerdict {
                  stop_propagation: false,
               };
            }
            self.last_trigger = Some(AttachTrigger::LeftUpload);
            self.trigger_count = self.trigger_count.saturating_add(1);
            // Signal the owner-gated host bridge to dispatch
            // `nav::UploadFile`; the host overrides back to `false` if native
            // dispatch is unavailable.
            UiMouseVerdict {
               stop_propagation: true,
            }
         },
         (ACTION_MENU_RIGHT, MouseButton::Right) => {
            self.last_trigger = Some(AttachTrigger::RightMenu);
            self.trigger_count = self.trigger_count.saturating_add(1);
            UiMouseVerdict {
               stop_propagation: false,
            }
         },
         _ => UiMouseVerdict::default(),
      }
   }
}

#[cfg(test)] mod tests;
