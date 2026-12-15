//! Unit tests for `ScanAvailability::from_report`, table-driven `CAP_SCAN_CHECKS`,
//! OS/architecture availability rules, partial availability notes, and static mark precedence.

use phencord_sigscan::image::{Arch, BinaryFormat};
use phencord_sigscan::locate_gpui::UiTapSigs;
use phencord_sigscan::locate_plugins::{PollSite, TelemetrySigs};
use phencord_sigscan::{
    AccessGateSigs, ClientActionSigs, CodePatch, FakeNitroSigs, GatewaySigs, GpuiSigs,
    ManaThemeSigs, PluginHookSigs, PresenceLoopSigs, ScanReport, SettingsSigs, StyleOffsets,
};

use super::availability::{
    ScanAvailability, TargetPlatform, UnavailabilityKind, CAP_SCAN_CHECKS,
};
use super::support::{plugin_partial_notice_for, plugin_support_for};
use super::*;

pub(super) fn sample_scan_report_full() -> ScanReport {
    let patch = CodePatch {
        rva: 0x1000,
        orig_bytes: vec![0x90],
        patch_bytes: vec![0xc3],
    };
    let poll = PollSite {
        rva: 0x2000,
        state_offset: 8,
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
        settings: Ok(SettingsSigs::default()),
        gpui: Ok(GpuiSigs {
            div_interactivity_rva: Some(0x350),
            style: Some(StyleOffsets {
                display: Some(0x10),
                ..StyleOffsets::default()
            }),
            ui_tap: Some(UiTapSigs {
                div_layout_rva: 0x360,
                text_model_rva: Some(0x370),
                alloc_rva: 0x380,
                dealloc_rva: 0x390,
                element_id_off: 0x10,
                style_off: 0x20,
                automation_id_off: Some(0x30),
            }),
            ..GpuiSigs::default()
        }),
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
            typing_dots_anim_patch: Some(patch.clone()),
            translate_i18n_rva: Some(0x570),
            loading_quote_branch_patch: Some(patch.clone()),
            mosaic_layout_rva: Some(0x580),
            mosaic_single_row_rva: Some(0x590),
            mosaic_row_grow_rva: Some(0x5a0),
            shell_execute_slot_rvas: vec![0x5b0],
            taskbar_overlay_patch: Some(patch.clone()),
            tray_unread_patch: Some(patch),
            presence_loop: PresenceLoopSigs {
                idle_task_poll_rva: Some(0x5c0),
                idle_threshold_ms: Some(600_000),
                note_activity_rva: Some(0x5c4),
                presence_publish_rva: Some(0x5c8),
            },
            client: ClientActionSigs {
                message_alert_rva: Some(0x5d0),
                remote_volume_rva: Some(0x5e0),
                select_channel_rva: Some(0x5f0),
                afk_move_rva: Some(0x5f4),
                afk_disconnect_rva: Some(0x5f8),
                voice_tick_rva: Some(0x600),
                streamer_set_rva: Some(0x610),
                streamer_get_rva: Some(0x620),
            },
            telemetry: TelemetrySigs {
                science: Some(poll),
                beaker: Some(poll),
                metrics: Some(poll),
            },
            ..PluginHookSigs::default()
        }),
    }
}

