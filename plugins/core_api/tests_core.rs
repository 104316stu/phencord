use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, PoisonError};

use phencord_common::PhencordConfig;
use phencord_themes::ThemeEngine;

use super::*;
use crate::plugins::api::{HookCaps, NativePlugin, PluginContext, SettingKind};

pub(super) static TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

pub(super) fn find_plugin<'a>(list: &'a [Box<dyn NativePlugin>], id: &str) -> &'a dyn NativePlugin {
    list.iter()
        .find(|p| p.spec().id == id)
        .map(Box::as_ref)
        .expect("plugin should exist in core_api batch")
}

#[test]
fn core_api_inventory_count_uniqueness_and_visibility() {
    let list = plugins();
    assert_eq!(list.len(), 20, "expected 19 Vencord core_api + AccessGate");

    let mut ids = HashSet::new();
    let mut required_count = 0usize;
    let mut hidden_api_count = 0usize;

    for p in &list {
        let spec = p.spec();
        assert!(ids.insert(spec.id), "duplicate plugin id: {}", spec.id);
        assert!(!spec.name.is_empty());
        assert!(!spec.description.is_empty());
        assert!(!spec.authors.is_empty());

        if spec.required {
            required_count += 1;
            assert!(
                !spec.hidden,
                "required plugin {} must be visible in Required Plugins",
                spec.id
            );
            assert!(
                spec.default_enabled,
                "required plugin {} must default_enabled = true",
                spec.id
            );
        } else {
            assert!(
                spec.id.starts_with("_api/"),
                "non-required core_api module {} must be _api/*",
                spec.id
            );
            hidden_api_count += 1;
            assert!(
                spec.hidden,
                "non-required _api/* module {} must be hidden",
                spec.id
            );
            assert!(
                !spec.default_enabled,
                "non-required _api/* module {} must be lazy (default_enabled = false)",
                spec.id
            );
        }
    }

    assert_eq!(required_count, 9);
    assert_eq!(hidden_api_count, 11);
    assert!(ids.contains("_core/accessGate"));
    assert!(ids.contains("_core/settings"));
    assert!(ids.contains("_core/noTrack"));
    assert!(ids.contains("_core/fixDiscordCss"));
    assert!(ids.contains("_core/supportHelper"));
    assert!(ids.contains("_core/concatenatedComponentExtractor"));
    assert!(ids.contains("_api/badges"));
    assert!(ids.contains("_api/contextMenu"));
    assert!(ids.contains("_api/notices"));
    assert!(ids.contains("_api/userSettings"));

    let support = find_plugin(&list, "_core/supportHelper").spec();
    assert_eq!(support.dependencies, &["_api/userSettings"]);
    assert!(
        !support.capabilities.contains(HookCaps::OUTGOING_MESSAGE),
        "required plugin _core/supportHelper must not attach OUTGOING_MESSAGE hook at boot"
    );
    for p in &list {
        let spec = p.spec();
        if spec.required {
            assert!(
                !spec.capabilities.contains(HookCaps::OUTGOING_MESSAGE),
                "required plugin {} must not declare HookCaps::OUTGOING_MESSAGE",
                spec.id
            );
        }
    }
}

