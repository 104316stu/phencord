//! `betterGifPicker` ABI v2 (`@0.3.0`) WASM Component plugin for Phencord.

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

/// Wave 3 client UI policy bit for `BetterGifPicker` (`1 << 1`).
pub const POLICY_BETTER_GIF_PICKER: u32 = 1 << 1;

/// Opens the GIF picker on the Favorites category by default via the cross-OS
/// `GifPicker::new` `sret` detour.
#[phencord_sdk::plugin_v2(
    id = "betterGifPicker",
    name = "BetterGifPicker",
    description = "Makes the gif picker open the favourite category by default",
    authors = ["aerosstube"],
    tags = ["Emotes", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct BetterGifPicker {
   enabled: bool,
}

impl BetterGifPicker {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }
}

impl Plugin for BetterGifPicker {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      BetterGifPicker::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for BetterGifPicker {
   fn manifest_v2() -> PluginManifestV2 {
      BetterGifPicker::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.policy()
         .set_client_ui_policy(POLICY_BETTER_GIF_PICKER, None, None)?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }
}

#[cfg(test)] mod tests;
