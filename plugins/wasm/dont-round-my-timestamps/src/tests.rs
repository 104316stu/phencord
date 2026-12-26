//! Unit tests for `DontRoundMyTimestamps`.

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
   DontRoundMyTimestamps,
   POLICY_FLOOR_RELATIVE_TIME,
};

#[test]
fn manifest_matches_catalog_metadata() {
   let m = DontRoundMyTimestamps::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "dontRoundMyTimestamps");
   assert_eq!(m.base.name, "DontRoundMyTimestamps");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Appearance", "Utility"]);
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
fn enable_sets_policy_bit_and_disable_clears_it() {
   let mut h = TestHarnessV2::<DontRoundMyTimestamps>::new();
   assert!(!h.plugin().is_enabled());
   assert_eq!(h.host().wave3_client_policy, None);

   h.enable().expect("enable should succeed");
   assert!(h.plugin().is_enabled());
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_FLOOR_RELATIVE_TIME, None, None))
   );
   assert_eq!(POLICY_FLOOR_RELATIVE_TIME, 1 << 29);

   h.disable();
   assert!(!h.plugin().is_enabled());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_fails_without_client_policy_grant() {
   let mut h = TestHarnessV2::<DontRoundMyTimestamps>::with_host(MockHostV2::empty());
   assert!(h.enable().is_err());
   assert!(!h.plugin().is_enabled());
   assert!(
      h.host()
         .permission_denials_v2
         .iter()
         .any(|op| op == "set_wave3_client_policy")
   );
}
