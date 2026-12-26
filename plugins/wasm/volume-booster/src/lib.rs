//! `volumeBooster` WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   Plugin,
   PluginError,
   PluginManifest,
   SettingValue,
   VoiceDecision,
   VoiceEvent,
   clamp_number,
};

const DEFAULT_DISCORD_MAX_VOLUME_PCT: f64 = 200.0;
const MIN_VOLUME_MULTIPLIER: f64 = 1.0;
const MAX_VOLUME_MULTIPLIER: f64 = 5.0;
const MAX_BOOSTED_VOLUME_F32: f32 = 1000.0;

/// Settings schema for `volumeBooster`.
#[derive(Clone, Debug, PartialEq, phencord_sdk::Settings)]
pub struct VolumeBoosterSettings {
   #[setting(
      key = "multiplier",
      label = "Multiplier",
      description = "How much louder people and streams can get. At 2x the loudest volume goes from 200% to 400%.",
      default = 2.0,
      min = 1.0,
      max = 5.0,
      step = 0.5,
      unit = "x"
   )]
   pub multiplier: f64,
}

/// Raises user and stream volume beyond Discord's default 200% ceiling.
#[phencord_sdk::plugin(
    id = "volumeBooster",
    name = "VolumeBooster",
    description = "Makes people and streams much louder once their volume slider passes 100%",
    authors = ["aerosstube"],
    tags = ["Voice", "Utility"],
    needs = [VoiceVolume, DynamicTheme],
)]
#[derive(Default)]
pub struct VolumeBoosterPlugin;

/// Clamps a raw multiplier into `1.0..=5.0` (default `2.0` if non-finite).
pub fn clamp_volume_multiplier(raw: f64) -> f64 {
   clamp_number(raw, 2.0, MIN_VOLUME_MULTIPLIER, MAX_VOLUME_MULTIPLIER)
}

/// Computes the boosted maximum slider percentage (`200%` at 1x up to `1000%`
/// at 5x).
pub fn boosted_max_volume_percent(multiplier: f64) -> f64 {
   DEFAULT_DISCORD_MAX_VOLUME_PCT * clamp_volume_multiplier(multiplier)
}

/// Computes the maximum linear gain factor (`2.0` at 1x up to `10.0` at 5x).
pub fn boosted_max_gain_factor(multiplier: f64) -> f64 {
   boosted_max_volume_percent(multiplier) / 100.0
}

/// Computes the clamped linear audio gain factor for a slider percentage
/// (`0.0..=10.0`).
pub fn compute_boosted_gain(slider_percent: f64, multiplier: f64) -> f64 {
   if !slider_percent.is_finite() {
      return 0.0;
   }
   let max_pct = boosted_max_volume_percent(multiplier);
   slider_percent.clamp(0.0, max_pct) / 100.0
}

/// Maps `0..=100%` unchanged and boosts `100..=200%` up to `100..=(200 * m)%`
/// (capped at `1000%`).
pub fn apply_volume_booster(volume: f32, multiplier: f64) -> f32 {
   if !volume.is_finite() {
      return 0.0;
   }
   let mult = clamp_volume_multiplier(multiplier) as f32;
   if volume <= 100.0 {
      volume.max(0.0)
   } else {
      (100.0 + (volume - 100.0) * (2.0 * mult - 1.0)).clamp(0.0, MAX_BOOSTED_VOLUME_F32)
   }
}

/// Renders the `--phencord-volume-booster-*` dynamic CSS variables for
/// `multiplier`.
pub fn build_dynamic_css(multiplier: f64) -> String {
   let mult = clamp_volume_multiplier(multiplier);
   let max_pct = boosted_max_volume_percent(mult);
   let max_gain = boosted_max_gain_factor(mult);
   format!(
      ":root {{\n\
           --phencord-volume-booster-multiplier: {mult:.2};\n\
           --phencord-volume-booster-max-percent: {max_pct:.0};\n\
           --phencord-volume-booster-max-gain: {max_gain:.2};\n\
           --phencord-volume-slider-scale: {mult:.2};\n\
         }}\n\
         .vc-volume-booster-slider {{\n\
           --slider-max-percent: {max_pct:.0}%;\n\
         }}\n"
   )
}

