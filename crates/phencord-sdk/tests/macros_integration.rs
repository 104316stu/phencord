//! Integration tests exercising `#[phencord_sdk::plugin]` and
//! `#[derive(Settings)]`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   ABI_VERSION,
   Cx,
   Grant,
   Plugin,
   PluginError,
   PluginManifest,
   SettingKind,
   SettingValue,
   Settings,
   VoiceDecision,
   VoiceEvent,
   plugin,
   testing::TestHarness,
};

#[derive(Clone, Debug, PartialEq, Settings)]
struct MacroSettings {
   #[setting(
      label = "Only Snow",
      description = "Force snow halation",
      default = false
   )]
   #[setting(key = "onlySnow")]
   only_snow:  bool,
   #[setting(label = "Template", default = "joined", placeholder = "msg")]
   template:   String,
   #[setting(
        label = "Format",
        default = "stopwatch",
        options = [("Stopwatch", "stopwatch"), ("Human", "human")]
    )]
   format:     String,
   #[setting(
      label = "Multiplier",
      default = 2.0,
      min = 1.0,
      max = 5.0,
      step = 0.5,
      unit = "x"
   )]
   multiplier: f64,
   #[setting(label = "Scale", default = 0.5, min = 0.0, max = 1.0, step = 0.1)]
   scale:      f32,
   #[setting(label = "Offset", default = -1, min = -10, max = 10, step = 1)]
   offset:     i64,
   #[setting(
      label = "Percent",
      default = 100,
      min = 0,
      max = 100,
      step = 5,
      unit = "%"
   )]
   percent:    u32,
}

#[plugin(
    id = "macroDemo",
    name = "Macro Demo",
    description = "Verifies proc-macro manifest and settings generation.",
    authors = ["Phencord"],
    tags = ["Voice", "Utility"],
    default_enabled = false,
    deps = ["_api/memberListDecorators"],
    needs = [VoiceVolume, "sound"],
)]
#[derive(Default)]
struct MacroDemo;

impl Plugin for MacroDemo {
   type Settings = MacroSettings;

   fn manifest() -> PluginManifest {
      MacroDemo::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      let multiplier = cx.settings().multiplier;
      cx.voice().set_volume_boost(Some(multiplier))?;
      Ok(())
   }

   fn on_setting_changed(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      key: &str,
      _value: &SettingValue,
   ) {
      if key == "multiplier" {
         let multiplier = cx.settings().multiplier;
         let _ = cx.voice().set_volume_boost(Some(multiplier));
      }
   }

   fn on_voice_event(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      event: &VoiceEvent,
   ) -> VoiceDecision {
      match event {
         VoiceEvent::VoiceVolume(v) => VoiceDecision::Volume(v * cx.settings().scale),
         _ => VoiceDecision::Pass,
      }
   }
}

#[test]
fn macro_manifest_and_settings_schema_match_declarations() {
   let manifest = <MacroDemo as Plugin>::manifest();
   assert_eq!(manifest.abi_version, ABI_VERSION);
   assert_eq!(manifest.id, "macroDemo");
   assert_eq!(manifest.name, "Macro Demo");
   assert_eq!(
      manifest.description,
      "Verifies proc-macro manifest and settings generation."
   );
   assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
   assert_eq!(manifest.authors, vec!["Phencord"]);
   assert_eq!(manifest.tags, vec!["Voice", "Utility"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert_eq!(manifest.dependencies, vec!["_api/memberListDecorators"]);
   assert_eq!(manifest.needs, vec![Grant::VoiceVolume, Grant::Sound]);
   assert_eq!(manifest.settings.len(), 7);
   assert_eq!(manifest.settings[0].key, "onlySnow");
   assert_eq!(manifest.settings[0].description, "Force snow halation");
   assert!(matches!(
      manifest.settings[0].kind,
      SettingKind::Bool(false)
   ));
   assert!(matches!(manifest.settings[2].kind, SettingKind::Select(_)));
   assert!(matches!(manifest.settings[3].kind, SettingKind::Number(_)));
}

#[test]
fn macro_settings_clamp_and_fallback_through_harness() {
   let mut harness = TestHarness::<MacroDemo>::new();
   harness.host_mut().set_bool("onlySnow", true);
   harness.host_mut().set_string("format", "unknown");
   harness.host_mut().set_number("multiplier", 99.0);
   harness.host_mut().set_number("scale", -5.0);
   harness.host_mut().set_number("offset", 42.4);
   harness.host_mut().set_number("percent", 50.6);

   harness.enable().expect("enable macro demo");
   assert_eq!(harness.host().volume_boost, Some(5.0));
   assert_eq!(
      harness.dispatch_voice(&VoiceEvent::VoiceVolume(100.0)),
      VoiceDecision::Volume(0.0)
   );

   let loaded = MacroSettings::load(harness.host());
   assert!(loaded.only_snow);
   assert_eq!(loaded.template, "joined");
   assert_eq!(loaded.format, "stopwatch");
   assert_eq!(loaded.multiplier, 5.0);
   assert_eq!(loaded.scale, 0.0);
   assert_eq!(loaded.offset, 10);
   assert_eq!(loaded.percent, 51);
}
