//! Dedicated tests for `betterSearch` (search query serialization policy + UI-tap row copy button)
//! and `betterSettings` (lazy floating motion fade bypass + organized settings sections).

use phencord_common::PhencordConfig;
use serde_json::json;

use crate::actions::tests_store::StoreActionsTestGuard;
use crate::menus::{
    effective_search_policy_for_tests, is_motion_fade_disabled_for_tests,
    requested_hook_mask_for_tests,
};
use crate::plugins::api::menus::{SearchQueryPolicy, SearchSortMode};
use crate::plugins::api::{NativePlugin, PluginContext, Ui, UiAction};
use crate::plugins::availability::TargetPlatform;
use crate::plugins::tests_availability::sample_scan_report_full;
use crate::plugins::tests_lifecycle::{base_config_matching_boot_fakenitro, TestEnvGuard};
use crate::plugins::{
    apply_config, init_at_boot, is_active, set_platform_for_tests, set_runtime_scan,
};

use super::search_and_settings::{
    search_result_action_button, COPY_SEARCH_MSG_ID, SEARCH_RESULT_ROW,
};
use super::*;

#[test]
fn better_search_wires_query_policy_hot_reload_and_search_result_row_copy_button() {
    let _env = TestEnvGuard::acquire();
    let g = StoreActionsTestGuard::new();
    g.set_full_addrs();
    g.set_plugin_active("betterSearch", true);
    set_platform_for_tests(Some(TargetPlatform::MACOS_ARM64));
    set_runtime_scan(&sample_scan_report_full());

    // Before enabling, zero menu/search/motion hooks are requested.
    assert_eq!(requested_hook_mask_for_tests(), 0);

    let mut cfg = base_config_matching_boot_fakenitro();
    cfg.plugins.insert("betterSearch".to_owned(), true);
    cfg.set_plugin_setting("betterSearch", "defaultSort", json!("oldest"));
    cfg.set_plugin_setting("betterSearch", "includeNsfw", json!("include"));
    init_at_boot(&cfg);

    assert!(is_active("betterSearch"));
    assert_eq!(
        effective_search_policy_for_tests(),
        SearchQueryPolicy {
            include_nsfw: Some(true),
            sort: SearchSortMode::Oldest,
        }
    );

    // Hot-reload settings update changes the active query policy immediately without restart.
    cfg.set_plugin_setting("betterSearch", "defaultSort", json!("relevant"));
    cfg.set_plugin_setting("betterSearch", "includeNsfw", json!("exclude"));
    apply_config(&cfg);
    assert_eq!(
        effective_search_policy_for_tests(),
        SearchQueryPolicy {
            include_nsfw: Some(false),
            sort: SearchSortMode::Relevant,
        }
    );

    // Verify search-result-row#<id> UI tap target & copy action button.
    let plugin = BetterSearchPlugin;
    assert_eq!(plugin.ui_targets(), &[SEARCH_RESULT_ROW]);
    assert_eq!(search_result_action_button(0, true), None);
    assert_eq!(search_result_action_button(123456, false), None);
    assert_eq!(
        search_result_action_button(123456, true),
        Some(Ui::icon_button(
            "Copy",
            "Copy Message ID",
            UiAction::new(COPY_SEARCH_MSG_ID, 123456)
        ))
    );

    let ctx = PluginContext::new(plugin.spec(), &cfg);
    plugin.on_ui_action(UiAction::new(COPY_SEARCH_MSG_ID, 123456), &ctx);
    g.drain();
    let calls = g.take_action_calls();
    assert!(calls.iter().any(|(k, v)| k == "copy_text" && v == "123456"));
    assert!(calls.iter().any(|(k, v)| k == "toast" && v.contains("Copied message ID")));

    // Disabling clears the active search policy immediately.
    cfg.plugins.insert("betterSearch".to_owned(), false);
    apply_config(&cfg);
    assert!(!is_active("betterSearch"));
    assert_eq!(
        effective_search_policy_for_tests(),
        SearchQueryPolicy::default()
    );
}

#[test]
fn better_settings_lazily_toggles_motion_fade_and_organizes_sections() {
    let _env = TestEnvGuard::acquire();
    set_platform_for_tests(Some(TargetPlatform::MACOS_ARM64));
    set_runtime_scan(&sample_scan_report_full());

    assert!(!is_motion_fade_disabled_for_tests());
    assert!(!organize_settings_menu_enabled());
    assert_eq!(requested_hook_mask_for_tests(), 0);

    // Enabling with default settings (`disableFade = true`, `organizeMenu = true`) activates both.
    let mut cfg = base_config_matching_boot_fakenitro();
    cfg.plugins.insert("betterSettings".to_owned(), true);
    init_at_boot(&cfg);

    assert!(is_active("betterSettings"));
    assert!(is_motion_fade_disabled_for_tests());
    assert!(organize_settings_menu_enabled());
    assert_eq!(settings_section_group("My Account"), Some("User Settings"));
    assert_eq!(settings_section_group("Voice & Video"), Some("App Settings"));
    assert_eq!(settings_section_group("Plugins"), Some("Phencord"));
    assert_eq!(settings_section_group("Unknown"), None);

    // Toggling `disableFade = false` live restores Discord's motion fade immediately.
    cfg.set_plugin_setting("betterSettings", "disableFade", json!(false));
    cfg.set_plugin_setting("betterSettings", "organizeMenu", json!(false));
    apply_config(&cfg);
    assert!(!is_motion_fade_disabled_for_tests());
    assert!(!organize_settings_menu_enabled());

    // Turning `disableFade = true` back on and then disabling the plugin cleans everything up.
    cfg.set_plugin_setting("betterSettings", "disableFade", json!(true));
    apply_config(&cfg);
    assert!(is_motion_fade_disabled_for_tests());

    cfg.plugins.insert("betterSettings".to_owned(), false);
    apply_config(&cfg);
    assert!(!is_active("betterSettings"));
    assert!(!is_motion_fade_disabled_for_tests());
    assert!(!organize_settings_menu_enabled());

    // Also verify `better_search_policy_from_ctx` defaults remain untouched.
    let empty_cfg = PhencordConfig::default();
    let bs_ctx = PluginContext::new(&BETTER_SEARCH_SPEC, &empty_cfg);
    assert_eq!(
        better_search_policy_from_ctx(&bs_ctx),
        SearchQueryPolicy::default()
    );
}
