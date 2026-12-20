//! Unit tests for `oneko`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::GrantV2;

use crate::{OnekoPlugin, DEFAULT_SPEED};

#[test]
fn manifest_matches_catalog() {
    let m = OnekoPlugin::manifest_v2();
    assert_eq!(m.base.id, "oneko");
    assert_eq!(m.base.name, "oneko");
    assert_eq!(m.base.description, "cat follow mouse (real)");
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Fun", "Appearance"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert!(m.base.needs.is_empty());
    assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
    assert!(m.base.settings.is_empty());
}

#[test]
fn enable_and_disable_use_default_speed() {
    let mut h = TestHarnessV2::<OnekoPlugin>::new();
    h.enable().unwrap();
    assert!(h.plugin().is_active());
    assert_eq!(h.host().oneko_config, Some((true, DEFAULT_SPEED)));

    h.disable();
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().oneko_config, Some((false, DEFAULT_SPEED)));
}

#[test]
fn enable_fails_without_client_policy_grant() {
    let mut h = TestHarnessV2::<OnekoPlugin>::with_host(MockHostV2::empty());
    assert!(h.enable().is_err());
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().oneko_config, None);
}