#[test]
fn from_report_checks_every_field_and_multi_field_conjunction() {
    let base = sample_scan_report_full();
    assert_eq!(
        ScanAvailability::from_report(&base),
        ScanAvailability::all_present()
    );

    type Mutation = (&'static str, fn(&mut ScanReport), fn(&ScanAvailability) -> bool);
    let cases: &[Mutation] = &[
        ("access_gate empty", |r| r.access_gate.as_mut().unwrap().evaluator_rvas.clear(), |s| !s.access_gate),
        ("mana_theme get_mut", |r| r.mana_theme.as_mut().unwrap().semantic_get_mut_rva = None, |s| !s.mana_theme),
        ("mana_theme sem=0", |r| r.mana_theme.as_mut().unwrap().semantic_table_bytes = 0, |s| !s.mana_theme),
        ("mana_theme sem>MAX", |r| r.mana_theme.as_mut().unwrap().semantic_table_bytes = 0x4001, |s| !s.mana_theme),
        ("mana_theme bytes<0x20", |r| r.mana_theme.as_mut().unwrap().mana_theme_bytes = 0x10, |s| !s.mana_theme),
        ("mana_theme both accessors", |r| { let m = r.mana_theme.as_mut().unwrap(); m.active_theme_rva = None; m.global_theme_rva = None; }, |s| !s.mana_theme),
        ("settings err", |r| r.settings = Err("missing".into()), |s| !s.settings),
        ("ui_tap none", |r| r.gpui.as_mut().unwrap().ui_tap = None, |s| !s.ui_tap_div && !s.ui_tap_text),
        ("ui_tap div_interactivity", |r| r.gpui.as_mut().unwrap().div_interactivity_rva = None, |s| !s.ui_tap_div),
        ("ui_tap text_model", |r| r.gpui.as_mut().unwrap().ui_tap.as_mut().unwrap().text_model_rva = None, |s| s.ui_tap_div && !s.ui_tap_text),
        ("ui_tap display", |r| r.gpui.as_mut().unwrap().style.as_mut().unwrap().display = None, |s| !s.ui_tap_display),
        ("nitro_caps none", |r| { let f = r.fake_nitro.as_mut().unwrap(); f.has_premium_feature_rva = None; f.build_user_caps_rva = None; }, |s| !s.nitro_capabilities),
        ("nitro_caps emoji_ctx+perms", |r| { let f = r.fake_nitro.as_mut().unwrap(); f.has_premium_feature_rva = None; f.build_user_caps_rva = None; f.emoji_ctx_builder_rva = Some(1); f.channel_perms_rva = Some(2); }, |s| s.nitro_capabilities),
        ("outgoing parse", |r| r.fake_nitro.as_mut().unwrap().parse_json_value_rva = None, |s| !s.outgoing_message),
        ("outgoing sched fallback", |r| { let f = r.fake_nitro.as_mut().unwrap(); f.create_message_to_value_rva = None; f.sched_message_to_value_rva = Some(1); }, |s| s.outgoing_message),
        ("outgoing neither create nor sched", |r| r.fake_nitro.as_mut().unwrap().create_message_to_value_rva = None, |s| !s.outgoing_message),
        ("edit poll", |r| r.fake_nitro.as_mut().unwrap().edit_message_poll_rva = None, |s| !s.edit_message),
        ("edit json_str", |r| r.fake_nitro.as_mut().unwrap().json_str_to_value_rva = None, |s| !s.edit_message),
        ("incoming", |r| r.fake_nitro.as_mut().unwrap().from_str_message_rva = None, |s| !s.incoming_message),
        ("trigger_typing", |r| r.fake_nitro.as_mut().unwrap().trigger_typing_rva = None, |s| !s.trigger_typing),
        ("sound_cmd_send", |r| r.plugin_hooks.as_mut().unwrap().sound_cmd_send_rva = None, |s| !s.sound_cmd_send),
        ("remote_volume", |r| r.plugin_hooks.as_mut().unwrap().client.remote_volume_rva = None, |s| !s.remote_volume),
        ("call_idle_poll", |r| r.plugin_hooks.as_mut().unwrap().call_idle_poll_rva = None, |s| !s.call_idle_poll),
        ("afk_move", |r| r.plugin_hooks.as_mut().unwrap().client.afk_move_rva = None, |s| !s.afk_move),
        ("afk_disconnect", |r| r.plugin_hooks.as_mut().unwrap().client.afk_disconnect_rva = None, |s| !s.afk_disconnect),
        ("gateway_dispatch", |r| r.plugin_hooks.as_mut().unwrap().gateway_dispatch_rva = None, |s| !s.gateway_dispatch),
        ("voice_join_guard", |r| r.plugin_hooks.as_mut().unwrap().voice_join_guard_rva = None, |s| !s.voice_join_guard),
        ("select_channel", |r| r.plugin_hooks.as_mut().unwrap().client.select_channel_rva = None, |s| !s.select_channel),
        ("experiments", |r| r.plugin_hooks.as_mut().unwrap().experiments_page_vis_rva = None, |s| !s.experiments_page_vis),
        ("presence_update", |r| r.plugin_hooks.as_mut().unwrap().presence_update_rva = None, |s| !s.presence_update),
        ("idle poll", |r| r.plugin_hooks.as_mut().unwrap().presence_loop.idle_task_poll_rva = None, |s| !s.idle_task_poll),
        ("idle threshold", |r| r.plugin_hooks.as_mut().unwrap().presence_loop.idle_threshold_ms = None, |s| !s.idle_task_poll),
        ("force publish note", |r| r.plugin_hooks.as_mut().unwrap().presence_loop.note_activity_rva = None, |s| !s.presence_force_publish),
        ("force publish fn", |r| r.plugin_hooks.as_mut().unwrap().presence_loop.presence_publish_rva = None, |s| !s.presence_force_publish),
        ("expand_roles", |r| r.plugin_hooks.as_mut().unwrap().expand_roles_rva = None, |s| !s.expand_roles),
        ("typing_anim", |r| r.plugin_hooks.as_mut().unwrap().typing_dots_anim_patch = None, |s| !s.typing_animation),
        ("translate_i18n", |r| r.plugin_hooks.as_mut().unwrap().translate_i18n_rva = None, |s| !s.translate_i18n),
        ("loading_quote_branch", |r| r.plugin_hooks.as_mut().unwrap().loading_quote_branch_patch = None, |s| !s.loading_quote_branch),
        ("mosaic layout", |r| r.plugin_hooks.as_mut().unwrap().mosaic_layout_rva = None, |s| !s.mosaic_layout),
        ("mosaic single", |r| r.plugin_hooks.as_mut().unwrap().mosaic_single_row_rva = None, |s| !s.mosaic_layout),
        ("mosaic grow", |r| r.plugin_hooks.as_mut().unwrap().mosaic_row_grow_rva = None, |s| !s.mosaic_layout),
        ("message_alert", |r| r.plugin_hooks.as_mut().unwrap().client.message_alert_rva = None, |s| !s.message_alert),
        ("streamer set", |r| r.plugin_hooks.as_mut().unwrap().client.streamer_set_rva = None, |s| !s.streamer_mode),
        ("streamer get", |r| r.plugin_hooks.as_mut().unwrap().client.streamer_get_rva = None, |s| !s.streamer_mode),
        ("streamer tick", |r| r.plugin_hooks.as_mut().unwrap().client.voice_tick_rva = None, |s| !s.streamer_mode),
        ("shell_execute", |r| r.plugin_hooks.as_mut().unwrap().shell_execute_slot_rvas.clear(), |s| !s.shell_execute_slots),
        ("taskbar_overlay", |r| r.plugin_hooks.as_mut().unwrap().taskbar_overlay_patch = None, |s| !s.taskbar_overlay_patch),
        ("tray_unread", |r| r.plugin_hooks.as_mut().unwrap().tray_unread_patch = None, |s| !s.tray_unread_patch),
        ("telemetry science", |r| r.plugin_hooks.as_mut().unwrap().telemetry.science = None, |s| !s.telemetry_science),
        ("telemetry beaker", |r| r.plugin_hooks.as_mut().unwrap().telemetry.beaker = None, |s| !s.telemetry_beaker),
        ("telemetry metrics", |r| r.plugin_hooks.as_mut().unwrap().telemetry.metrics = None, |s| !s.telemetry_metrics),
    ];

    for &(name, mutate, check) in cases {
        let mut r = base.clone();
        mutate(&mut r);
        let avail = ScanAvailability::from_report(&r);
        assert!(check(&avail), "from_report case '{name}' failed: {avail:?}");
    }
}

#[test]
fn table_driven_cap_scan_checks_and_dedicated_scan_rules() {
    let full = ScanAvailability::all_present();

    // Every CAP_SCAN_CHECKS row must flip a spec carrying that cap to UnavailableOnPlatform.
    assert_eq!(CAP_SCAN_CHECKS.len(), 17);
    type RuleCase = (&'static str, fn(&mut ScanAvailability), &'static str);
    let cases: &[RuleCase] = &[
        ("textReplace", |s| s.outgoing_message = false, "outgoing message hook"),
        ("clearURLs", |s| { s.outgoing_message = false; s.edit_message = false; }, "edit message hook"),
        ("betterGifAltText", |s| s.incoming_message = false, "incoming message hook"),
        ("fakeNitro", |s| s.nitro_capabilities = false, "Nitro capability hooks"),
        ("silentTyping", |s| s.trigger_typing = false, "typing trigger hook"),
        ("secretRingTone", |s| s.sound_cmd_send = false, "sound command hook"),
        ("volumeBooster", |s| s.remote_volume = false, "remote voice volume hook"),
        ("disableCallIdle", |s| { s.call_idle_poll = false; s.afk_move = false; s.afk_disconnect = false; }, "call idle and AFK hooks"),
        ("memberCount", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("vcDoubleClick", |s| s.voice_join_guard = false, "voice join guard hook"),
        ("vcDoubleClick", |s| s.select_channel = false, "channel select hook"),
        ("experiments", |s| s.experiments_page_vis = false, "experiments visibility hook"),
        ("alwaysExpandRoles", |s| s.expand_roles = false, "expand roles hook"),
        ("noTypingAnimation", |s| s.typing_animation = false, "typing animation patch"),
        ("loadingQuotes", |s| s.translate_i18n = false, "i18n translate hook"),
        ("noMosaic", |s| s.mosaic_layout = false, "mosaic layout hooks"),
        ("onePingPerDM", |s| s.message_alert = false, "message alert hook"),
        ("streamerModeOnStream", |s| s.streamer_mode = false, "streamer mode hooks"),
        ("clientTheme", |s| s.mana_theme = false, "ManaTheme hook"),
        ("customIdle", |s| s.idle_task_poll = false, "idle task poll hook"),
        ("gameActivityToggle", |s| s.presence_update = false, "presence update hook"),
        ("messageLogger", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("messageLatency", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("_core/accessGate", |s| s.access_gate = false, "access gate evaluators"),
        ("_core/settings", |s| s.settings = false, "Settings UI hooks"),
        ("openInApp", |s| s.shell_execute_slots = false, "ShellExecuteW import slot"),
        ("noSystemBadge.discordDesktop", |s| { s.taskbar_overlay_patch = false; s.tray_unread_patch = false; }, "taskbar overlay and tray unread patches"),
        ("ircColors", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("ircColors", |s| s.ui_tap_text = false, "UI text model hook"),
        ("hideAttachments", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("hideAttachments", |s| s.ui_tap_display = false, "element display style offset"),
    ];

    for &(id, drop_hook, expected_phrase) in cases {
        let spec = find_spec(id).unwrap_or_else(|| panic!("missing spec {id}"));
        assert_eq!(
            plugin_support_for(spec, TargetPlatform::WINDOWS_X64, Some(&full)),
            PluginSupport::Native,
            "{id} should be Native with full scan"
        );
        let mut scan = full;
        drop_hook(&mut scan);
        let support = plugin_support_for(spec, TargetPlatform::WINDOWS_X64, Some(&scan));
        assert!(
            matches!(support, PluginSupport::UnavailableOnPlatform { kind: UnavailabilityKind::Scan, .. }),
            "{id} must become Scan-unavailable when '{expected_phrase}' is missing, got {support:?}"
        );
        assert_eq!(support.card_badge(), Some("Not available on Windows"));
        let (title, body) = support.modal_notice().expect("modal notice");
        assert_eq!(title, "Not available on Windows");
        assert!(
            body.contains(expected_phrase),
            "{id} modal body must mention '{expected_phrase}', got: {body}"
        );
        assert!(
            !body.contains("Missing:"),
            "{id} modal body must not put capital 'Missing:' mid-sentence: {body}"
        );
    }

    // `customIdle` uses `idle_task_poll`, NOT `presence_update`.
    let mut no_presence = full;
    no_presence.presence_update = false;
    assert_eq!(
        plugin_support_for(find_spec("customIdle").unwrap(), TargetPlatform::WINDOWS_X64, Some(&no_presence)),
        PluginSupport::Native
    );
}

#[test]
fn os_and_arch_rules_use_precise_platform_names_and_keep_notification_volume_native() {
    let mut mac_scan = ScanAvailability::all_present();
    mac_scan.shell_execute_slots = false;
    mac_scan.taskbar_overlay_patch = false;
    mac_scan.tray_unread_patch = false;

    // macOS arm64: ObjC bridges work without PE scan slots; all desktop plugins are Native.
    for id in [
        "openInApp",
        "noSystemBadge.discordDesktop",
        "noF1",
        "vcNarrator",
        "spotifyControls",
        "relationshipNotifier",
        "ircColors",
        "hideAttachments",
        "onePingPerDM",
        "notificationVolume",
    ] {
        let spec = find_spec(id).unwrap();
        assert_eq!(
            plugin_support_for(spec, TargetPlatform::MACOS_ARM64, Some(&mac_scan)),
            PluginSupport::Native,
            "{id} must be Native on macOS arm64"
        );
        assert!(plugin_partial_notice_for(spec, TargetPlatform::MACOS_ARM64, Some(&mac_scan)).is_none());
    }

    // Intel Mac, Windows arm64, Linux: `onePingPerDM` is Arch-unavailable with precise labels;
    // `notificationVolume` stays Native (ring scaling works) with a partial modal note.
    let full = ScanAvailability::all_present();
    for (target, expected_badge, expected_label) in [
        (TargetPlatform::MACOS_X64, "Not available on Intel Mac", "Intel Mac"),
        (TargetPlatform::WINDOWS_ARM64, "Not available on Windows arm64", "Windows arm64"),
        (TargetPlatform::LINUX_X64, "Not available on Linux", "Linux"),
        (TargetPlatform::LINUX_ARM64, "Not available on Linux", "Linux"),
    ] {
        let one_ping = find_spec("onePingPerDM").unwrap();
        let sup = plugin_support_for(one_ping, target, Some(&full));
        assert_eq!(sup.card_badge(), Some(expected_badge));
        let (title, body) = sup.modal_notice().unwrap();
        assert_eq!(title, expected_badge);
        assert!(body.contains(expected_label) && !body.contains("current Discord build"));

        let notif_vol = find_spec("notificationVolume").unwrap();
        assert_eq!(
            plugin_support_for(notif_vol, target, Some(&full)),
            PluginSupport::Native,
            "notificationVolume must stay Native on {expected_label}"
        );
        let note = plugin_partial_notice_for(notif_vol, target, Some(&full))
            .expect("notificationVolume must show partial note where one-shot layout is unverified");
        assert!(note.title.contains(expected_label));
        assert!(note.body.contains("Message sounds") && note.body.contains("ringtones"));

        let ringtone = find_spec("secretRingTone").unwrap();
        assert_eq!(plugin_support_for(ringtone, target, Some(&full)), PluginSupport::Native);
        assert!(plugin_partial_notice_for(ringtone, target, Some(&full)).is_none());
    }

    // Linux: desktop-only OS bridges, relationshipNotifier, and UI-tap plugins are OS-unavailable.
    for id in [
        "noF1",
        "openInApp",
        "replaceGoogleSearch",
        "noSystemBadge.discordDesktop",
        "vcNarrator",
        "spotifyControls",
        "relationshipNotifier",
        "ircColors",
        "hideAttachments",
    ] {
        let spec = find_spec(id).unwrap();
        let sup = plugin_support_for(spec, TargetPlatform::LINUX_X64, Some(&full));
        assert!(
            matches!(sup, PluginSupport::UnavailableOnPlatform { kind: UnavailabilityKind::Os, .. }),
            "{id} must be Os-unavailable on Linux, got {sup:?}"
        );
        assert_eq!(sup.card_badge(), Some("Not available on Linux"));
        let (_, body) = sup.modal_notice().unwrap();
        assert!(body.contains("Linux") && !body.contains("current Discord build"));
    }

    // `noMiddleClickPaste` has no backend on any OS yet (stays hidden and unavailable on Linux too).
    let nmp = find_spec("noMiddleClickPaste").unwrap();
    for target in [
        TargetPlatform::WINDOWS_X64,
        TargetPlatform::MACOS_ARM64,
        TargetPlatform::LINUX_X64,
    ] {
        assert!(plugin_support_for(nmp, target, Some(&full)).is_unavailable_on_platform());
    }
}

#[test]
fn partial_availability_keeps_plugins_native_and_describes_missing_parts() {
    let full = ScanAvailability::all_present();

    // 1. FakeNitro: missing edit/outgoing/incoming is partial; nitro hooks remain Native.
    let mut no_edit = full;
    no_edit.edit_message = false;
    let fn_spec = &FAKENITRO_SPEC;
    assert_eq!(plugin_support_for(fn_spec, TargetPlatform::WINDOWS_X64, Some(&no_edit)), PluginSupport::Native);
    let fn_note = plugin_partial_notice_for(fn_spec, TargetPlatform::WINDOWS_X64, Some(&no_edit)).unwrap();
    assert!(fn_note.body.contains("edit message hook"));

    // 2. The 4 OUTGOING|EDIT plugins: missing edit hook is partial (sending still works).
    for id in ["clearURLs", "customCommands", "sendTimestamps", "unindent"] {
        let spec = find_spec(id).unwrap();
        assert_eq!(plugin_support_for(spec, TargetPlatform::WINDOWS_X64, Some(&no_edit)), PluginSupport::Native);
        let note = plugin_partial_notice_for(spec, TargetPlatform::WINDOWS_X64, Some(&no_edit)).unwrap();
        assert!(note.body.contains("edit message hook"), "{id}: {}", note.body);
    }

    // 3. Required `_core/noTrack`: never unavailable (crash-report blocking needs no hook).
    //    1, 2, or all 3 missing telemetry hooks stay Native with a settings-aware partial note.
    let nt = find_spec("_core/noTrack").unwrap();
    for (label, mutate, expected_ep) in [
        ("science only", (|s: &mut ScanAvailability| s.telemetry_science = false) as fn(&mut ScanAvailability), "/science"),
        ("science+beaker", |s| { s.telemetry_science = false; s.telemetry_beaker = false; }, "/beaker"),
        ("science+metrics", |s| { s.telemetry_science = false; s.telemetry_metrics = false; }, "/metrics/v2"),
        ("beaker+metrics", |s| { s.telemetry_beaker = false; s.telemetry_metrics = false; }, "/beaker, /metrics/v2"),
    ] {
        let mut s = full;
        mutate(&mut s);
        assert_eq!(plugin_support_for(nt, TargetPlatform::WINDOWS_X64, Some(&s)), PluginSupport::Native, "{label}");
        let note = plugin_partial_notice_for(nt, TargetPlatform::WINDOWS_X64, Some(&s)).unwrap();
        assert!(
            note.body.contains(expected_ep)
                && note.body.contains("Disable Analytics")
                && note.body.contains("Enable Sentry")
                && !note.body.contains("remain active"),
            "{label}: {}",
            note.body
        );
    }
    let mut no_telemetry = full;
    no_telemetry.telemetry_science = false;
    no_telemetry.telemetry_beaker = false;
    no_telemetry.telemetry_metrics = false;
    assert_eq!(plugin_support_for(nt, TargetPlatform::WINDOWS_X64, Some(&no_telemetry)), PluginSupport::Native);
    let nt_all_missing = plugin_partial_notice_for(nt, TargetPlatform::WINDOWS_X64, Some(&no_telemetry)).unwrap();
    assert!(
        nt_all_missing.body.contains("analytics uploads are not blocked")
            && nt_all_missing.body.contains("Crash-report blocking")
            && nt_all_missing.body.contains("Enable Sentry"),
        "all-3-missing note: {}",
        nt_all_missing.body
    );

    // 4. `noSystemBadge.discordDesktop` on Windows: missing only tray or only taskbar is partial.
    let mut no_tray = full;
    no_tray.tray_unread_patch = false;
    let badge = find_spec("noSystemBadge.discordDesktop").unwrap();
    assert_eq!(plugin_support_for(badge, TargetPlatform::WINDOWS_X64, Some(&no_tray)), PluginSupport::Native);
    assert!(plugin_partial_notice_for(badge, TargetPlatform::WINDOWS_X64, Some(&no_tray))
        .unwrap()
        .body
        .contains("tray unread"));

    // 5. `disableCallIdle`: missing AFK hooks while DM call idle works is partial.
    let mut no_afk = full;
    no_afk.afk_move = false;
    let dci = find_spec("disableCallIdle").unwrap();
    assert_eq!(plugin_support_for(dci, TargetPlatform::WINDOWS_X64, Some(&no_afk)), PluginSupport::Native);
    assert!(plugin_partial_notice_for(dci, TargetPlatform::WINDOWS_X64, Some(&no_afk))
        .unwrap()
        .body
        .contains("voice AFK move"));

    // 6. `loadingQuotes` branch patch, `PRESENCE` force publish, `musicRichPresence`, `ircColors` GW, `noReplyMention` IN.
    let mut partial = full;
    partial.loading_quote_branch = false;
    partial.presence_force_publish = false;
    partial.gateway_dispatch = false;
    partial.incoming_message = false;
    for (id, needle) in [
        ("loadingQuotes", "loading-quote branch patch"),
        ("gameActivityToggle", "forced presence publish"),
        ("ircColors", "DM-only"),
        ("noReplyMention", "allowlists"),
    ] {
        let spec = find_spec(id).unwrap();
        assert_eq!(plugin_support_for(spec, TargetPlatform::WINDOWS_X64, Some(&partial)), PluginSupport::Native);
        let note = plugin_partial_notice_for(spec, TargetPlatform::WINDOWS_X64, Some(&partial)).unwrap();
        assert!(note.body.contains(needle), "{id}: {}", note.body);
    }
    let mut no_pres = full;
    no_pres.presence_update = false;
    let mrp = find_spec("musicRichPresence").unwrap();
    assert_eq!(plugin_support_for(mrp, TargetPlatform::WINDOWS_X64, Some(&no_pres)), PluginSupport::Native);
    assert!(plugin_partial_notice_for(mrp, TargetPlatform::WINDOWS_X64, Some(&no_pres))
        .unwrap()
        .body
        .contains("RPC publishing"));
}

#[test]
fn static_marks_stay_primary_even_for_plugins_with_missing_scan_backed_hooks() {
    let empty = ScanAvailability::default();
    // These plugins declare real scan-backed hooks (OUTGOING, INCOMING, GATEWAY); static marks must still win.
    for id in ["gifProviderSwitcher", "dearrow", "callTimer"] {
        let spec = find_spec(id).unwrap();
        assert!(!spec.capabilities.is_empty(), "{id} must carry scan-backed caps so this test can fail");
        assert_eq!(
            plugin_support_for(spec, TargetPlatform::WINDOWS_X64, Some(&empty)),
            PluginSupport::NotYetWorking
        );
    }
    assert_eq!(
        plugin_support_for(find_spec("crashHandler").unwrap(), TargetPlatform::WINDOWS_X64, Some(&empty)),
        PluginSupport::UnsupportedOnPhoenix
    );
    assert_eq!(
        plugin_support_for(find_spec("pinDms").unwrap(), TargetPlatform::WINDOWS_X64, Some(&empty)),
        PluginSupport::BuiltIntoDiscord
    );
}
