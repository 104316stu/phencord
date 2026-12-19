//! Unit tests for the `musicRichPresence` WASM Component v0.2 plugin.

use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Grant, GrantV2, ImplementedHooks, MediaTrackSnapshot, Plugin, PluginV2,
    ABI_VERSION_V2,
};
use serde_json::json;

use crate::tests_mock::MockV2Host;
use crate::url_guard::{is_valid_http_url, MAX_LISTENBRAINZ_URL_BYTES};
use crate::{
    build_music_rich_presence, build_music_rpc_snapshot, is_safe_music_api_url,
    listenbrainz_api_base, music_activity_for, parse_lastfm_track, parse_listenbrainz_track,
    MusicRichPresence, MusicRichPresenceSettings, MusicTrackInfo, MUSIC_APP_ID,
};

#[test]
fn manifest_v2_declares_typed_system_grants_and_presence_event() {
    let m = MusicRichPresence::manifest_v2();
    assert_eq!(m.base.abi_version, ABI_VERSION_V2);
    assert_eq!(m.base.id, "musicRichPresence");
    assert_eq!(m.base.name, "MusicRichPresence");
    assert_eq!(m.base.tags, vec!["Activity", "Media"]);
    assert_eq!(m.base.settings.len(), 16);
    assert_eq!(
        m.base.needs,
        vec![Grant::Gateway, Grant::LocalStore, Grant::Notifications]
    );
    assert_eq!(
        m.needs_v2,
        vec![GrantV2::PresenceControl, GrantV2::RpcIpc, GrantV2::Timers]
    );
    assert_eq!(m.gateway_events, vec!["PRESENCE_UPDATE"]);
    assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
    assert!(m.hooks.contains(ImplementedHooks::TIMER_CALLBACK));
}

#[test]
fn music_lastfm_shows_only_the_track_playing_now() {
    let reply = |now: bool| {
        json!({ "recenttracks": { "track": [{
            "name": "Resonance",
            "artist": { "#text": "HOME" },
            "album": { "#text": "Odyssey" },
            "url": "https://www.last.fm/music/HOME/_/Resonance",
            "image": [
                { "size": "small", "#text": "https://lastfm.freetls.fastly.net/i/u/34s/a.png" },
                { "size": "extralarge", "#text": "https://lastfm.freetls.fastly.net/i/u/300x300/a.png" }
            ],
            "@attr": if now { json!({ "nowplaying": "true" }) } else { json!({}) }
        }]}})
    };
    let (track, now) = parse_lastfm_track(&reply(true)).expect("track");
    assert!(now);
    assert_eq!((track.title.as_str(), track.artist.as_str()), ("Resonance", "HOME"));
    assert_eq!(
        track.album_art_url.as_deref(),
        Some("https://lastfm.freetls.fastly.net/i/u/300x300/a.png")
    );
    let settings = MusicRichPresenceSettings {
        scrobbler_backend: "lastfm".to_owned(),
        api_key: "k".to_owned(),
        username: "listener".to_owned(),
        ..MusicRichPresenceSettings::default()
    };
    let shown = music_activity_for(&settings, &track, true, false, false).expect("activity");
    assert_eq!(shown["details"], "Resonance");
    assert_eq!(
        shown["assets"]["large_image"],
        "https://lastfm.freetls.fastly.net/i/u/300x300/a.png"
    );
    let (track, now) = parse_lastfm_track(&reply(false)).expect("track");
    assert!(!now);
    assert!(music_activity_for(&settings, &track, now, false, false).is_none());

    let mut placeholder = reply(true);
    placeholder["recenttracks"]["track"][0]["image"] = json!([
        { "size": "small", "#text": "https://lastfm.freetls.fastly.net/i/u/34s/2a96cbd8b46e442fc41c2b86b821562f.png" },
        { "size": "extralarge", "#text": "https://lastfm.freetls.fastly.net/i/u/300x300/2a96cbd8b46e442fc41c2b86b821562f.png" }
    ]);
    let (track, _) = parse_lastfm_track(&placeholder).expect("track");
    assert_eq!(track.album_art_url, None);
}

