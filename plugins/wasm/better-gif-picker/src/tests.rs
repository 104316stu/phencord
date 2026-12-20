//! Unit tests for `BetterGifPicker`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{GrantV2, ImplementedHooks};

use crate::{BetterGifPicker, POLICY_BETTER_GIF_PICKER};

#[test]
fn manifest_matches_catalog_metadata() {
    let m = BetterGifPicker::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "betterGifPicker");
    assert_eq!(m.base.name, "BetterGifPicker");
    assert_eq!(
        m.base.description,
        "Makes the gif picker open the favourite category by default"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Emotes", "Customisation"]);
    assert!(!m.base.default_enabled);
    assert!(m.base.requires_restart);
    assert!(m.base.dependencies.is_empty());
    assert!(m.base.needs.is_empty());
    assert!(m.base.settings.is_empty());
    assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
    assert!(m.gateway_events.is_empty());
    assert_eq!(m.hooks, ImplementedHooks::EMPTY);
}

#[test]
fn enable_sets_policy_bit_and_disable_clears_it() {
    let mut h = TestHarnessV2::<BetterGifPicker>::new();
    assert!(!h.plugin().is_enabled());
    assert_eq!(h.host().wave3_client_policy, None);

    h.enable().expect("enable should succeed");
    assert!(h.plugin().is_enabled());
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_BETTER_GIF_PICKER, None, None))
    );
    assert_eq!(POLICY_BETTER_GIF_PICKER, 1 << 1);

    h.disable();
    assert!(!h.plugin().is_enabled());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_fails_without_client_policy_grant() {
    let mut h = TestHarnessV2::<BetterGifPicker>::with_host(MockHostV2::empty());
    assert!(h.enable().is_err());
    assert!(!h.plugin().is_enabled());
    assert!(h
        .host()
        .permission_denials_v2
        .iter()
        .any(|op| op == "set_wave3_client_policy"));
}
