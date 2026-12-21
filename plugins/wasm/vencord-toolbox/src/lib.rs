//! WASM `@0.3.0` port of `VencordToolbox` (`vencordToolbox`).
//!
//! Injects a native `Wrench` `IconButton` into Discord Phoenix's verified
//! channel header toolbar anchor (`tb-pins-host`) and routes clicks through
//! `on_ui_action_v2` (`Grant::UiSurface` + `ImplementedHooks::UI_ACTION`).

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
   ToastKind,
   UiActionEvent,
   UiElement,
   UiIconButtonSpec,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
};
use serde::Serialize;

pub const PANEL_ID: &str = "vencordToolbox";
pub const ANCHOR_CHANNEL_HEADER_PINS_HOST: &str = "tb-pins-host";
pub const TOOLBOX_ICON: &str = "Wrench";
pub const TOOLBOX_TOOLTIP_PLUGINS: &str = "Phencord Toolbox - Plugins";
pub const TOOLBOX_TOOLTIP_SETTINGS: &str = "Phencord Toolbox - Settings";
pub const MAX_TOOLTIP_BYTES: usize = 256;

pub const ACTION_OPEN_TOOLBOX: &str = "open_toolbox";
pub const ACTION_OPEN_PLUGINS: &str = "open_plugins";
pub const ACTION_OPEN_SETTINGS: &str = "open_settings";
pub const ACTION_RELOAD_ASSETS: &str = "reload_assets";
pub const ACTION_COPY_DIAGNOSTICS: &str = "copy_diagnostics";

const TARGET_PINS_HOST: u16 = 0;

/// Settings for `VencordToolbox`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct VencordToolboxSettings {
   #[setting(
      key = "showPluginMenu",
      label = "Show Plugin Menu",
      description = "Open the Plugins tab instead of Phencord Settings and include it in toolbox actions",
      default = true,
      requires_restart = false
   )]
   pub show_plugin_menu: bool,
}

#[derive(Serialize)]
struct ToolboxActionItem {
   id:    &'static str,
   label: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolboxPanelSnapshot {
   anchor:           &'static str,
   show_plugin_menu: bool,
   active_section:   &'static str,
   last_action:      Option<&'static str>,
   quick_actions:    Vec<ToolboxActionItem>,
}

/// Clamps a tooltip string to `<= 256` UTF-8 bytes on a char boundary.
pub fn clamp_tooltip(raw: &str) -> String {
   if raw.len() <= MAX_TOOLTIP_BYTES {
      return raw.to_owned();
   }
   let mut end = MAX_TOOLTIP_BYTES;
   while end > 0 && !raw.is_char_boundary(end) {
      end -= 1;
   }
   raw[..end].to_owned()
}

/// Verified channel header toolbar host anchor (`tb-pins-host`).
pub fn toolbox_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
      ANCHOR_CHANNEL_HEADER_PINS_HOST.to_owned(),
   ))]
}

fn button_tooltip(show_plugin_menu: bool) -> &'static str {
   if show_plugin_menu {
      TOOLBOX_TOOLTIP_PLUGINS
   } else {
      TOOLBOX_TOOLTIP_SETTINGS
   }
}

#[phencord_sdk::plugin_v2(
    id = "vencordToolbox",
    name = "VencordToolbox",
    description = "Adds a button to the channel header toolbar with Phencord quick actions",
    authors = ["aerosstube"],
    tags = ["Utility", "Developers"],
    default_enabled = false,
    requires_restart = false,
    needs = [Notifications, UiSurface],
    needs_v2 = [UiTapLayout, SettingsPanelSnapshot, ClipboardWrite],
    hooks = [UiLayout, UiAction],
)]
#[derive(Debug, Default)]
pub struct VencordToolbox {
   enabled:        bool,
   active_section: &'static str,
   last_action:    Option<&'static str>,
}

