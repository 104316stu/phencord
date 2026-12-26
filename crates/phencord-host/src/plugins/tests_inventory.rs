//! Unit tests for the host-resident inventory, schema validation, dependencies,
//! legacy aliases, and plugins that were removed.

use std::collections::HashSet;

use phencord_common::PhencordConfig;

use super::*;
use crate::plugins::api::{
   ALL_PLUGIN_TAGS,
   SettingKind,
};

/// Plugins that were removed because Discord Phoenix has no web page for them
/// to work on, or has the feature itself. Settings files still name them, so an
/// id must not be used for another plugin.
pub(crate) const REMOVED_IDS: &[&str] = &[
   "addAttachments",
   "consoleJanitor",
   "consoleShortcuts",
   "copyUserURLs",
   "crashHandler",
   "f8break",
   "fixCodeblockGap",
   "gifProviderSwitcher",
   "noDevtoolsWarning",
   "noMiddleClickPaste",
   "noOnboardingDelay",
   "permissionFreeWill",
   "reactErrorDecoder",
   "spotifyCrack",
   "themeAttributes",
];

#[test]
fn only_fakenitro_and_the_embeds_are_native_and_have_a_valid_schema() {
   let native = all_native_specs();
   let all = all_specs_including_fakenitro();

   let ids: Vec<&str> = all.iter().map(|spec| spec.id).collect();
   assert_eq!(ids, [
      "fakeNitro",
      "fixSpotifyEmbeds.desktop",
      "betterYoutubeEmbeds.desktop"
   ]);
   assert_eq!(native.len(), 2);

   let mut seen_ids = HashSet::with_capacity(all.len());
   let mut duplicate_ids = Vec::new();
   let mut empty_metadata = Vec::new();
   let mut invalid_tags = Vec::new();
   let mut invalid_settings = Vec::new();
   let mut visibility_errors = Vec::new();
   let mut required_ids = Vec::new();
   let mut non_required_api_ids = Vec::new();

   for spec in &all {
      if !seen_ids.insert(spec.id) {
         duplicate_ids.push(spec.id);
      }
      if spec.id.trim().is_empty()
         || spec.name.trim().is_empty()
         || spec.description.trim().is_empty()
      {
         empty_metadata.push(format!(
            "id={:?} name={:?} desc_empty={}",
            spec.id,
            spec.name,
            spec.description.trim().is_empty()
         ));
      }
      assert!(
         find_spec(spec.id).is_some(),
         "find_spec failed for registered id '{}'",
         spec.id
      );

      let mut seen_tags = HashSet::new();
      for &tag in spec.tags {
         if !ALL_PLUGIN_TAGS.contains(&tag) {
            invalid_tags.push(format!("{}: invalid tag '{tag}'", spec.id));
         }
         if !seen_tags.insert(tag) {
            invalid_tags.push(format!("{}: duplicate tag '{tag}'", spec.id));
         }
      }

      let mut seen_setting_keys = HashSet::new();
      for setting in spec.settings {
         if setting.key.trim().is_empty() || setting.label.trim().is_empty() {
            invalid_settings.push(format!(
               "{}: setting with empty key/label (key={:?}, label={:?})",
               spec.id, setting.key, setting.label
            ));
         }
         if !seen_setting_keys.insert(setting.key) {
            invalid_settings.push(format!(
               "{}: duplicate setting key '{}'",
               spec.id, setting.key
            ));
         }
         match setting.kind {
            SettingKind::Select { default, options } => {
               if options.is_empty() {
                  invalid_settings.push(format!(
                     "{}.{}: Select has empty options",
                     spec.id, setting.key
                  ));
               } else {
                  if !options.iter().any(|o| o.value == default) {
                     let vals: Vec<&str> = options.iter().map(|o| o.value).collect();
                     invalid_settings.push(format!(
                        "{}.{}: Select default {:?} not in options {:?}",
                        spec.id, setting.key, default, vals
                     ));
                  }
                  let mut seen_vals = HashSet::new();
                  for opt in options {
                     if opt.label.trim().is_empty() {
                        invalid_settings.push(format!(
                           "{}.{}: Select option value {:?} has empty label",
                           spec.id, setting.key, opt.value
                        ));
                     }
                     if !seen_vals.insert(opt.value) {
                        invalid_settings.push(format!(
                           "{}.{}: duplicate Select option value {:?}",
                           spec.id, setting.key, opt.value
                        ));
                     }
                  }
               }
            },
            SettingKind::Number {
               default,
               min,
               max,
               step,
               ..
            } => {
               if !default.is_finite()
                  || !min.is_finite()
                  || !max.is_finite()
                  || !step.is_finite()
                  || min > max
                  || default < min
                  || default > max
                  || step < 0.0
               {
                  invalid_settings.push(format!(
                            "{}.{}: Number out of bounds (default={default}, min={min}, max={max}, step={step})",
                            spec.id, setting.key
                        ));
               }
            },
            SettingKind::Bool { .. } | SettingKind::String { .. } => {},
         }
      }

      if spec.required {
         required_ids.push(spec.id);
         if spec.hidden || !spec.default_enabled {
            visibility_errors.push(format!(
                    "{}: required plugin must have hidden=false, default_enabled=true (got hidden={}, default_enabled={})",
                    spec.id, spec.hidden, spec.default_enabled
                ));
         }
      } else if spec.id.starts_with("_api/") {
         non_required_api_ids.push(spec.id);
         if !spec.hidden || spec.default_enabled {
            visibility_errors.push(format!(
                    "{}: non-required _api/* plugin must have hidden=true, default_enabled=false (got hidden={}, default_enabled={})",
                    spec.id, spec.hidden, spec.default_enabled
                ));
         }
      } else if spec.id != FAKENITRO_SPEC.id && spec.default_enabled {
         visibility_errors.push(format!(
            "{}: non-required user plugin should default to disabled",
            spec.id
         ));
      }
   }

   assert!(
      duplicate_ids.is_empty(),
      "duplicate plugin IDs: {duplicate_ids:?}"
   );
   assert!(
      empty_metadata.is_empty(),
      "empty plugin metadata: {empty_metadata:#?}"
   );
   assert!(invalid_tags.is_empty(), "invalid tags: {invalid_tags:#?}");
   assert!(
      invalid_settings.is_empty(),
      "invalid settings schema:\n{}",
      invalid_settings.join("\n")
   );
   assert!(
      visibility_errors.is_empty(),
      "visibility/required invariants failed:\n{}",
      visibility_errors.join("\n")
   );
   assert_eq!(
      required_ids.len(),
      0,
      "expected zero required plugins in registry, got {}: {:?}",
      required_ids.len(),
      required_ids
   );
   assert_eq!(
      non_required_api_ids.len(),
      0,
      "expected zero _api/* pseudo-plugins in registry, got {}: {:?}",
      non_required_api_ids.len(),
      non_required_api_ids
   );
}

