//! Unit tests for ABI v2 manifest validation and `"phencord-manifest-v2"`
//! section embedding.

use phencord_sdk::{
   ABI_VERSION_V2,
   Grant,
   GrantV2,
   ImplementedHooks,
   PluginManifest,
   PluginManifestV2,
};

use crate::{
   package::{
      MANIFEST_V2_SECTION_NAME,
      embed_manifest_v2_section,
   },
   validate::{
      count_top_level_custom_sections,
      validate_manifest_v2,
   },
};

fn sample_v2_manifest() -> PluginManifestV2 {
   PluginManifestV2 {
      base:           PluginManifest {
         abi_version:      ABI_VERSION_V2,
         id:               "builderV2".to_owned(),
         name:             "Builder V2".to_owned(),
         version:          "0.2.0".to_owned(),
         description:      "Test".to_owned(),
         authors:          vec!["Phencord".to_owned()],
         tags:             vec!["Utility".to_owned()],
         default_enabled:  false,
         requires_restart: false,
         dependencies:     vec![],
         needs:            vec![Grant::Gateway],
         settings:         vec![],
      },
      needs_v2:       vec![GrantV2::OpenUrl, GrantV2::LocalTimezone],
      gateway_events: vec!["GUILD_MEMBER_LIST_UPDATE".to_owned()],
      hooks:          ImplementedHooks::GATEWAY_EVENT.union(ImplementedHooks::URL_EVAL),
   }
}

#[test]
fn validate_and_embed_manifest_v2_section() {
   let manifest = sample_v2_manifest();
   assert!(validate_manifest_v2(&manifest).is_ok());

   let mut bad_abi = manifest.clone();
   bad_abi.base.abi_version = 1;
   assert!(validate_manifest_v2(&bad_abi).is_err());

   let mut dup_v2 = manifest.clone();
   dup_v2.needs_v2.push(GrantV2::OpenUrl);
   assert!(validate_manifest_v2(&dup_v2).is_err());

   let mut bad_event = manifest.clone();
   bad_event.gateway_events.push("BAD_EVENT".to_owned());
   assert!(validate_manifest_v2(&bad_event).is_err());

   let mut bad_hooks = manifest.clone();
   bad_hooks.hooks = ImplementedHooks::from_bits(1 << 20);
   assert!(validate_manifest_v2(&bad_hooks).is_err());

   let empty_component = [0x00, 0x61, 0x73, 0x6D, 0x0D, 0x00, 0x01, 0x00];
   let embedded = embed_manifest_v2_section(&empty_component, &manifest).expect("embed v2");
   assert_eq!(
      count_top_level_custom_sections(&embedded, MANIFEST_V2_SECTION_NAME).unwrap(),
      1
   );
   assert!(embed_manifest_v2_section(&embedded, &manifest).is_err());

   // Cross-version duplicate section embedding must be rejected.
   let mut v1 = manifest.base.clone();
   v1.abi_version = 1;
   assert!(crate::package::embed_manifest_section(&embedded, &v1).is_err());

   // `gateway_events` without `Grant::Gateway` must be rejected.
   let mut no_gw = manifest.clone();
   no_gw.base.needs.clear();
   assert!(validate_manifest_v2(&no_gw).is_err());

   // Setting key whitespace and overlong label/description/unit parity with
   // host validator.
   let mut bad_setting = manifest.clone();
   bad_setting.base.settings.push(phencord_sdk::SettingDef {
      key:              " padded ".to_owned(),
      label:            "L".to_owned(),
      description:      "D".to_owned(),
      kind:             phencord_sdk::SettingKind::Bool(false),
      requires_restart: false,
   });
   assert!(validate_manifest_v2(&bad_setting).is_err());
   bad_setting.base.settings[0].key = "ok".to_owned();
   bad_setting.base.settings[0].label = "x".repeat(257);
   assert!(validate_manifest_v2(&bad_setting).is_err());
   bad_setting.base.settings[0].label = "L".to_owned();
   bad_setting.base.settings[0].kind =
      phencord_sdk::SettingKind::Number(phencord_sdk::NumberRange {
         default_val: 1.0,
         min:         0.0,
         max:         2.0,
         step:        1.0,
         unit:        "u".repeat(33),
      });
   assert!(validate_manifest_v2(&bad_setting).is_err());
}

#[test]
fn validate_manifest_v2_requires_gateway_event_hook_when_hooks_non_empty() {
   let mut missing_hook = sample_v2_manifest();
   missing_hook.gateway_events = vec!["READY".to_owned()];
   missing_hook.hooks = ImplementedHooks::ASYNC_CALLBACKS;
   assert!(validate_manifest_v2(&missing_hook).is_err());

   let mut with_hook = sample_v2_manifest();
   with_hook.gateway_events = vec!["READY".to_owned()];
   with_hook.hooks = ImplementedHooks::GATEWAY_EVENT.union(ImplementedHooks::ASYNC_CALLBACKS);
   assert!(validate_manifest_v2(&with_hook).is_ok());

   let mut empty_hooks = sample_v2_manifest();
   empty_hooks.gateway_events = vec!["READY".to_owned()];
   empty_hooks.hooks = ImplementedHooks::EMPTY;
   assert!(validate_manifest_v2(&empty_hooks).is_ok());
}
