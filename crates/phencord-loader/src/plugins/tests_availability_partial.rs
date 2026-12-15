//! Unit tests for OS/architecture availability rules, partial availability notes,
//! and static mark precedence over missing scan-backed hooks.

use super::availability::{ScanAvailability, TargetPlatform, UnavailabilityKind};
use super::support::{plugin_partial_notice_for, plugin_support_for};
use super::*;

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
        assert!(
            plugin_partial_notice_for(spec, TargetPlatform::MACOS_ARM64, Some(&mac_scan)).is_none()
        );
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

    // 1. FakeNitro: missing edit/outgoing/incoming or individual Nitro hooks is partial.
    let mut no_edit = full;
    no_edit.edit_message = false;
    let fn_spec = &FAKENITRO_SPEC;
    assert_eq!(plugin_support_for(fn_spec, TargetPlatform::WINDOWS_X64, Some(&no_edit)), PluginSupport::Native);
    let fn_note = plugin_partial_notice_for(fn_spec, TargetPlatform::WINDOWS_X64, Some(&no_edit)).unwrap();
    assert!(fn_note.body.contains("edit message hook") && !fn_note.body.contains("sticker"));

    let mut no_out = full;
    no_out.outgoing_message = false;
    assert_eq!(plugin_support_for(fn_spec, TargetPlatform::WINDOWS_X64, Some(&no_out)), PluginSupport::Native);
    assert!(plugin_partial_notice_for(fn_spec, TargetPlatform::WINDOWS_X64, Some(&no_out))
        .unwrap()
        .body
        .contains("outgoing message hook"));

    let mut no_in = full;
    no_in.incoming_message = false;
    assert_eq!(plugin_support_for(fn_spec, TargetPlatform::WINDOWS_X64, Some(&no_in)), PluginSupport::Native);
    assert!(plugin_partial_notice_for(fn_spec, TargetPlatform::WINDOWS_X64, Some(&no_in))
        .unwrap()
        .body
        .contains("incoming message hook"));

    let mut no_themes = full;
    no_themes.nitro_custom_themes = false;
    assert_eq!(plugin_support_for(fn_spec, TargetPlatform::WINDOWS_X64, Some(&no_themes)), PluginSupport::Native);
    assert!(plugin_partial_notice_for(fn_spec, TargetPlatform::WINDOWS_X64, Some(&no_themes))
        .unwrap()
        .body
        .contains("custom themes"));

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
        ("gameActivityToggle", "presence changes apply on Discord's next presence update"),
        ("autoDndWhilePlaying.discordDesktop", "presence changes apply on Discord's next presence update"),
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