#[test]
fn settings_plugin_schema_and_runtime_behavior() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let list = plugins();
    let plugin = find_plugin(&list, "_core/settings");
    let spec = plugin.spec();

    let loc_def = spec
        .settings
        .iter()
        .find(|s| s.key == "settingsLocation")
        .expect("settingsLocation setting missing");
    match loc_def.kind {
        SettingKind::Select { default, options } => {
            assert_eq!(default, "aboveNitro");
            assert_eq!(options.len(), 6);
            let values: Vec<&str> = options.iter().map(|o| o.value).collect();
            assert_eq!(
                values,
                vec![
                    "top",
                    "aboveNitro",
                    "belowNitro",
                    "aboveActivity",
                    "belowActivity",
                    "bottom",
                ]
            );
        }
        _ => panic!("settingsLocation must be SettingKind::Select"),
    }

    let quickcss_def = spec
        .settings
        .iter()
        .find(|s| s.key == "useQuickCss")
        .expect("useQuickCss setting missing");
    assert!(matches!(
        quickcss_def.kind,
        SettingKind::Bool { default: true }
    ));

    let copy_def = spec
        .settings
        .iter()
        .find(|s| s.key == "includeVencordInfoWhenCopying")
        .expect("includeVencordInfoWhenCopying setting missing");
    assert!(matches!(copy_def.kind, SettingKind::Bool { default: true }));

    let mut cfg = PhencordConfig::default();
    let ctx = PluginContext::new(spec, &cfg);
    plugin.on_enable(&ctx);
    let st = settings_state();
    assert!(st.active);
    assert_eq!(st.settings_location, SettingsLocation::AboveNitro);
    assert!(st.use_quick_css);
    assert!(format_version_copy_info("Phoenix 1.0").contains("Phencord Native"));

    cfg.set_plugin_setting("_core/settings", "settingsLocation", serde_json::json!("bottom"));
    cfg.set_plugin_setting("_core/settings", "useQuickCss", serde_json::json!(false));
    cfg.set_plugin_setting(
        "_core/settings",
        "includeVencordInfoWhenCopying",
        serde_json::json!(false),
    );
    let ctx2 = PluginContext::new(spec, &cfg);
    plugin.on_settings_changed(&ctx2);
    let st2 = settings_state();
    assert_eq!(st2.settings_location, SettingsLocation::Bottom);
    assert!(!st2.use_quick_css);
    assert_eq!(format_version_copy_info("Phoenix 1.0"), "Phoenix 1.0");

    plugin.on_disable(&ctx2);
    assert!(!settings_state().active);
}

#[test]
fn no_track_settings_and_analytics_hygiene() {
    // Plugin manager tests enable `NoTrack` too; they hold `THEME_TEST_LOCK`.
    let _theme_guard = crate::plugins::api::THEME_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let list = plugins();
    let plugin = find_plugin(&list, "_core/noTrack");
    let spec = plugin.spec();
    assert!(!spec.capabilities.contains(HookCaps::OUTGOING_MESSAGE));
    assert_eq!(spec.capabilities, HookCaps::NONE);

    let da = spec
        .settings
        .iter()
        .find(|s| s.key == "disableAnalytics")
        .expect("disableAnalytics missing");
    assert!(matches!(da.kind, SettingKind::Bool { default: true }));
    assert!(!da.requires_restart, "analytics blocking applies live");

    let es = spec
        .settings
        .iter()
        .find(|s| s.key == "enableSentry")
        .expect("enableSentry missing");
    assert!(matches!(es.kind, SettingKind::Bool { default: false }));
    assert!(es.requires_restart, "crash reports change after a restart");

    let mut cfg = PhencordConfig::default();
    let ctx = PluginContext::new(spec, &cfg);
    plugin.on_enable(&ctx);
    assert!(crate::plugin_bus::telemetry::is_blocking());
    assert_eq!(crate::plugin_bus::telemetry::crash_reports_block_asked(), Some(true));

    assert!(should_block_telemetry_endpoint("https://discord.com/api/v9/science"));
    assert!(should_block_telemetry_endpoint("https://o123.ingest.sentry.io/api/1/envelope/"));
    assert!(!should_block_telemetry_endpoint("https://discord.com/api/v9/channels/123/messages"));
    assert!(should_block_track_event("open_modal"));
    assert!(should_block_track_event("running_game_update"));

    let mut msg = serde_json::json!({
        "content": "look https://discord.com/channels/1/2?utm_source=app&tab=chat and https://cdn.discordapp.com/attachments/1/2/a.png?ex=1&is=2&hm=3",
        "analytics_location": "chat_input",
        "sentry_trace": "abc-123"
    });
    assert!(plugin.on_outgoing_message(&mut msg, &ctx));
    assert!(msg.get("analytics_location").is_none());
    assert!(msg.get("sentry_trace").is_none());
    let content = msg["content"].as_str().unwrap_or("");
    assert!(!content.contains("utm_source"));
    assert!(content.contains("tab=chat"));
    assert!(content.contains("ex=1&is=2&hm=3"));

    // Enabling Sentry stops blocking Sentry endpoints and keeps sentry_trace untouched.
    cfg.set_plugin_setting("_core/noTrack", "enableSentry", serde_json::json!(true));
    let ctx_sentry = PluginContext::new(spec, &cfg);
    plugin.on_settings_changed(&ctx_sentry);
    assert!(!should_block_telemetry_endpoint("https://o123.ingest.sentry.io/api/1/envelope/"));
    plugin.on_enable(&ctx_sentry);
    assert_eq!(crate::plugin_bus::telemetry::crash_reports_block_asked(), Some(false));

    // The analytics switch applies live, both ways.
    cfg.set_plugin_setting("_core/noTrack", "disableAnalytics", serde_json::json!(false));
    plugin.on_settings_changed(&PluginContext::new(spec, &cfg));
    assert!(!crate::plugin_bus::telemetry::is_blocking());
    assert!(!should_block_track_event("open_modal"));
    cfg.set_plugin_setting("_core/noTrack", "disableAnalytics", serde_json::json!(true));
    plugin.on_settings_changed(&PluginContext::new(spec, &cfg));
    assert!(crate::plugin_bus::telemetry::is_blocking());

    plugin.on_disable(&PluginContext::new(spec, &cfg));
    assert!(!no_track_snapshot().active);
    assert!(!crate::plugin_bus::telemetry::is_blocking());
    assert!(!should_block_telemetry_endpoint("https://discord.com/api/v9/science"));
}