impl VencordToolbox {
   pub fn active_section(&self) -> &'static str {
      self.active_section
   }

   pub fn last_action(&self) -> Option<&'static str> {
      self.last_action
   }

   fn build_snapshot_json(&self, show_plugin_menu: bool) -> Option<String> {
      let mut quick_actions = Vec::with_capacity(4);
      if show_plugin_menu {
         quick_actions.push(ToolboxActionItem {
            id:    ACTION_OPEN_PLUGINS,
            label: "Open Plugins",
         });
      }
      quick_actions.push(ToolboxActionItem {
         id:    ACTION_OPEN_SETTINGS,
         label: "Open Phencord Settings",
      });
      quick_actions.push(ToolboxActionItem {
         id:    ACTION_RELOAD_ASSETS,
         label: "Reload Config & Themes",
      });
      quick_actions.push(ToolboxActionItem {
         id:    ACTION_COPY_DIAGNOSTICS,
         label: "Copy Diagnostics",
      });
      serde_json::to_string(&ToolboxPanelSnapshot {
         anchor: ANCHOR_CHANNEL_HEADER_PINS_HOST,
         show_plugin_menu,
         active_section: self.active_section,
         last_action: self.last_action,
         quick_actions,
      })
      .ok()
   }

   fn publish_snapshot(&self, cx: &mut CxV2<'_, VencordToolboxSettings>) {
      if let Some(json) = self.build_snapshot_json(cx.settings().show_plugin_menu) {
         let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &json);
      }
   }

   fn diagnostics_text(&self, show_plugin_menu: bool) -> String {
      format!(
         "plugin=vencordToolbox anchor={ANCHOR_CHANNEL_HEADER_PINS_HOST} \
          section={} showPluginMenu={} lastAction={}",
         self.active_section,
         show_plugin_menu,
         self.last_action.unwrap_or("none"),
      )
   }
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
      self.active_section = if cx.settings().show_plugin_menu {
         "plugins"
      } else {
         "settings"
      };
      self.last_action = None;
      self.publish_snapshot(cx);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.active_section = "settings";
      self.last_action = None;
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      self.active_section = if cx.settings().show_plugin_menu {
         "plugins"
      } else {
         "settings"
      };
      self.publish_snapshot(cx);
      let _ = cx.ui().request_refresh();
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || node.matched_target_idx != TARGET_PINS_HOST {
         return Vec::new();
      }
      let tooltip = button_tooltip(cx.settings().show_plugin_menu);
      vec![UiOp::PushElement(UiElement::Leaf(
         UiLeafElement::IconButton(UiIconButtonSpec {
            action_id:    ACTION_OPEN_TOOLBOX.to_owned(),
            icon_name:    TOOLBOX_ICON.to_owned(),
            tooltip:      Some(clamp_tooltip(tooltip)),
            target_id:    None,
            payload_json: None,
            color:        None,
            active:       false,
         }),
      ))]
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled {
         return;
      }
      let show_plugin_menu = cx.settings().show_plugin_menu;
      match action.action_id.as_str() {
         ACTION_OPEN_TOOLBOX => {
            self.active_section = if show_plugin_menu {
               "plugins"
            } else {
               "settings"
            };
            self.last_action = Some(ACTION_OPEN_TOOLBOX);
            self.publish_snapshot(cx);
         },
         ACTION_OPEN_PLUGINS => {
            if !show_plugin_menu {
               return;
            }
            self.active_section = "plugins";
            self.last_action = Some(ACTION_OPEN_PLUGINS);
            self.publish_snapshot(cx);
         },
         ACTION_OPEN_SETTINGS => {
            self.active_section = "settings";
            self.last_action = Some(ACTION_OPEN_SETTINGS);
            self.publish_snapshot(cx);
         },
         ACTION_RELOAD_ASSETS => {
            self.last_action = Some(ACTION_RELOAD_ASSETS);
            self.publish_snapshot(cx);
         },
         ACTION_COPY_DIAGNOSTICS => {
            self.last_action = Some(ACTION_COPY_DIAGNOSTICS);
            let diag = self.diagnostics_text(show_plugin_menu);
            let copied = cx.system().copy_text(&diag).unwrap_or(false);
            self.publish_snapshot(cx);
            let (msg, kind) = if copied {
               ("Diagnostics copied", ToastKind::Success)
            } else {
               ("Failed to copy diagnostics", ToastKind::Failure)
            };
            let _ = cx.system().show_typed_toast(msg, kind);
         },
         _ => {},
      }
   }
}

#[cfg(test)] mod tests;
