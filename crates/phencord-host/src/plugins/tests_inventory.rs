//! Unit tests for the host-resident + catalog inventory, schema validation,
//! dependencies, and legacy aliases.

use std::collections::HashSet;

use phencord_common::PhencordConfig;

use super::*;
use crate::plugins::api::{
   ALL_PLUGIN_TAGS,
   SettingKind,
};

#[test]
fn inventory_has_25_host_entries_and_valid_schema() {
   let native = all_native_specs();
   let all = all_specs_including_fakenitro();

   assert_eq!(
      all.len(),
      25,
      "expected 25 host entries (1 FakeNitro + 23 user catalog + 1 hidden noMiddleClickPaste), got {}",
      all.len()
   );
   assert_eq!(native.len(), 24);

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
fn plugin_support_lists_are_valid_disjoint_and_accurate() {
   use std::collections::HashMap;

   use super::{
      support::{
         NOT_YET_WORKING_IDS,
         UNSUPPORTED_ON_PHOENIX_IDS,
      },
      tests_lifecycle::TestEnvGuard,
   };
   use crate::plugins::api::PluginSpec;

   let _env = TestEnvGuard::acquire();

   let all = all_specs_including_fakenitro();
   let by_id: HashMap<&str, &PluginSpec> = all.iter().map(|s| (s.id, *s)).collect();

   let mut seen = HashSet::new();
   for &id in UNSUPPORTED_ON_PHOENIX_IDS {
      let spec = by_id
         .get(id)
         .unwrap_or_else(|| panic!("unknown plugin id in UNSUPPORTED_ON_PHOENIX_IDS: {id}"));
      assert!(
         !spec.required && !spec.hidden,
         "unexpected core/hidden id {id}"
      );
      assert!(
         seen.insert(id),
         "duplicate plugin id in support lists: {id}"
      );
      assert_eq!(plugin_support(id), PluginSupport::UnsupportedOnPhoenix);
      assert!(!plugin_support(id).is_working());
      assert!(plugin_support(id).card_badge().is_some());
      assert!(plugin_support(id).modal_notice().is_some());
   }

   for &id in NOT_YET_WORKING_IDS {
      let spec = by_id
         .get(id)
         .unwrap_or_else(|| panic!("unknown plugin id in NOT_YET_WORKING_IDS: {id}"));
      assert!(!spec.hidden, "a hidden plugin has no card to mark: {id}");
      assert!(
         seen.insert(id),
         "duplicate/overlapping plugin id in support lists: {id}"
      );
      assert_eq!(plugin_support(id), PluginSupport::NotYetWorking);
      assert!(!plugin_support(id).is_working());
      assert_eq!(plugin_support(id).card_badge(), Some("Not working yet"));
      assert!(plugin_support(id).modal_notice().is_some());
   }

   for &id in super::support::BUILT_INTO_DISCORD_IDS {
      let spec = by_id
         .get(id)
         .unwrap_or_else(|| panic!("unknown plugin id in BUILT_INTO_DISCORD_IDS: {id}"));
      assert!(
         !spec.hidden && spec.capabilities.is_empty(),
         "{id} must have a card and no hooks"
      );
      assert!(
         seen.insert(id),
         "duplicate/overlapping plugin id in support lists: {id}"
      );
      assert_eq!(plugin_support(id), PluginSupport::BuiltIntoDiscord);
      assert!(!plugin_support(id).is_working());
      assert_eq!(plugin_support(id).card_badge(), Some("Built into Discord"));
   }
   // Reclassified Wave 3 findings: Discord already saves voice messages and
   // renders onboarding with zero click delay; cross-origin WebView embeds are
   // unsupported on Phoenix.
   assert_eq!(
      plugin_support("voiceDownload"),
      PluginSupport::BuiltIntoDiscord
   );
   assert_eq!(
      plugin_support("noOnboardingDelay"),
      PluginSupport::BuiltIntoDiscord
   );
   assert_eq!(
      plugin_support("betterYoutubeEmbeds.desktop"),
      PluginSupport::UnsupportedOnPhoenix
   );
   assert_eq!(
      plugin_support("fixSpotifyEmbeds.desktop"),
      PluginSupport::UnsupportedOnPhoenix
   );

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

   // Hidden platform-unavailable marker stays unavailable on every platform.
   assert!(
      plugin_support("noMiddleClickPaste").is_unavailable_on_platform(),
      "noMiddleClickPaste should be unavailable on this platform"
   );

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
      "greetStickerPicker",
      "noProfileThemes",
      "shikiCodeblocks.desktop",
      "translate",
      "unlockedAvatarZoom",
      "_core/accessGate",
      "_core/settings",
      "_core/noTrack",
      "_core/supportHelper",
   ] {
      assert!(
         !by_id.contains_key(id),
         "{id} should have been removed from native REGISTRY"
      );
   }
}
