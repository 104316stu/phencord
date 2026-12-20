//! Unit tests for `betterFolders`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{Grant, GrantV2, SettingKind, SettingValue};

use crate::{BetterFoldersPlugin, POLICY_BETTER_FOLDERS_CLOSE_OTHERS};

#[test]
fn manifest_matches_all_9_catalog_settings() {
    let m = BetterFoldersPlugin::manifest_v2();
    assert_eq!(m.base.id, "betterFolders");
    assert_eq!(m.base.name, "BetterFolders");
    assert_eq!(
        m.base.description,
        "Shows server folders on dedicated sidebar and adds folder related improvements"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Organisation", "Servers", "Appearance"]);
    assert!(!m.base.default_enabled);
    assert!(m.base.requires_restart);
    assert_eq!(m.base.needs, vec![Grant::DynamicTheme]);
    assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
    assert_eq!(POLICY_BETTER_FOLDERS_CLOSE_OTHERS, 1 << 10);

    let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "sidebar",
            "sidebarAnim",
            "closeAllFolders",
            "closeAllHomeButton",
            "closeOthers",
            "closeServerFolder",
            "forceOpen",
            "keepIcons",
            "showFolderIcon",
        ]
    );
    assert_eq!(m.base.settings[0].kind, SettingKind::Bool(true));
    assert!(m.base.settings[0].requires_restart);
    assert_eq!(m.base.settings[1].kind, SettingKind::Bool(true));
    assert!(!m.base.settings[1].requires_restart);
    assert_eq!(m.base.settings[3].kind, SettingKind::Bool(false));
    assert!(m.base.settings[3].requires_restart);
    assert_eq!(m.base.settings[4].kind, SettingKind::Bool(false));
    assert!(!m.base.settings[4].requires_restart);
    assert!(m.base.settings[7].requires_restart);
    match &m.base.settings[8].kind {
        SettingKind::Select(spec) => {
            assert_eq!(spec.default_val, "1");
            let vals: Vec<(&str, &str)> = spec
                .options
                .iter()
                .map(|o| (o.label.as_str(), o.value.as_str()))
                .collect();
            assert_eq!(
                vals,
                vec![
                    ("Never", "0"),
                    ("Always", "1"),
                    ("When more than one folder is expanded", "2"),
                ]
            );
        }
        other => panic!("expected Select for showFolderIcon, got {other:?}"),
    }
    assert!(m.base.settings[8].requires_restart);
}

#[test]
fn close_others_toggles_policy_live_and_disable_clears() {
    let mut h = TestHarnessV2::<BetterFoldersPlugin>::new();
    h.enable().unwrap();
    assert!(h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));

    h.set_setting("closeOthers", SettingValue::Bool(true));
    assert!(h.plugin().current_settings().close_others);
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_BETTER_FOLDERS_CLOSE_OTHERS, None, None))
    );

    h.set_setting("sidebarAnim", SettingValue::Bool(false));
    assert!(h
        .host()
        .v1
        .css
        .as_deref()
        .unwrap()
        .contains("transition: none !important"));

    h.set_setting("showFolderIcon", SettingValue::String("2".to_owned()));
    assert_eq!(h.plugin().current_settings().show_folder_icon, "2");
    assert!(h
        .host()
        .v1
        .css
        .as_deref()
        .unwrap()
        .contains("--phencord-bf-show-folder-icon: 2;"));

    h.set_setting("closeOthers", SettingValue::Bool(false));
    assert!(!h.plugin().current_settings().close_others);
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));

    h.disable();
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
    assert_eq!(h.host().v1.css, None);
}

#[test]
fn enable_rolls_back_policy_when_css_grant_missing() {
    let mut host = MockHostV2::new([], [GrantV2::ClientPolicy]);
    host.v1
        .settings
        .insert("closeOthers".to_owned(), SettingValue::Bool(true));
    let mut h = TestHarnessV2::<BetterFoldersPlugin>::with_host(host);
    assert!(h.enable().is_err());
    assert!(!h.plugin().is_active());
    assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}
