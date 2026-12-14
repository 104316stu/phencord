//! Unit tests for runtime per-platform and signature-scan plugin availability marks.

use phencord_sigscan::image::{Arch, BinaryFormat};
use phencord_sigscan::{
    AccessGateSigs, ClientActionSigs, CodePatch, FakeNitroSigs, GatewaySigs, ManaThemeSigs,
    PluginHookSigs, PresenceLoopSigs, ScanReport,
};

use super::api::HookCaps;
use super::tests_lifecycle::{base_config_matching_boot_fakenitro, TestEnvGuard};
use super::*;

fn sample_scan_report_full() -> ScanReport {
    let dummy_patch = CodePatch {
        rva: 0x1000,
        orig_bytes: vec![0x90],
        patch_bytes: vec![0xc3],
    };
    ScanReport {
        schema_version: phencord_sigscan::SCAN_SCHEMA_VERSION,
        format: BinaryFormat::Pe,
        arch: Arch::X64,
        base_va: 0x0001_4000_0000,
        text_size: 1024,
        function_count: 10,
        access_gate: Ok(AccessGateSigs {
            evaluator_rvas: vec![0x100],
            matched_experiments: vec![],
        }),
        mana_theme: Ok(ManaThemeSigs {
            mana_theme_ref_rvas: vec![0x200],
            active_theme_rva: Some(0x210),
            global_theme_rva: Some(0x220),
            mana_theme_bytes: 0x180,
            semantic_get_mut_rva: Some(0x230),
            semantic_get_rva: Some(0x240),
            semantic_table_bytes: 0xbb4,
            semantic_anchor_count: 2,
        }),
        gateway: Ok(GatewaySigs {
            socket_adopt_rvas: vec![0x300],
            dispatch_observer_rvas: vec![0x310],
        }),
        settings: Err("unused in unit test".to_owned()),
        gpui: Err("unused in unit test".to_owned()),
        fake_nitro: Ok(FakeNitroSigs {
            has_premium_feature_rva: Some(0x400),
            build_user_caps_rva: Some(0x410),
            create_message_to_value_rva: Some(0x420),
            parse_json_value_rva: Some(0x430),
            edit_message_poll_rva: Some(0x440),
            json_str_to_value_rva: Some(0x450),
            from_str_message_rva: Some(0x460),
            trigger_typing_rva: Some(0x470),
            ..FakeNitroSigs::default()
        }),
        plugin_hooks: Ok(PluginHookSigs {
            sound_cmd_send_rva: Some(0x500),
            call_idle_poll_rva: Some(0x510),
            gateway_dispatch_rva: Some(0x520),
            voice_join_guard_rva: Some(0x530),
            experiments_page_vis_rva: Some(0x540),
            presence_update_rva: Some(0x550),
            expand_roles_rva: Some(0x560),
            typing_dots_anim_patch: Some(dummy_patch.clone()),
            translate_i18n_rva: Some(0x570),
            mosaic_layout_rva: Some(0x580),
            mosaic_single_row_rva: Some(0x590),
            mosaic_row_grow_rva: Some(0x5a0),
            shell_execute_slot_rvas: vec![0x5b0],
            taskbar_overlay_patch: Some(dummy_patch.clone()),
            tray_unread_patch: Some(dummy_patch),
            presence_loop: PresenceLoopSigs {
                idle_task_poll_rva: Some(0x5c0),
                idle_threshold_ms: Some(600_000),
                ..PresenceLoopSigs::default()
            },
            client: ClientActionSigs {
                message_alert_rva: Some(0x5d0),
                remote_volume_rva: Some(0x5e0),
                select_channel_rva: Some(0x5f0),
                voice_tick_rva: Some(0x600),
                streamer_set_rva: Some(0x610),
                streamer_get_rva: Some(0x620),
                ..ClientActionSigs::default()
            },
            ..PluginHookSigs::default()
        }),
    }
}

