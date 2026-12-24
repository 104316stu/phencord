//! Unit tests for `mutedServersActivityBadge`.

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
   MutedServersActivityBadgePlugin,
   POLICY_MUTED_SERVERS_BADGE,
};

#[test]
fn manifest_matches_catalog_metadata() {
   let m = MutedServersActivityBadgePlugin::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "mutedServersActivityBadge");
   assert_eq!(m.base.name, "MutedServersActivityBadge");
   assert_eq!(
      m.base.description,
      "Keeps the servers activity badge visible even when server is muted."
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec![
      "Servers",
      "Appearance",
      "Activity",
      "Voice"
   ]);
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
fn enable_sets_bit_21_and_disable_clears_policy() {
   let mut h = TestHarnessV2::<MutedServersActivityBadgePlugin>::new();
   assert!(!h.plugin().is_enabled());
   assert_eq!(POLICY_MUTED_SERVERS_BADGE, 1 << 21);

   h.enable().expect("enable should succeed");
   assert!(h.plugin().is_enabled());
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_MUTED_SERVERS_BADGE, None, None))
   );

   h.disable();
   assert!(!h.plugin().is_enabled());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_fails_closed_without_client_policy_grant() {
   let mut h = TestHarnessV2::<MutedServersActivityBadgePlugin>::with_host(MockHostV2::new([], []));
   assert!(h.enable().is_err());
   assert!(!h.plugin().is_enabled());
   assert_eq!(h.host().wave3_client_policy, None);
}
