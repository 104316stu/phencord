//! `oneko` ABI v2 WASM Component plugin for Phencord.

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

pub const DEFAULT_SPEED: f32 = 10.0;

/// Drives Phencord's native click-through `phencord-backdrop::oneko` overlay
/// with zero idle CPU when disabled.
#[phencord_sdk::plugin_v2(
    id = "oneko",
    name = "oneko",
    description = "Adds a small cat that runs after your mouse pointer in the Discord window",
    authors = ["aerosstube"],
    tags = ["Fun", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
)]
#[derive(Clone, Copy, Debug, Default)]
pub struct OnekoPlugin {
   active: bool,
}

impl OnekoPlugin {
   pub fn is_active(&self) -> bool {
      self.active
   }
}

impl Plugin for OnekoPlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      OnekoPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for OnekoPlugin {
   fn manifest_v2() -> PluginManifestV2 {
      OnekoPlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.policy().set_oneko_config(true, DEFAULT_SPEED)?;
      self.active = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.active = false;
      let _ = cx.policy().set_oneko_config(false, DEFAULT_SPEED);
   }
}

#[cfg(test)] mod tests;