#[test]
fn p0_platform_mark_reports_present_and_missing_hooks_from_scan_report() {
    let mut report = sample_scan_report_full();
    let full = ScanAvailability::from_report(&report);

    let silent_typing = find_spec("silentTyping").expect("silentTyping spec");
    assert_eq!(
        plugin_support_for(silent_typing, TargetPlatform::MACOS_ARM64, Some(&full)),
        PluginSupport::Native
    );

    // Missing `trigger_typing_rva` flips `silentTyping` to UnavailableOnPlatform with tooltip.
    report.fake_nitro.as_mut().unwrap().trigger_typing_rva = None;
    let missing_typing = ScanAvailability::from_report(&report);
    let support = plugin_support_for(
        silent_typing,
        TargetPlatform::MACOS_ARM64,
        Some(&missing_typing),
    );
    assert!(support.is_unavailable_on_platform());
    assert!(!support.is_working());
    assert_eq!(support.card_badge(), Some("Not available on macOS"));
    assert!(
        support
            .card_tooltip()
            .is_some_and(|t| t.contains("typing trigger hook")),
        "expected tooltip naming missing hook, got: {:?}",
        support.card_tooltip()
    );
    let (title, body) = support.modal_notice().expect("modal notice expected");
    assert_eq!(title, "Not available on macOS");
    assert!(body.contains("typing trigger hook"));

    // Missing `select_channel_rva` (only one of VOICE_JOIN's two hooks) marks `vcDoubleClick` unavailable.
    let vc_dc = find_spec("vcDoubleClick").expect("vcDoubleClick spec");
    assert_eq!(
        plugin_support_for(vc_dc, TargetPlatform::WINDOWS_X64, Some(&full)),
        PluginSupport::Native
    );
    report.plugin_hooks.as_mut().unwrap().client.select_channel_rva = None;
    let missing_select = ScanAvailability::from_report(&report);
    let vc_support = plugin_support_for(
        vc_dc,
        TargetPlatform::WINDOWS_X64,
        Some(&missing_select),
    );
    assert_eq!(vc_support.card_badge(), Some("Not available on Windows"));
    assert!(vc_support
        .card_tooltip()
        .is_some_and(|t| t.contains("channel select hook")));

    // Missing `idle_task_poll_rva` affects `customIdle` without breaking `gameActivityToggle`.
    let custom_idle = find_spec("customIdle").expect("customIdle spec");
    let game_toggle = find_spec("gameActivityToggle").expect("gameActivityToggle spec");
    report.plugin_hooks.as_mut().unwrap().presence_loop.idle_task_poll_rva = None;
    let missing_idle = ScanAvailability::from_report(&report);
    assert!(plugin_support_for(custom_idle, TargetPlatform::WINDOWS_X64, Some(&missing_idle))
        .is_unavailable_on_platform());
    assert_eq!(
        plugin_support_for(game_toggle, TargetPlatform::WINDOWS_X64, Some(&missing_idle)),
        PluginSupport::Native
    );
}

#[test]
fn p0_platform_rules_cover_linux_macos_and_windows_differences() {
    let mut mac_scan = ScanAvailability::all_present();
    // macOS never has Windows PE IAT or taskbar code patches; ObjC swizzles power those hooks.
    mac_scan.shell_execute_slots = false;
    mac_scan.taskbar_overlay_patch = false;
    mac_scan.tray_unread_patch = false;

    let open_in_app = find_spec("openInApp").expect("openInApp spec");
    let no_badge = find_spec("noSystemBadge.discordDesktop").expect("noSystemBadge spec");
    let no_f1 = find_spec("noF1").expect("noF1 spec");
    let narrator = find_spec("vcNarrator").expect("vcNarrator spec");
    let spotify = find_spec("spotifyControls").expect("spotifyControls spec");
    let middle_click = find_spec("noMiddleClickPaste").expect("noMiddleClickPaste spec");
    let one_ping = find_spec("onePingPerDM").expect("onePingPerDM spec");
    let ringtone = find_spec("secretRingTone").expect("secretRingTone spec");

    // macOS arm64: ObjC open_in_app & system_badge work without PE scan slots; noMiddleClickPaste is Linux-only.
    assert_eq!(
        plugin_support_for(open_in_app, TargetPlatform::MACOS_ARM64, Some(&mac_scan)),
        PluginSupport::Native
    );
    assert_eq!(
        plugin_support_for(no_badge, TargetPlatform::MACOS_ARM64, Some(&mac_scan)),
        PluginSupport::Native
    );
    assert_eq!(
        plugin_support_for(one_ping, TargetPlatform::MACOS_ARM64, Some(&mac_scan)),
        PluginSupport::Native
    );
    assert_eq!(
        plugin_support_for(middle_click, TargetPlatform::MACOS_ARM64, Some(&mac_scan))
            .card_badge(),
        Some("Not available on macOS")
    );

    // Windows x64 without ShellExecuteW / taskbar patches marks openInApp & noSystemBadge unavailable.
    let win_open = plugin_support_for(open_in_app, TargetPlatform::WINDOWS_X64, Some(&mac_scan));
    assert_eq!(win_open.card_badge(), Some("Not available on Windows"));
    assert!(win_open
        .card_tooltip()
        .is_some_and(|t| t.contains("ShellExecuteW")));
    let win_badge = plugin_support_for(no_badge, TargetPlatform::WINDOWS_X64, Some(&mac_scan));
    assert_eq!(win_badge.card_badge(), Some("Not available on Windows"));
    assert!(win_badge
        .card_tooltip()
        .is_some_and(|t| t.contains("taskbar overlay patch")));

    // Intel macOS x86_64 and Windows ARM64: one-shot sound layout is unverified, ringtone still works.
    for target in [TargetPlatform::MACOS_X64, TargetPlatform::WINDOWS_ARM64] {
        let s = plugin_support_for(one_ping, target, Some(&ScanAvailability::all_present()));
        assert!(s.is_unavailable_on_platform());
        assert!(s
            .card_tooltip()
            .is_some_and(|t| t.contains("one-shot sound layout")));
        assert_eq!(
            plugin_support_for(ringtone, target, Some(&ScanAvailability::all_present())),
            PluginSupport::Native
        );
    }

    // Linux x64: no UI-thread post, no OS keyboard/URL/badge/speech/Spotify hooks; noMiddleClickPaste is Linux-only.
    let full = ScanAvailability::all_present();
    assert!(!TargetPlatform::LINUX_X64.has_ui_thread_post());
    assert!(TargetPlatform::WINDOWS_X64.has_ui_thread_post());
    assert!(TargetPlatform::MACOS_ARM64.has_ui_thread_post());
    assert_eq!(
        plugin_support_for(middle_click, TargetPlatform::LINUX_X64, Some(&full)),
        PluginSupport::Native
    );
    for spec in [no_f1, open_in_app, no_badge, narrator, spotify, one_ping] {
        let s = plugin_support_for(spec, TargetPlatform::LINUX_X64, Some(&full));
        assert_eq!(
            s.card_badge(),
            Some("Not available on Linux"),
            "{} must be marked unavailable on Linux",
            spec.id
        );
        assert!(s.card_tooltip().is_some());
    }

    // Static marks (NotYetWorking / Unsupported / BuiltIntoDiscord) stay primary even if a hook is missing.
    let empty = ScanAvailability::default();
    assert_eq!(
        plugin_support_for(
            find_spec("translate").unwrap(),
            TargetPlatform::WINDOWS_X64,
            Some(&empty)
        ),
        PluginSupport::NotYetWorking
    );
    assert_eq!(
        plugin_support_for(
            find_spec("crashHandler").unwrap(),
            TargetPlatform::WINDOWS_X64,
            Some(&empty)
        ),
        PluginSupport::UnsupportedOnPhoenix
    );
    assert_eq!(
        plugin_support_for(
            find_spec("pinDms").unwrap(),
            TargetPlatform::WINDOWS_X64,
            Some(&empty)
        ),
        PluginSupport::BuiltIntoDiscord
    );
}

