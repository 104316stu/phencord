//! WASM `@0.3.0` port of `BetterUploadButton` (`betterUploadButton`).
//!
//! Attaches capture-phase mouse listeners on the `+` button of the message box
//! (not on `"channel-attach"`, the menu it opens). On left-click, returns
//! `stop_propagation: true` so the owner-gated host bridge runs Discord's
//! `nav::UploadFile` action (or falls back to letting the native click
//! propagate if native dispatch is unavailable). Hold Shift/Ctrl/Alt/Meta while
//! left-clicking to pass through to Discord's native attach popover
//! (`channel_attach_open_rva`'s ABI is not yet wired).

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

/// The `+` button in the message box, as the bridge of the host knows it. That
/// was also its name in Discord up to `2.0.101686`.
pub const ANCHOR_COMPOSER_ATTACH: &str = "composer-attach";
/// Its name in Discord now, short enough to be used elsewhere too.
pub const ATTACH: &str = "attach";
/// What the button stands in.
pub const MESSAGE_BOX: &str = "composer-scroller";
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
    description = "Opens the file picker when you click the plus button. Shift-click opens the menu.",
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

   fn attach_targets() -> [UiTarget; 2] {
      [ANCHOR_COMPOSER_ATTACH, ATTACH]
         .map(|name| UiTarget::Leaf(UiLeafTarget::IdOrAutomation(name.to_owned())))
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
      cx.ui_tap().set_ui_targets(&Self::attach_targets())?;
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
      let in_message_box = || {
         let mut around = node.ancestors.iter().filter_map(|a| a.id_name.as_deref());
         around.any(|name| name == MESSAGE_BOX)
      };
      if !self.enabled || !(node.matched_target_idx == 0 || in_message_box()) {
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
