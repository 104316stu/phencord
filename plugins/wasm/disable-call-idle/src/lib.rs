//! `disableCallIdle` WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
};

/// Disables DM voice call idle disconnect and automatic AFK channel moves.
#[phencord_sdk::plugin(
    id = "disableCallIdle",
    name = "DisableCallIdle",
    description = "Disables automatically getting kicked from a DM voice call after 3 minutes and being moved to an AFK voice channel.",
    authors = ["aerosstube"],
    tags = ["Voice", "Utility"],
    needs = [VoiceCallIdle],
)]
#[derive(Default)]
pub struct DisableCallIdlePlugin;

impl Plugin for DisableCallIdlePlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      DisableCallIdlePlugin::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.voice().set_call_idle_policy(true, true)?;
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      let _ = cx.voice().set_call_idle_policy(false, false);
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::{
      Grant,
      Plugin,
      VoiceDecision,
      VoiceEvent,
      testing::{
         MockHost,
         TestHarness,
      },
   };

   use super::DisableCallIdlePlugin;

   #[test]
   fn manifest_matches_native_spec_and_grants() {
      let manifest = <DisableCallIdlePlugin as Plugin>::manifest();
      assert_eq!(manifest.id, "disableCallIdle");
      assert_eq!(manifest.name, "DisableCallIdle");
      assert_eq!(manifest.authors, vec!["aerosstube"]);
      assert_eq!(manifest.tags, vec!["Voice", "Utility"]);
      assert!(!manifest.default_enabled);
      assert!(!manifest.requires_restart);
      assert!(manifest.dependencies.is_empty());
      assert_eq!(manifest.needs, vec![Grant::VoiceCallIdle]);
      assert!(manifest.settings.is_empty());
   }

   #[test]
   fn enable_sets_policy_and_disable_clears_it() {
      let mut harness = TestHarness::<DisableCallIdlePlugin>::new();
      assert_eq!(harness.host().call_idle_policy, None);

      harness.enable().expect("enable disableCallIdle");
      assert!(harness.is_enabled());
      assert_eq!(harness.host().call_idle_policy, Some((true, true)));
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(100.0)),
         VoiceDecision::Pass
      );

      harness.disable();
      assert!(!harness.is_enabled());
      assert_eq!(harness.host().call_idle_policy, Some((false, false)));
   }

   #[test]
   fn enable_fails_without_voice_call_idle_grant() {
      let mut harness = TestHarness::<DisableCallIdlePlugin>::with_host(MockHost::empty());
      let err = harness
         .enable()
         .expect_err("enable must require VoiceCallIdle grant");
      assert!(!err.message().is_empty());
      assert!(!harness.is_enabled());
      assert_eq!(harness.host().call_idle_policy, None);
      assert_eq!(harness.host().permission_denials, vec![
         "host-voice::set-call-idle-policy"
      ]);
   }
}
