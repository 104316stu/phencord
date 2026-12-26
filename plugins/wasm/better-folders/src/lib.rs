//! `betterFolders` ABI v2 WASM Component plugin for Phencord.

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

/// `POLICY_BETTER_FOLDERS_CLOSE_OTHERS` bit matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_BETTER_FOLDERS_CLOSE_OTHERS: u32 = 1 << 10;

/// Declarative settings backed by live Discord Phoenix folder hooks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct BetterFoldersSettings {
   #[setting(
      key = "closeOthers",
      label = "Close Others",
      description = "Keep only one server folder open at a time",
      default = true
   )]
   pub close_others: bool,
}

impl Default for BetterFoldersSettings {
   fn default() -> Self {
      Self { close_others: true }
   }
}

/// Returns `POLICY_BETTER_FOLDERS_CLOSE_OTHERS` strictly when `closeOthers ==
/// true`.
pub fn policy_bits(settings: &BetterFoldersSettings) -> u32 {
   if settings.close_others {
      POLICY_BETTER_FOLDERS_CLOSE_OTHERS
   } else {
      0
   }
}

/// Drives Phencord's `folder_toggle` -> `folder_collapse_all` detour when
/// `closeOthers` is enabled.
#[phencord_sdk::plugin_v2(
    id = "betterFolders",
    name = "BetterFolders",
    description = "Closes the other server folders when you open one",
    authors = ["aerosstube"],
    tags = ["Organisation", "Servers", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BetterFoldersPlugin {
   active:   bool,
   settings: BetterFoldersSettings,
}

impl BetterFoldersPlugin {
   pub fn is_active(&self) -> bool {
      self.active
   }

   pub fn current_settings(&self) -> &BetterFoldersSettings {
      &self.settings
   }
}

impl Plugin for BetterFoldersPlugin {
   type Settings = BetterFoldersSettings;

   fn manifest() -> PluginManifest {
      BetterFoldersPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for BetterFoldersPlugin {
   fn manifest_v2() -> PluginManifestV2 {
      BetterFoldersPlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      let settings = *cx.settings();
      cx.policy()
         .set_client_ui_policy(policy_bits(&settings), None, None)?;
      self.settings = settings;
      self.active = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.active = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      value: &SettingValue,
   ) {
      if !self.active || key != "closeOthers" {
         return;
      }
      let next = BetterFoldersSettings {
         close_others: match value {
            SettingValue::Bool(v) => *v,
            _ => {
               cx.reload_settings();
               cx.settings().close_others
            },
         },
      };
      let prev_bits = policy_bits(&self.settings);
      let next_bits = policy_bits(&next);
      if next_bits != prev_bits
         && cx
            .policy()
            .set_client_ui_policy(next_bits, None, None)
            .is_err()
      {
         return;
      }
      self.settings = next;
   }
}

#[cfg(test)] mod tests;
