//! Unit tests for `AlwaysTrust` manifest parity, policy toggles, and URL safety
//! guards.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   ImplementedHooks,
   OpenUrlRequest,
   SettingKind,
   SettingValue,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use crate::{
   AlwaysTrust,
   AlwaysTrustSettings,
   build_url_confirm_policy,
   should_skip_file_popup,
};

#[test]
fn manifest_matches_catalog_and_least_privilege_grants() {
   let m = AlwaysTrust::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "alwaysTrust");
   assert_eq!(m.base.name, "AlwaysTrust");
   assert_eq!(
      m.base.description,
      "Removes the annoying untrusted domain and suspicious file popup"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::OpenUrl, GrantV2::ClientPolicy]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);

   assert_eq!(m.base.settings.len(), 2);
   let domain = &m.base.settings[0];
   assert_eq!(domain.key, "domain");
   assert_eq!(domain.label, "Domain");
   assert_eq!(
      domain.description,
      "Remove the untrusted domain popup when opening links"
   );
   assert_eq!(domain.kind, SettingKind::Bool(true));
   assert!(domain.requires_restart);

   let file = &m.base.settings[1];
   assert_eq!(file.key, "file");
   assert_eq!(file.label, "File");
   assert_eq!(
      file.description,
      "Remove the 'Potentially Dangerous Download' popup when opening links"
   );
   assert_eq!(file.kind, SettingKind::Bool(true));
   assert!(file.requires_restart);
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
fn toggling_domain_keeps_url_confirm_policy_disabled_and_file_isolated() {
   let mut harness = TestHarnessV2::<AlwaysTrust>::new();
   harness.enable().expect("enable");

   harness.set_setting("domain", SettingValue::Bool(false));
   assert_eq!(harness.host().url_confirm_policy, None);
   assert!(harness.plugin().file_suppression_enabled());

   harness.set_setting("file", SettingValue::Bool(false));
   assert_eq!(harness.host().url_confirm_policy, None);
   assert_eq!(harness.host().wave3_client_policy, Some((0, None, None)));
   assert!(!harness.plugin().file_suppression_enabled());

   harness.set_setting("domain", SettingValue::Bool(true));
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
fn domain_true_with_file_false_sets_zero_policy_bits_and_no_url_confirm() {
   let mut host = MockHostV2::for_plugin::<AlwaysTrust>();
   host
      .v1
      .settings
      .insert("domain".to_owned(), SettingValue::Bool(true));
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
fn enable_respects_preconfigured_false_domain_setting() {
   let mut host = MockHostV2::for_plugin::<AlwaysTrust>();
   host
      .v1
      .settings
      .insert("domain".to_owned(), SettingValue::Bool(false));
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
fn enable_fails_gracefully_without_open_url_grant() {
   let host = MockHostV2::empty();
   let mut harness = TestHarnessV2::<AlwaysTrust>::with_host(host);
   assert!(harness.enable().is_err());
   assert!(!harness.plugin().file_suppression_enabled());
}

#[test]
fn policy_builder_returns_none_until_link_open_hook_exists() {
   assert_eq!(
      build_url_confirm_policy(AlwaysTrustSettings {
         domain: true,
         file:   false,
      }),
      None
   );
   assert_eq!(
      build_url_confirm_policy(AlwaysTrustSettings {
         domain: true,
         file:   true,
      }),
      None
   );
   assert_eq!(
      build_url_confirm_policy(AlwaysTrustSettings {
         domain: false,
         file:   true,
      }),
      None
   );
}

#[test]
fn file_popup_guard_blocks_dangerous_schemes_and_local_hosts() {
   let req = |url: &str, scheme: &str, host: Option<&str>| {
      OpenUrlRequest {
         url:    url.to_owned(),
         scheme: scheme.to_owned(),
         host:   host.map(str::to_owned),
      }
   };

   assert!(should_skip_file_popup(
      &req(
         "https://example.com/archive.zip",
         "https",
         Some("example.com")
      ),
      true
   ));
   assert!(!should_skip_file_popup(
      &req(
         "https://example.com/archive.zip",
         "https",
         Some("example.com")
      ),
      false
   ));
   assert!(!should_skip_file_popup(
      &req(
         "http://example.com/archive.zip",
         "http",
         Some("example.com")
      ),
      true
   ));
   assert!(!should_skip_file_popup(
      &req("file:///etc/passwd", "file", None),
      true
   ));
   assert!(!should_skip_file_popup(
      &req("javascript:alert(1)", "javascript", None),
      true
   ));
   assert!(!should_skip_file_popup(
      &req("https://localhost/setup.exe", "https", Some("localhost")),
      true
   ));
   assert!(!should_skip_file_popup(
      &req(
         "https://printer.local/fw.bin",
         "https",
         Some("printer.local")
      ),
      true
   ));
   assert!(!should_skip_file_popup(
      &req(
         "https://user@example.com/a.zip",
         "https",
         Some("example.com")
      ),
      true
   ));
   assert!(!should_skip_file_popup(
      &req("https://example.com\\evil", "https", Some("example.com")),
      true
   ));
   assert!(!should_skip_file_popup(
      &req("https://example.com/\nfoo", "https", Some("example.com")),
      true
   ));
}
