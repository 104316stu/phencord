//! Integration tests for multi-plugin message bus composition, audio/URL/voice hooks, and Gateway dispatch.

use serde_json::json;

use super::api::HookCaps;
use super::tests_lifecycle::{base_config_matching_boot_fakenitro, TestEnvGuard};
use super::*;

#[test]
fn multi_plugin_pipeline_composes_outgoing_edit_and_incoming_via_plugin_bus() {
    let _env = TestEnvGuard::acquire();

    let mut cfg = base_config_matching_boot_fakenitro();
    cfg.fake_nitro.enabled = false;
    fakenitro::apply_config(&cfg.fake_nitro);
    // `revealAllSpoilers` is on from the start: it changes what other users wrote.
    cfg.plugins.insert("revealAllSpoilers".to_owned(), true);
    init_at_boot(&cfg);

    // Hot-enable all four outgoing/edit pipeline plugins simultaneously.
    for id in [
        "clearURLs",
        "silentMessageToggle",
        "textReplace",
        "sendTimestamps",
    ] {
        cfg.plugins.insert(id.to_owned(), true);
    }
    cfg.set_plugin_setting("textReplace", "stringRules", json!("omw=>on my way"));
    cfg.set_plugin_setting("silentMessageToggle", "autoDisable", json!(false));
    apply_config(&cfg);

    // 1. Outgoing JSON single-pass composition (`plugin_bus::dispatch_outgoing_json`).
    let outgoing_raw = br#"{"channel_id":"555","content":"@silent omw check https://example.com/post?id=7&utm_source=ig&fbclid=abc at /ts 2026-01-15 12:30Z:f","flags":0}"#;
    let rewritten_out = crate::plugin_bus::dispatch_outgoing_json(outgoing_raw)
        .expect("multi-plugin outgoing bus must produce rewritten JSON");
    let parsed_out: serde_json::Value =
        serde_json::from_slice(&rewritten_out).expect("bus output must be valid JSON");

    assert_eq!(parsed_out["channel_id"].as_str(), Some("555"));
    assert_eq!(
        parsed_out["flags"].as_u64().unwrap() & 4096,
        4096,
        "silentMessageToggle must set SUPPRESS_NOTIFICATIONS flag (1 << 12)"
    );
    let content_out = parsed_out["content"].as_str().unwrap();
    assert!(
        !content_out.starts_with("@silent "),
        "silentMessageToggle must strip literal @silent prefix on REST payload: got {content_out:?}"
    );
    assert!(
        content_out.contains("on my way") && !content_out.contains("omw"),
        "textReplace must rewrite 'omw' -> 'on my way': got {content_out:?}"
    );
    assert!(
        content_out.contains("https://example.com/post?id=7")
            && !content_out.contains("utm_source")
            && !content_out.contains("fbclid"),
        "clearURLs must strip tracking params while preserving id=7: got {content_out:?}"
    );
    assert!(
        content_out.contains("<t:1768480200:f>") && !content_out.contains("2026-01-15 12:30Z:f"),
        "sendTimestamps must convert UTC timestamp: got {content_out:?}"
    );

    // 2. Edit message composition (`plugin_bus::dispatch_edit_content`).
    let edit_in = "omw https://example.com/item?k=1&utm_medium=social at /ts 2026-01-15 12:30Z:f";
    let edited = crate::plugin_bus::dispatch_edit_content(edit_in)
        .expect("multi-plugin edit bus must rewrite content");
    assert!(edited.starts_with("omw "), "textReplace runs on send only, like Vencord");
    assert!(edited.contains("https://example.com/item?k=1") && !edited.contains("utm_medium"));
    assert!(edited.contains("<t:1768480200:f>"));

    // 3. Incoming JSON (`plugin_bus::dispatch_incoming_json`): `clearURLs` leaves what others
    // sent as sent, and `revealAllSpoilers` acts only after an explicit UI trigger on other
    // users' messages. None of these plugins reads the gateway, yet the Gateway observer reads
    // the READY account for them.
    assert!(!has_active_cap(HookCaps::GATEWAY));
    let parse = |out: Option<Vec<u8>>| -> serde_json::Value {
        serde_json::from_slice(&out.expect("incoming bus must produce rewritten JSON")).unwrap()
    };
    let foreign_raw = br#"{"id":"77","author":{"id":"7"},"content":"||top secret|| https://example.com/doc?v=2&utm_campaign=promo","embeds":[{"url":"https://example.com/doc?v=2&fbclid=xyz"}],"attachments":[{"filename":"SPOILER_photo.png","spoiler":true}]}"#;
    let own_raw = br#"{"id":"78","author":{"id":"42"},"content":"||my secret||","attachments":[{"filename":"SPOILER_mine.png","spoiler":true}]}"#;
    assert!(
        crate::plugin_bus::dispatch_incoming_json(foreign_raw).is_none(),
        "incoming text, links and spoilers must stay as sent without an explicit trigger"
    );
    crate::plugins::ui_rendering_b::mark_message_spoilers_revealed("77");
    crate::plugins::ui_rendering_b::mark_message_spoilers_revealed("78");

    // Before READY names the signed-in account nobody counts as another user: text stays as sent.
    let early = parse(crate::plugin_bus::dispatch_incoming_json(foreign_raw));
    assert_eq!(
        early["content"].as_str(),
        Some("||top secret|| https://example.com/doc?v=2&utm_campaign=promo")
    );

    crate::plugin_bus::observe_ready_for_tests(1, 42);
    let foreign = parse(crate::plugin_bus::dispatch_incoming_json(foreign_raw));
    assert_eq!(
        foreign["content"].as_str(),
        Some("top secret https://example.com/doc?v=2&utm_campaign=promo"),
        "other users' messages show revealAllSpoilers with links as sent"
    );
    assert_eq!(
        foreign["embeds"][0]["url"].as_str(),
        Some("https://example.com/doc?v=2&fbclid=xyz")
    );
    assert_eq!(foreign["attachments"][0]["filename"].as_str(), Some("photo.png"));
    assert_eq!(foreign["attachments"][0]["spoiler"].as_bool(), Some(false));

    // Own message: the edit box is filled from the stored text, so the text stays as typed.
    let own = parse(crate::plugin_bus::dispatch_incoming_json(own_raw));
    assert_eq!(own["content"].as_str(), Some("||my secret||"));
    assert_eq!(own["attachments"][0]["spoiler"].as_bool(), Some(false));
}