#[test]
fn inventory_all_plugin_dependencies_resolve_via_find_spec() {
   let mut unresolved_deps = Vec::new();
   for spec in all_specs_including_fakenitro() {
      for &dep in spec.dependencies {
         if find_spec(dep).is_none() {
            unresolved_deps.push(format!("{} -> {:?}", spec.id, dep));
         }
      }
   }
   assert!(
      unresolved_deps.is_empty(),
      "unresolved plugin dependencies (must use canonical IDs like `_api/...` so `compute_desired_active` resolves them):\n{}",
      unresolved_deps.join("\n")
   );
}

#[test]
fn legacy_aliases_resolve_cleanly_in_canonical_id_find_spec_and_is_enabled() {
   assert_eq!(canonical_plugin_id("fakenitro"), "fakeNitro");
   assert_eq!(canonical_plugin_id("message-logger"), "messageLogger");
   assert_eq!(canonical_plugin_id("no-telemetry"), "noTrack");
   assert_eq!(canonical_plugin_id("_core/noTrack"), "noTrack");
   assert_eq!(canonical_plugin_id("silent-typing"), "silentTyping");
   assert_eq!(canonical_plugin_id("clearURLs"), "clearURLs");

   let fn_spec = find_spec("fakenitro").expect("fakenitro alias");
   assert_eq!(fn_spec.id, "fakeNitro");
   assert!(find_spec("no-telemetry").is_none());
   assert!(find_spec("_core/noTrack").is_none());
   assert!(find_spec("startupTimings").is_none());
   assert!(find_spec("message-logger").is_none());
   assert!(find_spec("silent-typing").is_none());

   let mut cfg = PhencordConfig::default();
   cfg.plugins.clear();

   // FakeNitro honors `cfg.fake_nitro.enabled`.
   cfg.fake_nitro.enabled = true;
   assert!(is_enabled(&cfg, fn_spec));
   cfg.fake_nitro.enabled = false;
   assert!(!is_enabled(&cfg, fn_spec));
}

#[test]
fn fakenitro_works_and_removed_plugins_stay_out_of_the_registry() {
   use super::tests_lifecycle::TestEnvGuard;

   let _env = TestEnvGuard::acquire();

   // Spot-check the sole host-resident native plugin after core/api cleanup.
   for id in ["fakeNitro", "fakenitro"] {
      assert_eq!(
         plugin_support(id),
         PluginSupport::Native,
         "{id} should be Native"
      );
      assert!(plugin_support(id).is_working());
      assert!(plugin_support(id).card_badge().is_none());
      assert!(plugin_support(id).modal_notice().is_none());
   }

   // Retired native/pseudo-plugin IDs and Wave 3 WASM-migrated IDs must not
   // remain in the native registry.
   for id in [
      "noF1",
      "openInApp",
      "spotifyControls",
      "silentTyping",
      "startupTimings",
      "biggerStreamPreview",
      "callTimer",
      "colorSighted",
      "dearrow",
      "expressionManager",
      "greetStickerPicker",
      "noProfileThemes",
      "translate",
      "unlockedAvatarZoom",
      "_core/accessGate",
      "_core/settings",
      "_core/noTrack",
      "_core/supportHelper",
   ]
   .iter()
   .chain(REMOVED_IDS)
   {
      assert!(
         find_spec(id).is_none(),
         "{id} should have been removed from native REGISTRY"
      );
   }
}

#[test]
fn retired_native_plugin_directories_are_removed() {
   let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
   for retired in [
      "catalog",
      "chat_input",
      "core_api",
      "css_theming",
      "message_pipeline",
      "network_urls",
      "notifications_state",
      "permissions_rpc_dev",
      "ui_rendering_a",
      "ui_rendering_b",
      "voice_audio",
   ] {
      assert!(
         !root.join(retired).exists(),
         "retired native plugin dir must be removed: plugins/{retired}"
      );
   }
}
