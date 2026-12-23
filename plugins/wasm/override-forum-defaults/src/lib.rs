//! `overrideForumDefaults` ABI v2 WASM Component plugin for Phencord.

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
};

/// Forum default layout/sort policy bits matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_FORUM_LAYOUT_LIST: u32 = 1 << 17;
pub const POLICY_FORUM_LAYOUT_GALLERY: u32 = 1 << 18;
pub const POLICY_FORUM_SORT_RECENT: u32 = 1 << 19;
pub const POLICY_FORUM_SORT_POSTED: u32 = 1 << 20;

/// Declarative settings matching the `overrideForumDefaults` catalog entry
/// 1-to-1.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct OverrideForumDefaultsSettings {
   #[setting(
      key = "defaultLayout",
      label = "Default Layout",
      description = "Which layout to use as default",
      default = "1",
      options = [("List", "1"), ("Gallery", "2")],
      requires_restart = false
   )]
   pub default_layout:     String,
   #[setting(
      key = "defaultSortOrder",
      label = "Default Sort Order",
      description = "Which sort order to use as default",
      default = "0",
      options = [("Recently Active", "0"), ("Date Posted", "1")],
      requires_restart = false
   )]
   pub default_sort_order: String,
}

impl Default for OverrideForumDefaultsSettings {
   fn default() -> Self {
      Self {
         default_layout:     "1".to_owned(),
         default_sort_order: "0".to_owned(),
      }
   }
}

fn sanitize_layout(value: &str) -> &'static str {
   match value {
      "2" => "2",
      _ => "1",
   }
}

fn sanitize_sort_order(value: &str) -> &'static str {
   match value {
      "1" => "1",
      _ => "0",
   }
}

/// Computes the Wave 4 client UI policy bitmask for forum defaults.
pub fn policy_bits(settings: &OverrideForumDefaultsSettings) -> u32 {
   let layout_bit = match settings.default_layout.as_str() {
      "2" => POLICY_FORUM_LAYOUT_GALLERY,
      _ => POLICY_FORUM_LAYOUT_LIST,
   };
   let sort_bit = match settings.default_sort_order.as_str() {
      "1" => POLICY_FORUM_SORT_POSTED,
      _ => POLICY_FORUM_SORT_RECENT,
   };
   layout_bit | sort_bit
}

/// Overrides Discord Phoenix's default forum layout and sort order via its
/// `forum_default_layout` and `forum_default_sort` leaf getters.
#[phencord_sdk::plugin_v2(
    id = "overrideForumDefaults",
    name = "OverrideForumDefaults",
    description = "Allows you to override default forum layout/sort order. you can still change it on a per-channel basis",
    authors = ["aerosstube"],
    tags = ["Servers", "Organisation", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct OverrideForumDefaultsPlugin {
   enabled:  bool,
   settings: OverrideForumDefaultsSettings,
}

impl OverrideForumDefaultsPlugin {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }

   pub fn current_settings(&self) -> &OverrideForumDefaultsSettings {
      &self.settings
   }
}

impl Plugin for OverrideForumDefaultsPlugin {
   type Settings = OverrideForumDefaultsSettings;

   fn manifest() -> PluginManifest {
      OverrideForumDefaultsPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for OverrideForumDefaultsPlugin {
   fn manifest_v2() -> PluginManifestV2 {
      OverrideForumDefaultsPlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      let settings = OverrideForumDefaultsSettings {
         default_layout:     sanitize_layout(&cx.settings().default_layout).to_owned(),
         default_sort_order: sanitize_sort_order(&cx.settings().default_sort_order).to_owned(),
      };
      cx.policy()
         .set_client_ui_policy(policy_bits(&settings), None, None)?;
      self.settings = settings;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      let mut next = self.settings.clone();
      match key {
         "defaultLayout" => {
            next.default_layout = match value {
               SettingValue::String(v) => sanitize_layout(v).to_owned(),
               _ => {
                  cx.reload_settings();
                  sanitize_layout(&cx.settings().default_layout).to_owned()
               },
            };
         },
         "defaultSortOrder" => {
            next.default_sort_order = match value {
               SettingValue::String(v) => sanitize_sort_order(v).to_owned(),
               _ => {
                  cx.reload_settings();
                  sanitize_sort_order(&cx.settings().default_sort_order).to_owned()
               },
            };
         },
         _ => return,
      }
      if cx
         .policy()
         .set_client_ui_policy(policy_bits(&next), None, None)
         .is_ok()
      {
         self.settings = next;
      }
   }
}

#[cfg(test)] mod tests;
