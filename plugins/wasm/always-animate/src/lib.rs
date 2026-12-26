//! `alwaysAnimate` ABI v2 WASM Component plugin for Phencord.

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

/// `POLICY_ALWAYS_ANIMATE` bit matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_ALWAYS_ANIMATE: u32 = 1 << 16;

/// Animates GIFs, emojis, and stickers unconditionally via Discord Phoenix's
/// `ops/motion_overrides.rs` leaf gates.
#[phencord_sdk::plugin_v2(
    id = "alwaysAnimate",
    name = "AlwaysAnimate",
    description = "Keeps GIFs, emoji and stickers moving even when Discord's settings would stop them",
    authors = ["aerosstube"],
    tags = ["Appearance", "Fun"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct AlwaysAnimatePlugin {
   enabled: bool,
}

impl AlwaysAnimatePlugin {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }
}

impl Plugin for AlwaysAnimatePlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      AlwaysAnimatePlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for AlwaysAnimatePlugin {
   fn manifest_v2() -> PluginManifestV2 {
      AlwaysAnimatePlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.policy()
         .set_client_ui_policy(POLICY_ALWAYS_ANIMATE, None, None)?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }
}

#[cfg(test)] mod tests;
