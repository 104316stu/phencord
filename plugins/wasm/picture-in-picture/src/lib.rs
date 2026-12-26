//! `pictureInPicture` ABI v2 WASM Component plugin for Phencord.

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

/// `POLICY_PICTURE_IN_PICTURE` bit matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_PICTURE_IN_PICTURE: u32 = 1 << 2;

/// Unlocks Discord Phoenix's native floating chat video PiP card.
#[phencord_sdk::plugin_v2(
    id = "pictureInPicture",
    name = "PictureInPicture",
    description = "Keeps a playing video or sound in a small floating player when you scroll away or change the channel",
    authors = ["aerosstube"],
    tags = ["Media", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PictureInPicturePlugin {
   active: bool,
}

impl PictureInPicturePlugin {
   pub fn is_active(&self) -> bool {
      self.active
   }
}

impl Plugin for PictureInPicturePlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      PictureInPicturePlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for PictureInPicturePlugin {
   fn manifest_v2() -> PluginManifestV2 {
      PictureInPicturePlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.policy()
         .set_client_ui_policy(POLICY_PICTURE_IN_PICTURE, None, None)?;
      self.active = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.active = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }
}

#[cfg(test)] mod tests;
