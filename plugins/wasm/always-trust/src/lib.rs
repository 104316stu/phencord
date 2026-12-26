//! WASM `@0.2.0` port of `AlwaysTrust` (`alwaysTrust`).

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

/// Matches `POLICY_ALWAYS_TRUST` in `phencord-host::plugin_bus::wave3_policy`.
const POLICY_ALWAYS_TRUST: u32 = 1 << 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct AlwaysTrustSettings {
   #[setting(
      key = "file",
      label = "File",
      description = "Skip the warning about potentially dangerous downloads",
      default = true
   )]
   pub file: bool,
}

impl Default for AlwaysTrustSettings {
   fn default() -> Self {
      Self { file: true }
   }
}

#[phencord_sdk::plugin_v2(
    id = "alwaysTrust",
    name = "AlwaysTrust",
    description = "Opens risky file downloads without the warning Discord normally shows first",
    authors = ["aerosstube"],
    tags = ["Utility"],
    default_enabled = false,
    requires_restart = false,
    needs_v2 = [ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct AlwaysTrust {
   enabled:           bool,
   last_file_enabled: bool,
   last_file_policy:  Option<bool>,
}

impl AlwaysTrust {
   /// Returns the last applied `file` toggle state tracked by the plugin.
   pub fn file_suppression_enabled(&self) -> bool {
      self.enabled && self.last_file_enabled
   }

   fn sync_policy(&mut self, cx: &mut CxV2<'_, AlwaysTrustSettings>) -> Result<(), PluginError> {
      let settings = *cx.settings();
      self.last_file_enabled = settings.file;
      let desired_file = Some(settings.file);
      if self.last_file_policy != desired_file {
         let bits = if settings.file {
            POLICY_ALWAYS_TRUST
         } else {
            0
         };
         cx.policy().set_client_ui_policy(bits, None, None)?;
         self.last_file_policy = desired_file;
      }
      Ok(())
   }
}

impl Plugin for AlwaysTrust {
   type Settings = AlwaysTrustSettings;

   fn manifest() -> PluginManifest {
      AlwaysTrust::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for AlwaysTrust {
   fn manifest_v2() -> PluginManifestV2 {
      AlwaysTrust::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.last_file_policy = None;
      if let Err(err) = self.sync_policy(cx) {
         self.enabled = false;
         self.last_file_enabled = false;
         self.last_file_policy = None;
         let _ = cx.policy().set_client_ui_policy(0, None, None);
         return Err(err);
      }
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.last_file_enabled = false;
      self.last_file_policy = None;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      _value: &SettingValue,
   ) {
      if !self.enabled || key != "file" {
         return;
      }
      let _ = self.sync_policy(cx);
   }
}

#[cfg(test)] mod tests;