#[test]
fn music_settings_shape_activity_and_percent_encode_username() {
    let settings = MusicRichPresenceSettings {
        scrobbler_backend: "listenbrainz".to_owned(),
        username: "phencord_user".to_owned(),
        share_username: true,
        use_listening_status: true,
        name_format: "artist-first".to_owned(),
        hide_with_spotify: true,
        ..MusicRichPresenceSettings::default()
    };
    let track = MusicTrackInfo {
        title: "Resonance".to_owned(),
        artist: "HOME".to_owned(),
        album: "Odyssey".to_owned(),
        track_url: Some("https://listenbrainz.org/track/abc".to_owned()),
        service_name: Some("ListenBrainz".to_owned()),
        ..MusicTrackInfo::default()
    };
    assert!(build_music_rich_presence(&track, true, false, &settings).is_none());
    let act = build_music_rich_presence(&track, false, false, &settings).expect("activity");
    assert_eq!(act["type"], 2);
    assert_eq!(act["name"], "HOME - Resonance");
    assert_eq!(act["assets"]["large_image"], "placeholder");
    assert_eq!(act["buttons"][0], "View ListenBrainz Profile");

    let snap = crate::build_music_rpc_snapshot(&settings, None, Some(&track)).expect("snapshot");
    assert_eq!(snap.api_key, None);
    assert!(snap.share_username);
    assert!(snap.clickable_links);
    assert_eq!(snap.status_display_type, 1);
    assert_eq!(snap.name_format, 2);
    assert_eq!(snap.missing_art, 0);
    assert!(snap.show_logo);
    assert!(snap.show_album_cover);

    // Single-pass template expansion & one-char text omission.
    let single_pass = MusicRichPresenceSettings {
        scrobbler_backend: "lastfm".to_owned(),
        username: "a/b?c#d".to_owned(),
        share_username: true,
        api_key: "super_secret_key".to_owned(),
        status_name: "{artist} - {title}".to_owned(),
        status_display_type: "track".to_owned(),
        ..MusicRichPresenceSettings::default()
    };
    let evil_track = MusicTrackInfo {
        title: "X".to_owned(),
        artist: "{title}".to_owned(),
        album: "O".to_owned(),
        ..MusicTrackInfo::default()
    };
    let act2 = build_music_rich_presence(&evil_track, false, false, &single_pass).expect("act");
    assert_eq!(act2["name"], "{title} - X");
    assert_eq!(act2["status_display_type"], 2);
    assert!(act2.get("details").is_none());
    assert!(act2["assets"].get("large_text").is_none());
    assert_eq!(
        act2["metadata"]["button_urls"][0],
        "https://www.last.fm/user/a%2Fb%3Fc%23d"
    );
    assert!(act2["metadata"].get("scrobbler_api").is_none());
    assert!(act2["metadata"].get("has_api_key").is_none());

    let snap2 =
        crate::build_music_rpc_snapshot(&single_pass, None, Some(&evil_track)).expect("snapshot2");
    assert_eq!(snap2.api_key.as_deref(), Some("super_secret_key"));
    assert_eq!(snap2.status_display_type, 2);
    assert_eq!(snap2.name_format, 0);
}

#[test]
fn music_self_hosted_listenbrainz_never_falls_back_to_public_server() {
    let bad = MusicRichPresenceSettings {
        scrobbler_backend: "listenbrainz-compatible".to_owned(),
        username: "listener".to_owned(),
        instance_base_url: "http://192.168.1.5:8100".to_owned(),
        ..MusicRichPresenceSettings::default()
    };
    assert_eq!(listenbrainz_api_base(&bad), None);

    let good = MusicRichPresenceSettings {
        scrobbler_backend: "listenbrainz-compatible".to_owned(),
        username: "dj_rust".to_owned(),
        instance_base_url: "https://lb.example.org/".to_owned(),
        instance_api_base_url: "https://api.lb.example.org/1/".to_owned(),
        status_name: "Vinyl Deck".to_owned(),
        use_listening_status: true,
        ..MusicRichPresenceSettings::default()
    };
    assert_eq!(
        listenbrainz_api_base(&good).as_deref(),
        Some("https://api.lb.example.org")
    );
    let snap = build_music_rpc_snapshot(&good, None, None).expect("snapshot");
    assert_eq!(snap.provider, "listenbrainz-compatible");
    assert_eq!(snap.username, "dj_rust");
    assert_eq!(snap.api_base.as_deref(), Some("https://api.lb.example.org"));
    assert_eq!(snap.activity_type, 2);
    assert!(snap.hide_when_paused);

    let fallback = MusicRichPresenceSettings {
        instance_api_base_url: String::new(),
        ..good
    };
    assert_eq!(
        listenbrainz_api_base(&fallback).as_deref(),
        Some("https://lb.example.org")
    );

    let public = MusicRichPresenceSettings {
        scrobbler_backend: "listenbrainz".to_owned(),
        username: "listener".to_owned(),
        ..MusicRichPresenceSettings::default()
    };
    assert_eq!(
        listenbrainz_api_base(&public).as_deref(),
        Some("https://api.listenbrainz.org")
    );

    let reply = json!({ "payload": { "listens": [{ "track_metadata": {
        "track_name": "Resonance", "artist_name": "HOME", "release_name": "Odyssey",
        "mbid_mapping": { "recording_mbid": "r-1", "caa_release_mbid": "c-1" },
        "additional_info": { "release_mbid": "rel-1" }
    }}]}});
    let track = parse_listenbrainz_track(&reply).expect("track");
    assert_eq!(
        track.track_url.as_deref(),
        Some("https://musicbrainz.org/recording/r-1")
    );
    assert_eq!(
        track.album_art_url.as_deref(),
        Some("https://coverartarchive.org/release/c-1/front-250")
    );
    assert!(parse_listenbrainz_track(&json!({ "payload": { "listens": [] } })).is_none());
}