#[test]
fn p0_unavailable_plugin_never_activates_or_requests_hooks() {
    let _env = TestEnvGuard::acquire();
    let mut scan = ScanAvailability::all_present();
    scan.trigger_typing = false;
    set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
    set_runtime_scan_for_tests(Some(scan));

    // 1. At boot: silentTyping is unavailable (missing trigger_typing), so it must not activate or set TYPING cap.
    let mut cfg = base_config_matching_boot_fakenitro();
    cfg.fake_nitro.enabled = false;
    fakenitro::apply_config(&cfg.fake_nitro);
    cfg.plugins.insert("silentTyping".to_owned(), true);
    cfg.plugins.insert("volumeBooster".to_owned(), true);
    init_at_boot(&cfg);

    assert!(!is_active("silentTyping"));
    assert!(!has_active_cap(HookCaps::TYPING));
    assert!(is_active("volumeBooster"));
    assert!(has_active_cap(HookCaps::VOICE_VOLUME));

    // 2. Hot-reload: enabling another unavailable plugin (missing expand_roles) must also not attach hooks.
    scan.expand_roles = false;
    set_runtime_scan_for_tests(Some(scan));
    cfg.plugins.insert("alwaysExpandRoles".to_owned(), true);
    apply_config(&cfg);

    assert!(!is_active("alwaysExpandRoles"));
    assert!(!has_active_cap(HookCaps::EXPAND_ROLES));

    // 3. When the scan provides the hook, the plugin becomes Native and attaches its capability.
    scan.trigger_typing = true;
    set_runtime_scan_for_tests(Some(scan));
    apply_config(&cfg);
    assert_eq!(plugin_support("silentTyping"), PluginSupport::Native);
    assert!(is_active("silentTyping"));
    assert!(has_active_cap(HookCaps::TYPING));

    // Cleanly disable enabled plugins so per-plugin statics return to default.
    for id in ["silentTyping", "volumeBooster", "alwaysExpandRoles"] {
        cfg.plugins.insert(id.to_owned(), false);
    }
    apply_config(&cfg);
    assert!(!is_active("volumeBooster"));
}

#[test]
fn p0_unavailable_fakenitro_suppresses_restart_banner_and_bus_caps() {
    let _env = TestEnvGuard::acquire();
    let mut scan = ScanAvailability::all_present();
    scan.nitro_capabilities = false;
    set_platform_for_tests(Some(TargetPlatform::WINDOWS_X64));
    set_runtime_scan_for_tests(Some(scan));

    let fn_support = plugin_support(FAKENITRO_SPEC.id);
    assert!(fn_support.is_unavailable_on_platform());
    assert_eq!(fn_support.card_badge(), Some("Not available on Windows"));
    assert!(fn_support
        .card_tooltip()
        .is_some_and(|t| t.contains("Nitro capability hooks")));

    let mut cfg = base_config_matching_boot_fakenitro();
    cfg.fake_nitro.enabled = !fakenitro::was_hooked_at_boot();
    init_at_boot(&cfg);
    assert!(
        !needs_restart(&cfg),
        "toggling an unavailable FakeNitro must not trigger the restart banner"
    );
}
