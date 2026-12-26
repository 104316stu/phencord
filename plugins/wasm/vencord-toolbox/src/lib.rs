//! WASM `@0.3.0` port of `VencordToolbox` (`vencordToolbox`).
//!
//! A wrench in the bar above the chat, between the member list and the search
//! box. A click on it shows one button for each shortcut. The host does what
//! they ask for (`wasm_bridge/toolbox.rs`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   UiActionEvent,
   UiElement,
   UiIconButtonSpec,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
};

/// Shows and hides the shortcuts. Every other action belongs to the host.
pub const ACTION_TOGGLE_TOOLBOX: &str = "toggle_toolbox";
pub const ACTION_OPEN_PLUGINS: &str = "open_plugins";
pub const ACTION_OPEN_SETTINGS: &str = "open_settings";
pub const ACTION_RELOAD_ASSETS: &str = "reload_assets";
pub const ACTION_COPY_DIAGNOSTICS: &str = "copy_diagnostics";

const TARGET_HEADER: u16 = 0;

/// The shortcuts from left to right, with icon and tooltip.
const SHORTCUTS: [(&str, &str, &str); 4] = [
   (ACTION_OPEN_PLUGINS, "PuzzlePiece", "Plugins"),
   (ACTION_OPEN_SETTINGS, "Settings", "Phencord Settings"),
   (
      ACTION_RELOAD_ASSETS,
      "Refresh",
      "Reload Settings and Themes",
   ),
   (ACTION_COPY_DIAGNOSTICS, "Copy", "Copy Debug Info"),
];

/// Settings for `VencordToolbox`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct VencordToolboxSettings {
   #[setting(
      key = "showPluginMenu",
      label = "Show Plugin Menu",
      description = "Show a button for the Plugins page among the shortcuts",
      default = true,
      requires_restart = false
   )]
   pub show_plugin_menu: bool,
}

/// The bar above the chat, and the settings button that the host clicks to open
/// Phencord's pages. The buttons in the bar are grouped differently on servers
/// and in direct messages, the bar itself is always one.
pub fn toolbox_targets() -> Vec<UiTarget> {
   ["channel-header", "user-panel-settings"]
      .map(|name| UiTarget::Leaf(UiLeafTarget::IdOrAutomation(name.to_owned())))
      .to_vec()
}

fn button(action_id: &str, icon: &str, tooltip: &str, active: bool) -> UiElement {
   UiElement::Leaf(UiLeafElement::IconButton(UiIconButtonSpec {
      action_id: action_id.to_owned(),
      icon_name: icon.to_owned(),
      tooltip: Some(tooltip.to_owned()),
      target_id: None,
      payload_json: None,
      color: None,
      active,
   }))
}

#[phencord_sdk::plugin_v2(
    id = "vencordToolbox",
    name = "VencordToolbox",
    description = "Adds a wrench above the chat with shortcuts that open Phencord's settings and plugins, reload settings and themes and copy the debug info",
    authors = ["aerosstube"],
    tags = ["Utility", "Developers"],
    default_enabled = false,
    requires_restart = false,
    needs = [UiSurface],
    needs_v2 = [UiTapLayout],
    hooks = [UiLayout, UiAction],
)]
#[derive(Debug, Default)]
pub struct VencordToolbox {
   enabled: bool,
   open:    bool,
}

impl Plugin for VencordToolbox {
   type Settings = VencordToolboxSettings;

   fn manifest() -> PluginManifest {
      VencordToolbox::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for VencordToolbox {
   fn manifest_v2() -> PluginManifestV2 {
      VencordToolbox::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui_tap().set_ui_targets(&toolbox_targets())?;
      self.enabled = true;
      self.open = false;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.open = false;
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if self.enabled {
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || node.matched_target_idx != TARGET_HEADER {
         return Vec::new();
      }
      let show_plugins = cx.settings().show_plugin_menu;
      let shortcuts = SHORTCUTS
         .iter()
         .filter(|(action, ..)| self.open && (show_plugins || *action != ACTION_OPEN_PLUGINS))
         .map(|(action, icon, tooltip)| button(action, icon, tooltip, false));
      let wrench = button(
         ACTION_TOGGLE_TOOLBOX,
         "Wrench",
         "Phencord Toolbox",
         self.open,
      );
      shortcuts.chain([wrench]).map(UiOp::PushElement).collect()
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if self.enabled && action.action_id == ACTION_TOGGLE_TOOLBOX {
         self.open = !self.open;
         let _ = cx.ui().request_refresh();
      }
   }
}

#[cfg(test)] mod tests;