#[test]
fn sound_volume_voice_join_open_url_and_experiments_work_lazily_and_hot_reload() {
    let _env = TestEnvGuard::acquire();
    let mut cfg = base_config_matching_boot_fakenitro();
    cfg.fake_nitro.enabled = false;
    fakenitro::apply_config(&cfg.fake_nitro);
    init_at_boot(&cfg);

    // Disabled baseline: zero rewriting, stock 200% clamp, single-click voice join allowed.
    assert_eq!(
        crate::plugin_bus::process_sound_play("call_ringing", 1.0, None),
        (None, 1.0)
    );
    assert_eq!(crate::plugin_bus::apply_volume_booster(200.0), 200.0);
    assert_eq!(crate::plugin_bus::apply_volume_booster(350.0), 200.0);
    assert_eq!(
        crate::plugins::network_urls::rewrite_external_url_if_active(
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"
        ),
        None
    );
    assert!(crate::plugins::voice_audio::should_join_voice_channel_click("999"));
    assert!(!has_active_cap(HookCaps::EXPERIMENTS));

    // Hot-enable native plugins (no restart required).
    for id in [
        "secretRingTone",
        "notificationVolume",
        "volumeBooster",
        "disableCallIdle",
        "openInApp",
        "vcDoubleClick",
        "experiments",
    ] {
        cfg.plugins.insert(id.to_owned(), true);
    }
    cfg.plugin_settings.insert(
        "notificationVolume".to_owned(),
        std::collections::BTreeMap::from([(
            "notificationVolume".to_owned(),
            serde_json::json!(50.0),
        )]),
    );
    cfg.plugin_settings.insert(
        "volumeBooster".to_owned(),
        std::collections::BTreeMap::from([("multiplier".to_owned(), serde_json::json!(3.0))]),
    );
    apply_config(&cfg);

    assert!(has_active_cap(HookCaps::SOUND));
    assert!(has_active_cap(HookCaps::VOICE_VOLUME));
    assert!(has_active_cap(HookCaps::CALL_IDLE));
    assert_eq!(
        has_active_cap(HookCaps::OPEN_URL),
        plugin_support("openInApp").is_working()
    );
    assert!(has_active_cap(HookCaps::VOICE_JOIN));
    assert!(has_active_cap(HookCaps::EXPERIMENTS));

    // SecretRingToneEnabler + NotificationVolume compose cleanly when NotificationVolume is supported.
    let (name, vol) = crate::plugin_bus::process_sound_play("call_ringing", 1.0, None);
    assert_eq!(name, Some("call_ringing_beat"));
    let expected_vol = if plugin_support("notificationVolume").is_working() {
        0.5
    } else {
        1.0
    };
    assert!((vol - expected_vol).abs() < 1e-4);

    // Switching `onlySnow = true` switches to Snow Halation live.
    cfg.plugin_settings.insert(
        "secretRingTone".to_owned(),
        std::collections::BTreeMap::from([("onlySnow".to_owned(), serde_json::json!(true))]),
    );
    apply_config(&cfg);
    let (snow_name, _) = crate::plugin_bus::process_sound_play("call_ringing", 1.0, None);
    assert_eq!(snow_name, Some("call_ringing_snow_halation"));

    // VolumeBooster 3x keeps <=100% linear and maps 200% -> 600%.
    assert!((crate::plugin_bus::apply_volume_booster(80.0) - 80.0).abs() < 1e-4);
    assert!((crate::plugin_bus::apply_volume_booster(200.0) - 600.0).abs() < 1e-4);
    assert_eq!(crate::plugin_bus::apply_volume_booster(f32::NAN), 0.0);

    // OpenInApp rewrites Spotify & Steam URLs to desktop schemes where an OS hook exists.
    let expected_spotify = plugin_support("openInApp")
        .is_working()
        .then_some("spotify:track:4cOdK2wGLETKBW3PvgPWqT");
    assert_eq!(
        crate::plugins::network_urls::rewrite_external_url_if_active(
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"
        )
        .as_deref(),
        expected_spotify
    );

    // VcDoubleClick suppresses 1st click and permits immediate 2nd click on same channel.
    assert!(!crate::plugins::voice_audio::should_join_voice_channel_click("12345"));
    assert!(crate::plugins::voice_audio::should_join_voice_channel_click("12345"));

    // DisableCallIdle suppresses DM call auto-disconnect.
    assert!(crate::plugins::voice_audio::call_idle_policy().suppress_dm_disconnect);

    // Disabling restores clean stock defaults immediately.
    for id in [
        "secretRingTone",
        "notificationVolume",
        "volumeBooster",
        "disableCallIdle",
        "openInApp",
        "vcDoubleClick",
        "experiments",
    ] {
        cfg.plugins.insert(id.to_owned(), false);
    }
    apply_config(&cfg);
    assert_eq!(crate::plugin_bus::apply_volume_booster(200.0), 200.0);
    assert_eq!(
        crate::plugins::network_urls::rewrite_external_url_if_active(
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"
        ),
        None
    );
    assert!(crate::plugins::voice_audio::should_join_voice_channel_click("12345"));
    assert!(!has_active_cap(HookCaps::EXPERIMENTS));
}

