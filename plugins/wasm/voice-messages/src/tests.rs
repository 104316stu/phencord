//! Unit tests for `voiceMessages`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{Grant, GrantV2, SettingKind, SettingValue};

use crate::{build_css, VoiceMessagesPlugin, VoiceMessagesSettings, POLICY_VOICE_MESSAGES};

#[test]
fn manifest_matches_catalog_and_grants() {
    let m = VoiceMessagesPlugin::manifest_v2();
    assert_eq!(m.base.id, "voiceMessages");
    assert_eq!(m.base.name, "VoiceMessages");
    assert_eq!(
        m.base.description,
        "Allows you to send voice messages like on mobile. To do so, right click the upload button and click Send Voice Message"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Voice"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert_eq!(m.base.needs, vec![Grant::DynamicTheme]);
    assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
    assert_eq!(POLICY_VOICE_MESSAGES, 1 << 3);
    assert_eq!(m.base.settings.len(), 2);

    assert_eq!(m.base.settings[0].key, "noiseSuppression");
    assert_eq!(m.base.settings[0].label, "Noise Suppression");
    assert_eq!(m.base.settings[0].description, "Noise Suppression");
    assert_eq!(m.base.settings[0].kind, SettingKind::Bool(true));
    assert!(!m.base.settings[0].requires_restart);

    assert_eq!(m.base.settings[1].key, "echoCancellation");
    assert_eq!(m.base.settings[1].label, "Echo Cancellation");
    assert_eq!(m.base.settings[1].description, "Echo Cancellation");
    assert_eq!(m.base.settings[1].kind, SettingKind::Bool(true));
    assert!(!m.base.settings[1].requires_restart);
}

#[test]
fn enable_updates_constraints_and_disable_clears() {
    let mut h = TestHarnessV2::<VoiceMessagesPlugin>::new();
    h.enable().unwrap();
    assert!(h.plugin().is_active());
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_VOICE_MESSAGES, None, None))
    );
    assert_eq!(
        h.host().v1.css.as_deref(),
        Some(
            build_css(VoiceMessagesSettings {
                noise_suppression: true,
                echo_cancellation: true,
            })
            .as_str()
        )
    );

    h.set_setting("noiseSuppression", SettingValue::Bool(false));
    h.set_setting("echoCancellation", SettingValue::Bool(false));
    let cur = h.plugin().current_settings();
    assert!(!cur.noise_suppression);
    assert!(!cur.echo_cancellation);
    assert_eq!(
        h.host().v1.css.as_deref(),
        Some(build_css(cur).as_str())
    );
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_VOICE_MESSAGES, None, None))
    );

    h.disable();
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
    assert_eq!(h.host().v1.css, None);
}

#[test]
fn enable_rolls_back_policy_when_css_grant_missing() {
    let host = MockHostV2::new([], [GrantV2::ClientPolicy]);
    let mut h = TestHarnessV2::<VoiceMessagesPlugin>::with_host(host);
    assert!(h.enable().is_err());
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_fails_without_client_policy_grant() {
    let host = MockHostV2::new([Grant::DynamicTheme], []);
    let mut h = TestHarnessV2::<VoiceMessagesPlugin>::with_host(host);
    assert!(h.enable().is_err());
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, None);
}
