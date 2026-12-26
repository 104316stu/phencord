//! `notificationVolume` WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   Plugin,
   PluginError,
   PluginManifest,
   SettingValue,
   clamp_number,
};

/// Settings schema for `notificationVolume`.
#[derive(Clone, Debug, PartialEq, phencord_sdk::Settings)]
pub struct NotificationVolumeSettings {
   #[setting(
      key = "notificationVolume",
      label = "Notification Volume",
      description = "How loud message, call and interface sounds are",
      default = 100.0,
      min = 0.0,
      max = 100.0,
      step = 1.0,
      unit = "%"
   )]
   pub notification_volume: f64,
}

/// Scales notification and in-app sound volumes independently of call audio.
#[phencord_sdk::plugin(
    id = "notificationVolume",
    name = "NotificationVolume",
    description = "Makes message, call and interface sounds quieter than voices, by the percentage you set",
    authors = ["aerosstube"],
    tags = ["Notifications", "Voice"],
    needs = [Sound],
)]
#[derive(Default)]
pub struct NotificationVolumePlugin;

/// Clamps a raw notification volume percentage to `0.0..=100.0` (default
/// `100.0` if non-finite).
pub fn clamp_notification_volume_percent(raw_percent: f64) -> f64 {
   clamp_number(raw_percent, 100.0, 0.0, 100.0)
}

/// Scales a base playback volume (`0.0..=1.0`) by `setting_percent`
/// (`0.0..=100.0`).
pub fn scale_notification_volume(base_volume: f64, setting_percent: f64) -> f64 {
   let base = if base_volume.is_finite() {
      base_volume.clamp(0.0, 1.0)
   } else {
      0.0
   };
   let factor = clamp_notification_volume_percent(setting_percent) / 100.0;
   (base * factor).clamp(0.0, 1.0)
}

fn volume_scale_from_percent(raw_percent: f64) -> f32 {
   (clamp_notification_volume_percent(raw_percent) / 100.0) as f32
}

impl Plugin for NotificationVolumePlugin {
   type Settings = NotificationVolumeSettings;

   fn manifest() -> PluginManifest {
      NotificationVolumePlugin::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      let pct = cx.settings().notification_volume;
      cx.voice()
         .set_notification_volume_scale(Some(volume_scale_from_percent(pct)))?;
      Ok(())
   }

   fn on_setting_changed(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      key: &str,
      value: &SettingValue,
   ) {
      if key != "notificationVolume" {
         return;
      }
      let pct = match value {
         SettingValue::Number(v) => *v,
         _ => cx.settings().notification_volume,
      };
      let _ = cx
         .voice()
         .set_notification_volume_scale(Some(volume_scale_from_percent(pct)));
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      let _ = cx.voice().set_notification_volume_scale(None);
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
      testing::{
         MockHost,
         TestHarness,
      },
   };

   use super::{
      NotificationVolumePlugin,
      clamp_notification_volume_percent,
      scale_notification_volume,
   };

   #[test]
   fn manifest_matches_native_spec_and_setting_schema() {
      let manifest = <NotificationVolumePlugin as Plugin>::manifest();
      assert_eq!(manifest.id, "notificationVolume");
      assert_eq!(manifest.name, "NotificationVolume");
      assert_eq!(manifest.authors, vec!["aerosstube"]);
      assert_eq!(manifest.tags, vec!["Notifications", "Voice"]);
      assert!(!manifest.default_enabled);
      assert!(!manifest.requires_restart);
      assert_eq!(manifest.needs, vec![Grant::Sound]);
      assert_eq!(manifest.settings.len(), 1);
      assert_eq!(manifest.settings[0].key, "notificationVolume");
      assert_eq!(manifest.settings[0].label, "Notification Volume");
      assert_eq!(
         manifest.settings[0].description,
         "How loud message, call and interface sounds are"
      );
      assert_eq!(
         manifest.settings[0].kind,
         SettingKind::Number(NumberRange {
            default_val: 100.0,
            min:         0.0,
            max:         100.0,
            step:        1.0,
            unit:        "%".to_owned(),
         })
      );
   }

   #[test]
   fn scaling_and_clamping_match_native_helpers() {
      assert!((scale_notification_volume(0.8, 50.0) - 0.4).abs() < 1.0e-6);
      assert!((scale_notification_volume(1.0, 0.0) - 0.0).abs() < 1.0e-6);
      assert!((scale_notification_volume(1.0, 150.0) - 1.0).abs() < 1.0e-6);
      assert!((scale_notification_volume(f64::NAN, 50.0) - 0.0).abs() < 1.0e-6);
      assert!((clamp_notification_volume_percent(-25.0) - 0.0).abs() < 1.0e-6);
      assert!((clamp_notification_volume_percent(250.0) - 100.0).abs() < 1.0e-6);
      assert!((clamp_notification_volume_percent(f64::NAN) - 100.0).abs() < 1.0e-6);
   }

   #[test]
   fn enable_setting_changes_clamping_and_disable_update_host_scale() {
      for (input, expected) in [
         (0.0, 0.0_f32),
         (50.0, 0.5_f32),
         (100.0, 1.0_f32),
         (-10.0, 0.0_f32),
         (150.0, 1.0_f32),
         (f64::NAN, 1.0_f32),
      ] {
         let mut harness = TestHarness::<NotificationVolumePlugin>::new();
         harness.host_mut().set_number("notificationVolume", input);
         harness.enable().expect("enable notificationVolume");
         let actual = harness
            .host()
            .notification_volume_scale
            .expect("scale must be set");
         assert!(
            (actual - expected).abs() < 1.0e-6,
            "input={input} actual={actual}"
         );
         harness.disable();
         assert_eq!(harness.host().notification_volume_scale, None);
      }

      let mut harness = TestHarness::<NotificationVolumePlugin>::new();
      harness.enable().expect("enable notificationVolume");
      assert_eq!(harness.host().notification_volume_scale, Some(1.0));

      harness.set_setting("notificationVolume", SettingValue::Number(35.0));
      let updated = harness
         .host()
         .notification_volume_scale
         .expect("updated scale");
      assert!((updated - 0.35).abs() < 1.0e-6);

      harness.set_setting("unrelated", SettingValue::Number(0.0));
      let unchanged = harness
         .host()
         .notification_volume_scale
         .expect("unrelated key must not alter scale");
      assert!((unchanged - 0.35).abs() < 1.0e-6);

      harness.set_setting("notificationVolume", SettingValue::Number(999.0));
      assert_eq!(harness.host().notification_volume_scale, Some(1.0));

      harness.disable();
      assert_eq!(harness.host().notification_volume_scale, None);
   }

   #[test]
   fn enable_fails_without_sound_grant() {
      let mut harness = TestHarness::<NotificationVolumePlugin>::with_host(MockHost::empty());
      assert!(harness.enable().is_err());
      assert_eq!(harness.host().notification_volume_scale, None);
      assert_eq!(harness.host().permission_denials, vec![
         "host-voice::set-notification-volume-scale"
      ]);
   }
}