#[test]
fn music_rpc_lifecycle_checks_event_name_hides_with_spotify_and_omits_api_key_from_store() {
    let mut host = MockV2Host::for_mrp();
    host.current_user_id = Some("42".to_owned());
    host.own_rpc_ids = vec!["999".to_owned()];
    host.set_str("scrobblerBackend", "listenbrainz-compatible");
    host.set_str("username", "dj_rust");
    host.set_str("apiKey", "SECRET_KEY");
    host.set_str("instanceBaseURL", "https://lb.example.org/1/");
    host.set_bool("hideWithSpotify", true);
    host.media = Some(MediaTrackSnapshot {
        is_playing: true,
        title: "Resonance".to_owned(),
        artist: "HOME".to_owned(),
        album: Some("Odyssey".to_owned()),
        duration_ms: Some(212_000),
        position_ms: Some(10_000),
        track_url: None,
    });

    let mut plugin = MusicRichPresence::default();
    {
        let mut cx = Cx::new(&mut host);
        plugin.enable(&mut cx).unwrap();
    }
    let stored = host.store.get("state").expect("state stored");
    assert!(!stored.contains("SECRET_KEY"));

    let mut cx = Cx::new(&mut host);
    // Unrelated event name is ignored before JSON parsing.
    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "MESSAGE_CREATE".to_owned(),
            payload_json: "{not valid json".to_owned(),
            current_user_id: Some("42".to_owned()),
        },
    );
    assert!(!plugin.spotify_running());

    // Own RPC app IDs and Custom Status (type 4) are ignored.
    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "PRESENCE_UPDATE".to_owned(),
            payload_json: json!({
                "user": { "id": "42" },
                "activities": [
                    { "type": 4, "name": "Custom Status" },
                    { "type": 0, "name": "Mine", "application_id": MUSIC_APP_ID }
                ]
            })
            .to_string(),
            current_user_id: Some("42".to_owned()),
        },
    );
    assert!(!plugin.spotify_running());
    assert!(!plugin.other_activity_running());

    let mut cx_v2 = CxV2::new(&mut host);
    plugin.on_timer(&mut cx_v2, 1, 15_000);
    assert_eq!(host.timers.len(), 1);
    assert_eq!(host.media_refreshes, 0);
    assert_eq!(host.validated_lb_inputs, vec!["https://lb.example.org"]);
    assert!(host.rpc_updates.last().unwrap().is_some());

    // Spotify activity sets both `spotify_running` and `other_activity_running` (native parity).
    let mut cx = Cx::new(&mut host);
    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "PRESENCE_UPDATE".to_owned(),
            payload_json: json!({
                "user": { "id": "42" },
                "activities": [{ "type": 2, "name": "Spotify" }]
            })
            .to_string(),
            current_user_id: Some("42".to_owned()),
        },
    );
    assert!(plugin.spotify_running());
    assert!(plugin.other_activity_running());
    let mut cx_v2 = CxV2::new(&mut host);
    plugin.on_timer(&mut cx_v2, 1, 30_000);
    assert_eq!(host.rpc_updates.last(), Some(&None));
}