impl Plugin for VolumeBoosterPlugin {
   type Settings = VolumeBoosterSettings;

   fn manifest() -> PluginManifest {
      VolumeBoosterPlugin::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      let mult = clamp_volume_multiplier(cx.settings().multiplier);
      cx.voice().set_volume_boost(Some(mult))?;
      cx.ui().set_css(&build_dynamic_css(mult))?;
      Ok(())
   }

   fn on_setting_changed(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      key: &str,
      value: &SettingValue,
   ) {
      if key != "multiplier" {
         return;
      }
      let mult = match value {
         SettingValue::Number(v) => clamp_volume_multiplier(*v),
         _ => clamp_volume_multiplier(cx.settings().multiplier),
      };
      let _ = cx.voice().set_volume_boost(Some(mult));
      let _ = cx.ui().set_css(&build_dynamic_css(mult));
   }

   fn on_voice_event(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      event: &VoiceEvent,
   ) -> VoiceDecision {
      let VoiceEvent::VoiceVolume(volume) = event else {
         return VoiceDecision::Pass;
      };
      if !volume.is_finite() {
         return VoiceDecision::Volume(0.0);
      }
      if *volume < 0.0 {
         return VoiceDecision::Volume(0.0);
      }
      if *volume <= 100.0 {
         return VoiceDecision::Pass;
      }
      let mult = clamp_volume_multiplier(cx.settings().multiplier);
      VoiceDecision::Volume(apply_volume_booster(*volume, mult))
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      let _ = cx.voice().set_volume_boost(None);
      let _ = cx.ui().clear_css();
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::{
      Grant,
      NumberRange,
      Plugin,
      SettingKind,
      SettingValue,
      VoiceDecision,
      VoiceEvent,
      testing::{
         MockHost,
         TestHarness,
      },
   };

   use super::{
      VolumeBoosterPlugin,
      apply_volume_booster,
      boosted_max_gain_factor,
      boosted_max_volume_percent,
      compute_boosted_gain,
   };

   #[test]
   fn manifest_matches_native_spec_and_setting_schema() {
      let manifest = <VolumeBoosterPlugin as Plugin>::manifest();
      assert_eq!(manifest.id, "volumeBooster");
      assert_eq!(manifest.name, "VolumeBooster");
      assert_eq!(manifest.authors, vec!["aerosstube"]);
      assert_eq!(manifest.tags, vec!["Voice", "Utility"]);
      assert!(!manifest.default_enabled);
      assert!(!manifest.requires_restart);
      assert_eq!(manifest.needs, vec![
         Grant::VoiceVolume,
         Grant::DynamicTheme
      ]);
      assert_eq!(manifest.settings.len(), 1);
      assert_eq!(manifest.settings[0].key, "multiplier");
      assert_eq!(manifest.settings[0].label, "Multiplier");
      assert_eq!(
         manifest.settings[0].description,
         "How much louder people and streams can get. At 2x the loudest volume goes from 200% to 400%."
      );
      assert_eq!(
         manifest.settings[0].kind,
         SettingKind::Number(NumberRange {
            default_val: 2.0,
            min:         1.0,
            max:         5.0,
            step:        0.5,
            unit:        "x".to_owned(),
         })
      );
   }

   #[test]
   fn gain_and_boost_formulas_clamp_properly() {
      assert!((boosted_max_volume_percent(1.0) - 200.0).abs() < 1.0e-6);
      assert!((boosted_max_volume_percent(2.0) - 400.0).abs() < 1.0e-6);
      assert!((boosted_max_volume_percent(5.0) - 1000.0).abs() < 1.0e-6);
      assert!((boosted_max_volume_percent(99.0) - 1000.0).abs() < 1.0e-6);
      assert!((boosted_max_volume_percent(0.0) - 200.0).abs() < 1.0e-6);
      assert!((boosted_max_gain_factor(5.0) - 10.0).abs() < 1.0e-6);

      assert!((compute_boosted_gain(750.0, 5.0) - 7.5).abs() < 1.0e-6);
      assert!((compute_boosted_gain(1500.0, 5.0) - 10.0).abs() < 1.0e-6);
      assert!((compute_boosted_gain(350.0, 1.0) - 2.0).abs() < 1.0e-6);
      assert!((compute_boosted_gain(f64::NAN, 3.0) - 0.0).abs() < 1.0e-6);

      assert!((apply_volume_booster(50.0, 5.0) - 50.0).abs() < 1.0e-6);
      assert!((apply_volume_booster(-10.0, 5.0) - 0.0).abs() < 1.0e-6);
      assert!((apply_volume_booster(f32::NAN, 3.0) - 0.0).abs() < 1.0e-6);
      assert!((apply_volume_booster(150.0, 2.0) - 250.0).abs() < 1.0e-6);
      assert!((apply_volume_booster(200.0, 5.0) - 1000.0).abs() < 1.0e-6);
      assert!((apply_volume_booster(400.0, 5.0) - 1000.0).abs() < 1.0e-6);
   }

   #[test]
   fn lifecycle_css_setting_update_and_voice_event_dispatch() {
      let mut harness = TestHarness::<VolumeBoosterPlugin>::new();
      harness.host_mut().set_number("multiplier", 5.0);
      harness.enable().expect("enable volumeBooster");
      assert_eq!(harness.host().volume_boost, Some(5.0));

      let css = harness.host().css.as_deref().expect("volumeBooster CSS");
      assert!(css.contains("--phencord-volume-booster-multiplier: 5.00"));
      assert!(css.contains("--phencord-volume-booster-max-percent: 1000"));
      assert!(css.contains("--phencord-volume-booster-max-gain: 10.00"));
      assert!(css.contains("--phencord-volume-slider-scale: 5.00"));
      assert!(css.contains("--slider-max-percent: 1000%"));

      // <= 100% passes through untouched; negative and non-finite clamp to 0.
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(0.0)),
         VoiceDecision::Pass
      );
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(100.0)),
         VoiceDecision::Pass
      );
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(-5.0)),
         VoiceDecision::Volume(0.0)
      );
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(f32::NAN)),
         VoiceDecision::Volume(0.0)
      );
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(150.0)),
         VoiceDecision::Volume(550.0)
      );
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(250.0)),
         VoiceDecision::Volume(1000.0)
      );

      harness.set_setting("multiplier", SettingValue::Number(2.0));
      assert_eq!(harness.host().volume_boost, Some(2.0));
      let updated_css = harness.host().css.as_deref().expect("updated CSS");
      assert!(updated_css.contains("--phencord-volume-booster-max-percent: 400"));
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(150.0)),
         VoiceDecision::Volume(250.0)
      );

      harness.set_setting("unrelated", SettingValue::Number(5.0));
      assert_eq!(harness.host().volume_boost, Some(2.0));

      // Out-of-range multiplier clamps to 1..=5.
      harness.set_setting("multiplier", SettingValue::Number(99.0));
      assert_eq!(harness.host().volume_boost, Some(5.0));
      harness.set_setting("multiplier", SettingValue::Number(0.0));
      assert_eq!(harness.host().volume_boost, Some(1.0));
      assert_eq!(
         harness.dispatch_voice(&VoiceEvent::VoiceVolume(175.0)),
         VoiceDecision::Volume(175.0)
      );

      harness.disable();
      assert_eq!(harness.host().volume_boost, None);
      assert_eq!(harness.host().css, None);
   }

   #[test]
   fn enable_fails_without_grants() {
      let mut harness = TestHarness::<VolumeBoosterPlugin>::with_host(MockHost::empty());
      assert!(harness.enable().is_err());
      assert_eq!(harness.host().volume_boost, None);
      assert_eq!(harness.host().css, None);
   }
}