#[test]
fn no_track_page_switch_drives_both_settings() {
    let setting = |cfg: &PhencordConfig, key, default| {
        cfg.plugin_setting_bool("_core/noTrack", key, default)
    };
    let mut cfg = PhencordConfig::default();
    assert!(analytics_switch_on(&cfg), "on by default");

    set_analytics_switch(&mut cfg, false);
    assert!(!setting(&cfg, "disableAnalytics", true));
    assert!(setting(&cfg, "enableSentry", false));
    assert!(!analytics_switch_on(&cfg));

    set_analytics_switch(&mut cfg, true);
    assert!(setting(&cfg, "disableAnalytics", false));
    assert!(!setting(&cfg, "enableSentry", true));
    assert!(analytics_switch_on(&cfg));

    // Crash reports allowed on the plugin card: the page no longer claims to block them.
    cfg.set_plugin_setting("_core/noTrack", "enableSentry", serde_json::json!(true));
    assert!(!analytics_switch_on(&cfg));
}

#[test]
fn fix_discord_css_injects_and_cleans_up_polish_rules() {
    let _theme_guard = crate::plugins::api::THEME_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);

    let list = plugins();
    let plugin = find_plugin(&list, "_core/fixDiscordCss");
    let spec = plugin.spec();
    assert!(spec.capabilities.contains(HookCaps::DYNAMIC_THEME));
    assert!(!spec.requires_restart);

    let cfg = PhencordConfig::default();
    let ctx = PluginContext::new(spec, &cfg);
    plugin.on_disable(&ctx);

    let css = plugin.dynamic_css(&ctx).expect("FixDiscordCss must emit CSS");
    assert!(css.contains("gameOption_"));
    assert!(css.contains("contain:"));
    // Must not stomp on Discord semantic color tokens (Light/Dark/Onyx stay intact).
    let parsed = phencord_themes::css::parse_theme_css(&css, phencord_themes::ThemeMode::Dark);
    assert!(parsed.semantic_colors.is_empty());

    let eng = ThemeEngine::global();
    eng.clear_plugin_overrides();
    let before = eng.plugin_override_count();
    plugin.on_enable(&ctx);
    assert!(is_fix_discord_css_active());
    // Layout-only CSS has no SemanticColors tokens, keeping ManaTheme on its fast path.
    assert!(!eng.has_active_tokens());
    assert_eq!(eng.plugin_override_count(), before + 1);

    plugin.on_disable(&ctx);
    assert!(!is_fix_discord_css_active());
    assert_eq!(eng.plugin_override_count(), before);
}
