//! Unit tests for `AlwaysTrust` manifest parity and policy toggles.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   ImplementedHooks,
   SettingKind,
   SettingValue,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use crate::AlwaysTrust;

#[test]
fn manifest_matches_catalog_and_least_privilege_grants() {
   let m = AlwaysTrust::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "alwaysTrust");
   assert_eq!(m.base.name, "AlwaysTrust");
   assert_eq!(
      m.base.description,
      "Skips Discord's 'Potentially Dangerous Download' popup"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);

   assert_eq!(m.base.settings.len(), 1);
   let file = &m.base.settings[0];
   assert_eq!(file.key, "file");
   assert_eq!(file.label, "File");
   assert_eq!(
      file.description,
      "Remove the 'Potentially Dangerous Download' popup when opening links"
   );
   assert_eq!(file.kind, SettingKind::Bool(true));
   assert!(!file.requires_restart);
}

#[test]
fn enable_pushes_file_policy_only_and_disable_clears_it() {
   let mut harness = TestHarnessV2::<AlwaysTrust>::new();
   harness.enable().expect("enable");
   assert_eq!(harness.host().url_confirm_policy, None);
   assert!(harness.plugin().file_suppression_enabled());
   assert_eq!(
      harness.host().wave3_client_policy,
      Some((1 << 0, None, None))
   );
   assert!(!harness.host().url_intercept);

   harness.disable();
   assert_eq!(harness.host().url_confirm_policy, None);
   assert_eq!(harness.host().wave3_client_policy, Some((0, None, None)));
   assert!(!harness.plugin().file_suppression_enabled());
}

#[test]
fn toggling_file_updates_policy_live_and_ignores_unknown_keys() {
   let mut harness = TestHarnessV2::<AlwaysTrust>::new();
   harness.enable().expect("enable");

   harness.set_setting("domain", SettingValue::Bool(false));
   assert_eq!(
      harness.host().wave3_client_policy,
      Some((1 << 0, None, None))
   );
   assert!(harness.plugin().file_suppression_enabled());

   harness.set_setting("file", SettingValue::Bool(false));
   assert_eq!(harness.host().url_confirm_policy, None);
   assert_eq!(harness.host().wave3_client_policy, Some((0, None, None)));
   assert!(!harness.plugin().file_suppression_enabled());

   harness.set_setting("file", SettingValue::Bool(true));
   assert_eq!(
      harness.host().wave3_client_policy,
      Some((1 << 0, None, None))
   );
   assert!(harness.plugin().file_suppression_enabled());
}

#[test]
fn preconfigured_false_file_setting_sets_zero_policy_bits() {
   let mut host = MockHostV2::for_plugin::<AlwaysTrust>();
   host
      .v1
      .settings
      .insert("file".to_owned(), SettingValue::Bool(false));

   let mut harness = TestHarnessV2::<AlwaysTrust>::with_host(host);
   harness.enable().expect("enable");
   assert_eq!(harness.host().url_confirm_policy, None);
   assert_eq!(harness.host().wave3_client_policy, Some((0, None, None)));
   assert!(!harness.plugin().file_suppression_enabled());
}

#[test]
fn enable_fails_gracefully_without_client_policy_grant() {
   let host = MockHostV2::empty();
   let mut harness = TestHarnessV2::<AlwaysTrust>::with_host(host);
   assert!(harness.enable().is_err());
   assert!(!harness.plugin().file_suppression_enabled());
}
