//! `dontRoundMyTimestamps` ABI v2 (`@0.3.0`) WASM Component plugin for
//! Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
};

/// Client UI policy bit that makes the host round relative times down
/// (`1 << 29`).
pub const POLICY_FLOOR_RELATIVE_TIME: u32 = 1 << 29;

/// Rounds texts like "8 years ago" down. The host changes the count before
/// Discord puts it into words, so this works in every language.
#[phencord_sdk::plugin_v2(
    id = "dontRoundMyTimestamps",
    name = "DontRoundMyTimestamps",
    description = "Rounds times like \"8 years ago\" down, so 7.6 years ago reads 7 years ago",
    authors = ["aerosstube"],
    tags = ["Appearance", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct DontRoundMyTimestamps {
   enabled: bool,
}

impl DontRoundMyTimestamps {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }
}

impl Plugin for DontRoundMyTimestamps {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      DontRoundMyTimestamps::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for DontRoundMyTimestamps {
   fn manifest_v2() -> PluginManifestV2 {
      DontRoundMyTimestamps::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.policy()
         .set_client_ui_policy(POLICY_FLOOR_RELATIVE_TIME, None, None)?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }
}

#[cfg(test)] mod tests;
