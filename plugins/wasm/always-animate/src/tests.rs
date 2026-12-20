//! Unit tests for `alwaysAnimate`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   ImplementedHooks,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use crate::{
   AlwaysAnimatePlugin,
   POLICY_ALWAYS_ANIMATE,
};

#[test]
fn manifest_matches_catalog_metadata() {
   let m = AlwaysAnimatePlugin::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "alwaysAnimate");
   assert_eq!(m.base.name, "AlwaysAnimate");
   assert_eq!(m.base.description, "Animates anything that can be animated");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Appearance", "Fun"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert!(m.base.needs.is_empty());
   assert!(m.base.settings.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);
}

#[test]
fn enable_sets_bit_16_and_disable_clears_policy() {
   let mut h = TestHarnessV2::<AlwaysAnimatePlugin>::new();
   assert!(!h.plugin().is_enabled());
   assert_eq!(POLICY_ALWAYS_ANIMATE, 1 << 16);

   h.enable().expect("enable should succeed");
   assert!(h.plugin().is_enabled());
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_ALWAYS_ANIMATE, None, None))
   );

   h.disable();
   assert!(!h.plugin().is_enabled());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_fails_closed_without_client_policy_grant() {
   let mut h = TestHarnessV2::<AlwaysAnimatePlugin>::with_host(MockHostV2::new([], []));
   assert!(h.enable().is_err());
   assert!(!h.plugin().is_enabled());
   assert_eq!(h.host().wave3_client_policy, None);
}
