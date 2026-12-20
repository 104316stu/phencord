//! `voiceMessages` ABI v2 WASM Component plugin for Phencord.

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

/// `POLICY_VOICE_MESSAGES` bit matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_VOICE_MESSAGES: u32 = 1 << 3;

/// Unlocks Discord Phoenix's native `RecordingBar` / `record-voice-message`
/// flow.
#[phencord_sdk::plugin_v2(
    id = "voiceMessages",
    name = "VoiceMessages",
    description = "Allows you to send voice messages like on mobile. To do so, right click the upload button and click Send Voice Message",
    authors = ["aerosstube"],
    tags = ["Voice"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VoiceMessagesPlugin {
   active: bool,
}

impl VoiceMessagesPlugin {
   pub fn is_active(&self) -> bool {
      self.active
   }
}

impl Plugin for VoiceMessagesPlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      VoiceMessagesPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for VoiceMessagesPlugin {
   fn manifest_v2() -> PluginManifestV2 {
      VoiceMessagesPlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.policy()
         .set_client_ui_policy(POLICY_VOICE_MESSAGES, None, None)?;
      self.active = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.active = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }
}

#[cfg(test)] mod tests;