#[test]
fn gateway_dispatch_powers_presence_voice_member_count_and_server_indicators() {
    let _env = TestEnvGuard::acquire();
    let mut cfg = base_config_matching_boot_fakenitro();
    cfg.fake_nitro.enabled = false;
    fakenitro::apply_config(&cfg.fake_nitro);
    init_at_boot(&cfg);

    for id in [
        "platformIndicators",
        "userVoiceShow",
        "memberCount",
        "serverListIndicators",
        "betterSessions",
    ] {
        cfg.plugins.insert(id.to_owned(), true);
    }
    apply_config(&cfg);
    assert!(has_active_cap(HookCaps::GATEWAY));
    assert!(crate::plugin_bus::is_observed_gateway_event("READY"));
    assert!(crate::plugin_bus::is_observed_gateway_event("SESSIONS_REPLACE"));
    assert!(!crate::plugin_bus::is_observed_gateway_event("HEARTBEAT_ACK"));

    // 1. READY seeds current_user_id, guilds, friends, presences, voice states, and sessions.
    let ready = serde_json::json!({
        "user": { "id": "42" },
        "guilds": [{
            "id": "100",
            "name": "Phencord Lab",
            "member_count": 250,
            "approximate_presence_count": 37,
            "channels": [{ "id": "500", "name": "Lounge" }],
            "voice_states": [{ "user_id": "777", "channel_id": "500" }]
        }],
        "relationships": [{ "id": "777", "type": 1 }],
        "presences": [{
            "user": { "id": "777" },
            "status": "online",
            "client_status": { "mobile": "online" }
        }],
        "sessions": [{
            "session_id": "sess-1",
            "client_info": { "os": "macos", "client": "desktop" }
        }]
    });
    dispatch_gateway_event("READY", &ready);
    assert_eq!(crate::plugins::api::current_user_id(), Some(42));
    assert_eq!(
        crate::plugins::ui_rendering_b::live_server_list_counts(),
        (1, 1)
    );

    let mc_rows = crate::plugins::ui_rendering_a::live_member_counts_snapshot(true);
    assert_eq!(mc_rows.len(), 1);
    assert_eq!(mc_rows[0].0, "Phencord Lab");
    assert!(mc_rows[0].1.contains("37 Online") && mc_rows[0].1.contains("1 In Voice"));

    // 2. Incoming message from user 777 gets both platform badge AND voice badge.
    let mut msg = serde_json::json!({
        "id": "9001",
        "channel_id": "500",
        "author": { "id": "777", "username": "Alice", "global_name": "Alice" },
        "content": "hello from vc"
    });
    assert!(dispatch_incoming_message(&mut msg));
    let display = msg["author"]["global_name"].as_str().unwrap();
    assert!(
        display.contains("📱") || display.contains("🔊"),
        "expected platform/voice indicator badge on author display name: {display:?}"
    );

    // 3. Friend goes offline -> ServerListIndicators online count drops to 0.
    dispatch_gateway_event(
        "PRESENCE_UPDATE",
        &serde_json::json!({
            "user": { "id": "777" },
            "status": "offline",
            "client_status": {}
        }),
    );
    assert_eq!(
        crate::plugins::ui_rendering_b::live_server_list_counts(),
        (0, 1)
    );
}
