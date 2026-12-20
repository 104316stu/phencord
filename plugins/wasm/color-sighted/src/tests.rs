//! Unit tests for `ColorSighted`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{Grant, GrantV2, ImplementedHooks};

use crate::{ColorSighted, COLOR_SIGHTED_CSS, POLICY_COLOR_SIGHTED};

#[test]
fn manifest_matches_catalog_metadata() {
    let m = ColorSighted::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "colorSighted");
    assert_eq!(m.base.name, "ColorSighted");
    assert_eq!(
        m.base.description,
        "Removes the colorblind-friendly icons from statuses, just like 2015-2017 Discord"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Appearance", "Accessibility"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert!(m.base.dependencies.is_empty());
    assert_eq!(m.base.needs, vec![Grant::DynamicTheme]);
    assert!(m.base.settings.is_empty());
    assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
    assert!(m.gateway_events.is_empty());
    assert_eq!(m.hooks, ImplementedHooks::EMPTY);
}

#[test]
fn enable_sets_policy_and_css_and_disable_clears_both() {
    let mut h = TestHarnessV2::<ColorSighted>::new();

    h.enable().expect("enable should succeed");
    assert!(h.plugin().is_enabled());
    assert_eq!(POLICY_COLOR_SIGHTED, 1 << 6);
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_COLOR_SIGHTED, None, None))
    );
    let css = h.host().v1.css.as_deref().expect("css should be set");
    assert_eq!(css, COLOR_SIGHTED_CSS);
    assert!(css.contains("--status-positive: #23a55a;"));
    assert!(css.contains("--status-warning: #f0b232;"));
    assert!(css.contains("--status-danger: #f23f43;"));
    assert!(css.contains("--status-offline: #80848e;"));
    assert!(css.contains("--phencord-status-mask: none;"));

    h.disable();
    assert!(!h.plugin().is_enabled());
    assert_eq!(h.host().v1.css, None);
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_rolls_back_policy_when_dynamic_theme_grant_missing() {
    let mut h = TestHarnessV2::<ColorSighted>::with_host(MockHostV2::new(
        [],
        [GrantV2::ClientPolicy],
    ));

    assert!(h.enable().is_err());
    assert!(!h.plugin().is_enabled());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
    assert_eq!(h.host().v1.css, None);
}
