//! Unit tests for `pictureInPicture`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{Grant, GrantV2, SettingKind, SettingValue};

use crate::{build_css, PictureInPicturePlugin, POLICY_PICTURE_IN_PICTURE};

#[test]
fn manifest_matches_catalog_and_grants() {
    let m = PictureInPicturePlugin::manifest_v2();
    assert_eq!(m.base.id, "pictureInPicture");
    assert_eq!(m.base.name, "PictureInPicture");
    assert_eq!(
        m.base.description,
        "Adds picture in picture to videos (next to the Download button)"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Media", "Utility"]);
    assert!(!m.base.default_enabled);
    assert!(m.base.requires_restart);
    assert_eq!(m.base.needs, vec![Grant::DynamicTheme]);
    assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
    assert_eq!(POLICY_PICTURE_IN_PICTURE, 1 << 2);
    assert_eq!(m.base.settings.len(), 1);
    let s = &m.base.settings[0];
    assert_eq!(s.key, "loop");
    assert_eq!(s.label, "Loop");
    assert_eq!(s.description, "Whether to make the PiP video loop or not");
    assert!(!s.requires_restart);
    assert_eq!(s.kind, SettingKind::Bool(true));
}

#[test]
fn enable_updates_policy_setting_and_disable_clears() {
    let mut h = TestHarnessV2::<PictureInPicturePlugin>::new();
    h.enable().unwrap();
    assert!(h.plugin().is_active());
    assert!(h.plugin().loop_video());
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_PICTURE_IN_PICTURE, None, None))
    );
    assert_eq!(h.host().v1.css.as_deref(), Some(build_css(true)));

    h.set_setting("loop", SettingValue::Bool(false));
    assert!(!h.plugin().loop_video());
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_PICTURE_IN_PICTURE, None, None))
    );
    assert_eq!(h.host().v1.css.as_deref(), Some(build_css(false)));

    h.set_setting("unrelated", SettingValue::Bool(true));
    assert!(!h.plugin().loop_video());

    h.disable();
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
    assert_eq!(h.host().v1.css, None);
}

#[test]
fn enable_rolls_back_policy_when_css_grant_missing() {
    let host = MockHostV2::new([], [GrantV2::ClientPolicy]);
    let mut h = TestHarnessV2::<PictureInPicturePlugin>::with_host(host);
    assert!(h.enable().is_err());
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_fails_without_client_policy_grant() {
    let host = MockHostV2::new([Grant::DynamicTheme], []);
    let mut h = TestHarnessV2::<PictureInPicturePlugin>::with_host(host);
    assert!(h.enable().is_err());
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, None);
    assert_eq!(h.host().v1.css, None);
}
