//! `favEmojiFirst` ABI v2 WASM Component plugin for Phencord.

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

/// `POLICY_FAV_EMOJI_FIRST` bit matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_FAV_EMOJI_FIRST: u32 = 1 << 22;

/// Prioritizes favorite emojis in Discord Phoenix's emoji autocomplete via the
/// `emoji_frecency_lookup` and `emoji_sort_truncate` detours.
#[phencord_sdk::plugin_v2(
    id = "favEmojiFirst",
    name = "FavoriteEmojiFirst",
    description = "Lists your favorite emoji on top when you type a colon and a name",
    authors = ["aerosstube"],
    tags = ["Emotes", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct FavEmojiFirstPlugin {
   enabled: bool,
}

impl FavEmojiFirstPlugin {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }
}

impl Plugin for FavEmojiFirstPlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      FavEmojiFirstPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for FavEmojiFirstPlugin {
   fn manifest_v2() -> PluginManifestV2 {
      FavEmojiFirstPlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.policy()
         .set_client_ui_policy(POLICY_FAV_EMOJI_FIRST, None, None)?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }
}

#[cfg(test)] mod tests;
