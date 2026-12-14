//! Wave 2 P0 tests: honest plugin support marks, BuiltIntoDiscord, noMiddleClickPaste,
//! and end-to-end bus harm stops.

use super::api::HookCaps;
use super::support::{
    BUILT_INTO_DISCORD_IDS, NOT_YET_WORKING_IDS, UNSUPPORTED_ON_PHOENIX_IDS,
};
use super::tests_lifecycle::{base_config_matching_boot_fakenitro, TestEnvGuard};
use super::*;

const P0_NOT_YET_WORKING_42: &[&str] = &[
    "addAttachments",
    "alwaysAnimate",
    "alwaysTrust",
    "betterSessions",
    "betterSettings",
    "callTimer",
    "characterCounter",
    "copyEmojiMarkdown",
    "copyFileContents",
    "dearrow",
    "decor",
    "editUsers",
    "expressionManager",
    "fakeProfileThemes",
    "gifPaste",
    "gifProviderSwitcher",
    "greetStickerPicker",
    "mutualGroupDMs",
    "noMaskedUrlPaste",
    "noProfileThemes",
    "noUnblockToJump",
    "permissionsViewer",
    "petpet",
    "previewMessage",
    "quickMention",
    "replyTimestamp",
    "reverseImageSearch",
    "reviewDB",
    "serverListIndicators",
    "shikiCodeblocks.desktop",
    "showConnections",
    "showTimeoutDuration",
    "stickerPaste",
    "superReactionTweaks",
    "translate",
    "unsuppressEmbeds",
    "userMessagesPronouns",
    "usrbg",
    "vencordToolbox",
    "viewIcons",
    "viewRaw",
    "whoReacted",
];

#[test]
fn p0_marks_set_not_yet_working_for_all_42_audited_plugins() {
    assert_eq!(P0_NOT_YET_WORKING_42.len(), 42);
    for &id in P0_NOT_YET_WORKING_42 {
        assert!(
            NOT_YET_WORKING_IDS.contains(&id),
            "{id} must be listed in NOT_YET_WORKING_IDS"
        );
        assert_eq!(
            plugin_support(id),
            PluginSupport::NotYetWorking,
            "{id} must report NotYetWorking"
        );
        assert!(!plugin_support(id).is_working(), "{id} must not report working");
        assert_eq!(plugin_support(id).card_badge(), Some("Not working yet"));
    }
}

#[test]
fn p0_marks_set_unsupported_for_theme_attributes_and_crash_handler() {
    for id in ["themeAttributes", "crashHandler"] {
        assert!(
            UNSUPPORTED_ON_PHOENIX_IDS.contains(&id),
            "{id} must be listed in UNSUPPORTED_ON_PHOENIX_IDS"
        );
        assert!(
            !NOT_YET_WORKING_IDS.contains(&id),
            "{id} must not remain in NOT_YET_WORKING_IDS"
        );
        assert_eq!(
            plugin_support(id),
            PluginSupport::UnsupportedOnPhoenix,
            "{id} must report UnsupportedOnPhoenix"
        );
        assert_eq!(
            plugin_support(id).card_badge(),
            Some("Unsupported on Phoenix")
        );
    }
}

#[test]
fn p0_marks_set_built_into_discord_for_pin_dms_and_copy_user_urls() {
    for (id, expected_phrase) in [
        ("pinDms", "right-click a DM and pin it"),
        ("copyUserURLs", "Copy Profile Link"),
    ] {
        assert!(
            BUILT_INTO_DISCORD_IDS.contains(&id),
            "{id} must be listed in BUILT_INTO_DISCORD_IDS"
        );
        assert_eq!(
            plugin_support(id),
            PluginSupport::BuiltIntoDiscord,
            "{id} must report BuiltIntoDiscord"
        );
        assert_eq!(plugin_support(id).card_badge(), Some("Built into Discord"));
        let spec = find_spec(id).expect("spec must exist");
        assert!(!spec.hidden, "{id} must have a visible card");
        assert_eq!(
            spec.capabilities,
            HookCaps::NONE,
            "{id} must declare HookCaps::NONE"
        );
        assert!(
            spec.description.contains(expected_phrase),
            "{id} description must say where Discord has it, got: {:?}",
            spec.description
        );
    }
}

#[test]
fn p0_no_middle_click_paste_stays_hidden_unmarked_and_inert_outside_linux() {
    let _env = TestEnvGuard::acquire();
    let spec = find_spec("noMiddleClickPaste").expect("spec must exist");
    assert!(spec.hidden, "noMiddleClickPaste must remain hidden");
    assert!(!NOT_YET_WORKING_IDS.contains(&spec.id));
    assert!(!UNSUPPORTED_ON_PHOENIX_IDS.contains(&spec.id));
    assert!(!BUILT_INTO_DISCORD_IDS.contains(&spec.id));

    let mut cfg = base_config_matching_boot_fakenitro();
    cfg.plugins.insert("noMiddleClickPaste".to_owned(), true);
    init_at_boot(&cfg);
    assert_eq!(
        is_no_middle_click_paste_active(),
        cfg!(target_os = "linux"),
        "is_no_middle_click_paste_active must be false outside Linux"
    );
}
