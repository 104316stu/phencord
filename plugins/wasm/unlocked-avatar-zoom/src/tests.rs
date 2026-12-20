//! Unit tests for `unlockedAvatarZoom`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{GrantV2, SettingKind, SettingValue};

use crate::{
    zoom_multiplier_to_x100, UnlockedAvatarZoomPlugin, POLICY_UNLOCKED_AVATAR_ZOOM,
};

#[test]
fn manifest_matches_catalog_and_grants() {
    let m = UnlockedAvatarZoomPlugin::manifest_v2();
    assert_eq!(m.base.id, "unlockedAvatarZoom");
    assert_eq!(m.base.name, "UnlockedAvatarZoom");
    assert_eq!(
        m.base.description,
        "Allows you to zoom in further in the image crop tool when changing your avatar"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Media", "Utility"]);
    assert!(!m.base.default_enabled);
    assert!(m.base.requires_restart);
    assert!(m.base.needs.is_empty());
    assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
    assert_eq!(POLICY_UNLOCKED_AVATAR_ZOOM, 1 << 5);
    assert_eq!(m.base.settings.len(), 1);
    let s = &m.base.settings[0];
    assert_eq!(s.key, "zoomMultiplier");
    assert_eq!(s.label, "Zoom Multiplier");
    assert_eq!(s.description, "Zoom multiplier");
    assert!(!s.requires_restart);
    match &s.kind {
        SettingKind::Number(range) => {
            assert_eq!(range.default_val, 4.0);
            assert_eq!(range.min, 1.0);
            assert_eq!(range.max, 16.0);
            assert_eq!(range.step, 0.5);
            assert_eq!(range.unit, "x");
        }
        other => panic!("expected Number setting, got {other:?}"),
    }
}

#[test]
fn zoom_multiplier_clamps_non_finite_and_bounds() {
    assert_eq!(zoom_multiplier_to_x100(1.0), 100);
    assert_eq!(zoom_multiplier_to_x100(4.0), 400);
    assert_eq!(zoom_multiplier_to_x100(4.55), 455);
    assert_eq!(zoom_multiplier_to_x100(16.0), 1600);
    assert_eq!(zoom_multiplier_to_x100(999.0), 1600);
    assert_eq!(zoom_multiplier_to_x100(-5.0), 100);
    assert_eq!(zoom_multiplier_to_x100(f64::NAN), 100);
    assert_eq!(zoom_multiplier_to_x100(f64::NEG_INFINITY), 100);
    assert_eq!(zoom_multiplier_to_x100(f64::INFINITY), 1600);
}

#[test]
fn enable_live_update_and_disable_sync_policy() {
    let mut h = TestHarnessV2::<UnlockedAvatarZoomPlugin>::new();
    h.enable().unwrap();
    assert!(h.plugin().is_active());
    assert_eq!(h.plugin().current_zoom_x100(), 400);
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_UNLOCKED_AVATAR_ZOOM, Some(400), None))
    );

    h.set_setting("zoomMultiplier", SettingValue::Number(8.5));
    assert_eq!(h.plugin().current_zoom_x100(), 850);
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_UNLOCKED_AVATAR_ZOOM, Some(850), None))
    );

    h.set_setting("zoomMultiplier", SettingValue::Number(f64::NAN));
    assert_eq!(h.plugin().current_zoom_x100(), 100);
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_UNLOCKED_AVATAR_ZOOM, Some(100), None))
    );

    h.set_setting("zoomMultiplier", SettingValue::Number(42.0));
    assert_eq!(h.plugin().current_zoom_x100(), 1600);

    h.disable();
    assert!(!h.plugin().is_active());
    assert_eq!(h.plugin().current_zoom_x100(), 100);
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_fails_without_client_policy_grant() {
    let mut h = TestHarnessV2::<UnlockedAvatarZoomPlugin>::with_host(MockHostV2::empty());
    assert!(h.enable().is_err());
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, None);
}
