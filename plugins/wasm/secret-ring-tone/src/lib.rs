//! `secretRingTone` WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   Plugin,
   PluginError,
   PluginManifest,
   SoundDecision,
   VoiceDecision,
   VoiceEvent,
};

/// Settings schema for `secretRingTone`.
#[derive(Clone, Debug, PartialEq, Eq, phencord_sdk::Settings)]
pub struct SecretRingToneSettings {
   #[setting(
      key = "onlySnow",
      label = "Only Snow",
      description = "Play the Snow Halation ringtone for every call instead of the rare one",
      default = false
   )]
   pub only_snow: bool,
}

/// Rewrites Discord's call ringtone to the secret beat or Snow Halation
/// variant.
#[phencord_sdk::plugin(
    id = "secretRingTone",
    name = "SecretRingToneEnabler",
    description = "Plays Discord's rare ringtone for calls, or the Snow Halation one if you choose",
    authors = ["aerosstube"],
    tags = ["Notifications", "Fun"],
    needs = [Sound],
)]
#[derive(Default)]
pub struct SecretRingTonePlugin;

/// Resolves the effective Discord call ringtone sound key.
pub fn resolve_ringtone_sound(requested: &str, only_snow: bool) -> String {
   let key = requested.trim();
   if !key.starts_with("call_ringing") {
      return key.to_owned();
   }
   if only_snow {
      return "call_ringing_snow_halation".to_owned();
   }
   if key == "call_ringing" {
      "call_ringing_beat".to_owned()
   } else {
      key.to_owned()
   }
}

impl Plugin for SecretRingTonePlugin {
   type Settings = SecretRingToneSettings;

   fn manifest() -> PluginManifest {
      SecretRingTonePlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }

   fn on_voice_event(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      event: &VoiceEvent,
   ) -> VoiceDecision {
      let VoiceEvent::SoundPlay(sound) = event else {
         return VoiceDecision::Pass;
      };
      let only_snow = cx.settings().only_snow;
      let trimmed = sound.name.trim();
      let resolved = resolve_ringtone_sound(trimmed, only_snow);
      if resolved == trimmed {
         VoiceDecision::Pass
      } else {
         VoiceDecision::Sound(SoundDecision {
            rename_to: Some(resolved),
            volume:    sound.volume,
            mute:      false,
         })
      }
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::{
      Grant,
      Plugin,
      SettingKind,
      SettingValue,
      SoundDecision,
      SoundPlayEvent,
      VoiceDecision,
      VoiceEvent,
      testing::TestHarness,
   };

   use super::{
      SecretRingTonePlugin,
      resolve_ringtone_sound,
   };

   fn sound_event(name: &str, volume: f32, is_ringtone: bool) -> VoiceEvent {
      VoiceEvent::SoundPlay(SoundPlayEvent {
         name: name.to_owned(),
         volume,
         is_ringtone,
         channel_id: None,
         message_id: None,
      })
   }

   #[test]
   fn manifest_matches_native_spec_and_setting_schema() {
      let manifest = <SecretRingTonePlugin as Plugin>::manifest();
      assert_eq!(manifest.id, "secretRingTone");
      assert_eq!(manifest.name, "SecretRingToneEnabler");
      assert_eq!(manifest.authors, vec!["aerosstube"]);
      assert_eq!(manifest.tags, vec!["Notifications", "Fun"]);
      assert!(!manifest.default_enabled);
      assert!(!manifest.requires_restart);
      assert_eq!(manifest.needs, vec![Grant::Sound]);
      assert_eq!(manifest.settings.len(), 1);
      assert_eq!(manifest.settings[0].key, "onlySnow");
      assert_eq!(manifest.settings[0].label, "Only Snow");
      assert_eq!(
         manifest.settings[0].description,
         "Play the Snow Halation ringtone for every call instead of the rare one"
      );
      assert_eq!(manifest.settings[0].kind, SettingKind::Bool(false));
   }

   #[test]
   fn helper_matches_native_ringtone_rules() {
      assert_eq!(
         resolve_ringtone_sound("call_ringing", false),
         "call_ringing_beat"
      );
      assert_eq!(
         resolve_ringtone_sound("call_ringing_halloween", false),
         "call_ringing_halloween"
      );
      assert_eq!(
         resolve_ringtone_sound("call_ringing_halloween", true),
         "call_ringing_snow_halation"
      );
      assert_eq!(
         resolve_ringtone_sound("call_ringing", true),
         "call_ringing_snow_halation"
      );
      assert_eq!(
         resolve_ringtone_sound("call_ringing_snow_halation", true),
         "call_ringing_snow_halation"
      );
      assert_eq!(resolve_ringtone_sound("  message1  ", true), "message1");
      assert_eq!(
         resolve_ringtone_sound("  call_ringing  ", false),
         "call_ringing_beat"
      );
   }

   #[test]
   fn voice_event_rewrites_ringtones_and_passes_unchanged_sounds() {
      let mut harness = TestHarness::<SecretRingTonePlugin>::new();
      harness.enable().expect("enable secretRingTone");

      assert_eq!(
         harness.dispatch_voice(&sound_event("call_ringing", 0.75, true)),
         VoiceDecision::Sound(SoundDecision {
            rename_to: Some("call_ringing_beat".to_owned()),
            volume:    0.75,
            mute:      false,
         })
      );
      assert_eq!(
         harness.dispatch_voice(&sound_event("call_ringing_halloween", 0.8, true)),
         VoiceDecision::Pass
      );
      assert_eq!(
         harness.dispatch_voice(&sound_event("message1", 0.5, false)),
         VoiceDecision::Pass
      );
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(150.0)),
         VoiceDecision::Pass
      );

      harness.set_setting("onlySnow", SettingValue::Bool(true));
      assert_eq!(
         harness.dispatch_voice(&sound_event("call_ringing", 0.6, true)),
         VoiceDecision::Sound(SoundDecision {
            rename_to: Some("call_ringing_snow_halation".to_owned()),
            volume:    0.6,
            mute:      false,
         })
      );
      assert_eq!(
         harness.dispatch_voice(&sound_event("call_ringing_halloween", 0.9, true)),
         VoiceDecision::Sound(SoundDecision {
            rename_to: Some("call_ringing_snow_halation".to_owned()),
            volume:    0.9,
            mute:      false,
         })
      );
      assert_eq!(
         harness.dispatch_voice(&sound_event("call_ringing_snow_halation", 0.9, true)),
         VoiceDecision::Pass
      );
      assert_eq!(
         harness.dispatch_voice(&sound_event("message1", 0.5, false)),
         VoiceDecision::Pass
      );
   }
}