#[test]
fn music_presence_update_parity_null_activities_and_debug_redaction() {
    let settings = MusicRichPresenceSettings {
        api_key: "SUPER_SECRET_LASTFM_KEY".to_owned(),
        ..MusicRichPresenceSettings::default()
    };
    let debug = format!("{settings:?}");
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(!debug.contains("SUPER_SECRET_LASTFM_KEY"), "{debug}");

    // `hideWithActivity: true, hideWithSpotify: false` still hides on built-in Spotify.
    let mut host = MockV2Host::for_mrp();
    host.current_user_id = Some("42".to_owned());
    host.set_str("username", "dj_rust");
    host.set_bool("hideWithSpotify", false);
    host.set_bool("hideWithActivity", true);
    let mut plugin = MusicRichPresence::default();
    {
        let mut cx = Cx::new(&mut host);
        plugin.enable(&mut cx).unwrap();
        plugin.on_gateway_event(
            &mut cx,
            &GatewayEvent {
                name: "PRESENCE_UPDATE".to_owned(),
                payload_json: json!({
                    "user": { "id": "42" },
                    "activities": [{ "type": 2, "name": "Spotify" }]
                })
                .to_string(),
                current_user_id: Some("42".to_owned()),
            },
        );
    }
    assert!(plugin.spotify_running());
    assert!(plugin.other_activity_running());
    {
        let mut cx_v2 = CxV2::new(&mut host);
        plugin.on_timer(&mut cx_v2, 1, 15_000);
    }
    assert_eq!(host.rpc_updates.last(), Some(&None));

    // Third-party RPC app named "Spotify" with non-own application_id counts only as other.
    {
        let mut cx = Cx::new(&mut host);
        plugin.on_gateway_event(
            &mut cx,
            &GatewayEvent {
                name: "PRESENCE_UPDATE".to_owned(),
                payload_json: json!({
                    "user": { "id": "42" },
                    "activities": [{ "type": 2, "name": "Spotify", "application_id": "555555" }]
                })
                .to_string(),
                current_user_id: Some("42".to_owned()),
            },
        );
    }
    assert!(!plugin.spotify_running());
    assert!(plugin.other_activity_running());

    // Explicit `"activities": null` deserializes cleanly and clears flags.
    {
        let mut cx = Cx::new(&mut host);
        plugin.on_gateway_event(
            &mut cx,
            &GatewayEvent {
                name: "PRESENCE_UPDATE".to_owned(),
                payload_json: json!({
                    "user": { "id": "42" },
                    "activities": null
                })
                .to_string(),
                current_user_id: Some("42".to_owned()),
            },
        );
    }
    assert!(!plugin.spotify_running());
    assert!(!plugin.other_activity_running());
    {
        let mut cx_v2 = CxV2::new(&mut host);
        plugin.on_timer(&mut cx_v2, 1, 30_000);
    }
    assert!(host.rpc_updates.last().unwrap().is_some());
}

#[test]
fn music_url_guard_blocks_ipv6_ssrf_and_enforces_256b_listenbrainz_cap() {
    assert!(is_valid_http_url("https://[2606:4700:4700::1111]/"));
    assert!(is_safe_music_api_url("https://lb.example.org"));
    let overlong_lb = format!(
        "https://lb.example.org/{}",
        "a".repeat(MAX_LISTENBRAINZ_URL_BYTES)
    );
    assert!(!is_safe_music_api_url(&overlong_lb));
    let settings = MusicRichPresenceSettings {
        scrobbler_backend: "listenbrainz-compatible".to_owned(),
        instance_base_url: overlong_lb.clone(),
        ..MusicRichPresenceSettings::default()
    };
    assert_eq!(listenbrainz_api_base(&settings), None);

    let mut host = MockV2Host::for_mrp();
    host.set_str("scrobblerBackend", "listenbrainz-compatible");
    host.set_str("instanceBaseURL", &overlong_lb);
    let mut plugin = MusicRichPresence::default();
    let mut cx = Cx::new(&mut host);
    plugin.enable(&mut cx).unwrap();
    assert_eq!(host.toasts.len(), 1);

    let overlong_label = format!("https://{}.com/", "a".repeat(64));
    for bad in [
        "https://192.0.0.1/",
        "https://192.0.2.1/",
        "https://198.18.0.1/",
        "https://198.51.100.1/",
        "https://203.0.113.1/",
        "https://[::127.0.0.1]/",
        "https://[::169.254.169.254]/",
        "https://[::ffff:127.0.0.1]/",
        "https://[::ffff:0:127.0.0.1]/",
        "https://[64:ff9b::127.0.0.1]/",
        "https://[64:ff9b:1::10.0.0.1]/",
        "https://[2002:7f00:0001::]/",
        "https://[2001::1]/",
        "https://[2001:2::1]/",
        "https://[2001:10::1]/",
        "https://[2001:20::1]/",
        "https://[2001:db8::1]/",
        "https://[100::1]/",
        "https://[fec0::1]/",
        "https://[example.com]/",
        "https://[1.1.1.1]/",
        "https://intranet/",
        overlong_label.as_str(),
    ] {
        assert!(!is_safe_music_api_url(bad), "expected reject for {bad}");
    }
}
