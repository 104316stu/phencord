//! Unit tests for the `spotifyControls` WASM Component v0.2 plugin.

use std::collections::{BTreeMap, BTreeSet};

use phencord_sdk::{
    Cx, CxV2, Grant, GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks, LogLevel,
    MediaCommand, MediaTrackSnapshot, NarratorUtterance, Plugin, PluginV2, SettingReader,
    ThemeToken, UiActionEvent, UiBadge, UiMenuItem, UiPanelItem, ABI_VERSION_V2,
};
use serde_json::Value;

use crate::state::{status_panel_item, MAX_METADATA_BYTES, MAX_PANEL_SNAPSHOT_BYTES};
use crate::{
    build_panel_snapshot_json, format_spotify_link, format_status_line, keep_paused_track,
    media_snapshot_to_track, SpotifyControls, SpotifyTrackState, ACTION_NEXT, ACTION_PLAY_PAUSE,
    ACTION_PREV, PANEL_ID, PANEL_NEXT_ITEM_ID, PANEL_PLAY_PAUSE_ITEM_ID, PANEL_PREV_ITEM_ID,
    PANEL_STATUS_ITEM_ID, POLL_INTERVAL_MS,
};

#[derive(Default)]
struct MockV2Host {
    grants: BTreeSet<Grant>,
    grants_v2: BTreeSet<GrantV2>,
    panel_items: BTreeMap<String, UiPanelItem>,
    panels: BTreeMap<String, String>,
    panel_publish_count: usize,
    media: Option<MediaTrackSnapshot>,
    media_refreshes: usize,
    media_commands: Vec<MediaCommand>,
    timers: Vec<(u64, u64, bool)>,
    next_timer_id: u64,
}

impl MockV2Host {
    fn for_spotify() -> Self {
        let m = SpotifyControls::manifest_v2();
        Self {
            grants: m.base.needs.into_iter().collect(),
            grants_v2: m.needs_v2.into_iter().collect(),
            next_timer_id: 1,
            ..Self::default()
        }
    }
}

impl SettingReader for MockV2Host {
    fn get_bool(&self, _: &str) -> Option<bool> {
        None
    }
    fn get_string(&self, _: &str) -> Option<String> {
        None
    }
    fn get_number(&self, _: &str) -> Option<f64> {
        None
    }
}

impl HostApi for MockV2Host {
    fn log(&mut self, _: LogLevel, _: &str) {}
    fn now_ms(&mut self) -> Result<u64, HostError> {
        Ok(0)
    }
    fn unix_ms(&mut self) -> Result<u64, HostError> {
        Ok(0)
    }
    fn store_get(&mut self, _: &str) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn store_set(&mut self, _: &str, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn store_remove(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn store_clear(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn is_own_account(&mut self, _: &str) -> Result<bool, HostError> {
        Ok(false)
    }
    fn is_foreign_user(&mut self, _: &str) -> Result<bool, HostError> {
        Ok(false)
    }
    fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn emit_local_notice(&mut self, _: &str, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn set_call_idle_policy(&mut self, _: bool, _: bool) -> Result<(), HostError> {
        Ok(())
    }
    fn set_notification_volume_scale(&mut self, _: Option<f32>) -> Result<(), HostError> {
        Ok(())
    }
    fn set_volume_boost(&mut self, _: Option<f64>) -> Result<(), HostError> {
        Ok(())
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        Ok(None)
    }
    fn request_streamer_mode(&mut self, _: bool) -> Result<(), HostError> {
        Ok(())
    }
    fn narrator_speak(&mut self, _: &NarratorUtterance) -> Result<(), HostError> {
        Ok(())
    }
    fn narrator_stop(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn show_toast(&mut self, _: &str, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn upsert_badge(&mut self, _: &UiBadge) -> Result<(), HostError> {
        Ok(())
    }
    fn remove_badge(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn upsert_panel_item(&mut self, item: &UiPanelItem) -> Result<(), HostError> {
        if !self.grants.contains(&Grant::UiSurface) {
            return Err(HostError::PermissionDenied);
        }
        self.panel_items.insert(item.id.clone(), item.clone());
        Ok(())
    }
    fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
        self.panel_items.remove(id);
        Ok(())
    }
    fn register_menu_item(&mut self, _: &UiMenuItem) -> Result<(), HostError> {
        Ok(())
    }
    fn unregister_menu_item(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn set_css(&mut self, _: &str) -> Result<(), HostError> {
        Ok(())
    }
    fn clear_css(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn set_semantic_tokens(&mut self, _: &[ThemeToken]) -> Result<(), HostError> {
        Ok(())
    }
    fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn request_refresh(&mut self) -> Result<(), HostError> {
        Ok(())
    }
}

impl HostApiV2 for MockV2Host {
    fn publish_panel_snapshot(
        &mut self,
        panel_id: &str,
        snapshot_json: &str,
    ) -> Result<(), HostError> {
        if !self.grants_v2.contains(&GrantV2::SettingsPanelSnapshot) {
            return Err(HostError::PermissionDenied);
        }
        self.panel_publish_count += 1;
        self.panels
            .insert(panel_id.to_owned(), snapshot_json.to_owned());
        Ok(())
    }

    fn clear_panel_snapshot(&mut self, panel_id: &str) -> Result<(), HostError> {
        self.panels.remove(panel_id);
        Ok(())
    }

    fn set_timer(&mut self, interval_ms: u64, repeating: bool) -> Result<u64, HostError> {
        if !self.grants_v2.contains(&GrantV2::Timers) {
            return Err(HostError::PermissionDenied);
        }
        let id = self.next_timer_id;
        self.next_timer_id += 1;
        self.timers.push((id, interval_ms, repeating));
        Ok(id)
    }

    fn get_media_snapshot(&mut self) -> Result<Option<MediaTrackSnapshot>, HostError> {
        if !self.grants_v2.contains(&GrantV2::MediaControl) {
            return Err(HostError::PermissionDenied);
        }
        Ok(self.media.clone())
    }

    fn request_media_refresh(&mut self) -> Result<(), HostError> {
        if !self.grants_v2.contains(&GrantV2::MediaControl) {
            return Err(HostError::PermissionDenied);
        }
        self.media_refreshes += 1;
        Ok(())
    }

    fn send_media_command(&mut self, cmd: MediaCommand) -> Result<(), HostError> {
        if !self.grants_v2.contains(&GrantV2::MediaControl) {
            return Err(HostError::PermissionDenied);
        }
        self.media_commands.push(cmd);
        Ok(())
    }
}

#[test]
fn manifest_v2_declares_media_panel_and_timer_grants() {
    let m = SpotifyControls::manifest_v2();
    assert_eq!(m.base.abi_version, ABI_VERSION_V2);
    assert_eq!(m.base.id, "spotifyControls");
    assert_eq!(m.base.name, "SpotifyControls");
    assert_eq!(m.base.tags, vec!["Media", "Activity"]);
    assert!(m.base.settings.is_empty());
    assert_eq!(m.base.needs, vec![Grant::UiSurface]);
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::MediaControl,
            GrantV2::SettingsPanelSnapshot,
            GrantV2::Timers
        ]
    );
    assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
    assert!(m.hooks.contains(ImplementedHooks::TIMER_CALLBACK));
}

#[test]
fn format_spotify_link_and_keep_paused_track_match_native() {
    assert_eq!(
        format_spotify_link("track", "4cOdK2wGLETKBW3PvgPWqT", true).as_deref(),
        Some("spotify:track:4cOdK2wGLETKBW3PvgPWqT")
    );
    assert_eq!(
        format_spotify_link("album", "6dVIqQ8qmQ5GBnJ9shOYGE", false).as_deref(),
        Some("https://open.spotify.com/album/6dVIqQ8qmQ5GBnJ9shOYGE")
    );
    assert_eq!(format_spotify_link("podcast", "4cOdK2wGLETKBW3PvgPWqT", false), None);
    assert_eq!(format_spotify_link("track", "too-short", false), None);

    let prev = SpotifyTrackState {
        track_id: "4cOdK2wGLETKBW3PvgPWqT".to_owned(),
        title: "Resonance".to_owned(),
        artist: "HOME".to_owned(),
        is_playing: true,
        ..SpotifyTrackState::default()
    };
    let paused_empty = SpotifyTrackState {
        is_playing: false,
        ..SpotifyTrackState::default()
    };
    let retained = keep_paused_track(Some(paused_empty), Some(&prev)).expect("retained");
    assert_eq!(retained.title, "Resonance");
    assert_eq!(retained.artist, "HOME");
    assert!(!retained.is_playing);
    assert_eq!(format_status_line(Some(&retained)), "Paused: Resonance — HOME");
    assert_eq!(format_status_line(None), "Spotify not running or no active track.");

    let converted = media_snapshot_to_track(MediaTrackSnapshot {
        is_playing: true,
        title: "Resonance".to_owned(),
        artist: "HOME".to_owned(),
        album: Some("Odyssey".to_owned()),
        duration_ms: Some(212_000),
        position_ms: Some(15_000),
        track_url: Some("https://open.spotify.com/intl-ru/track/4cOdK2wGLETKBW3PvgPWqT?si=1".to_owned()),
    });
    assert_eq!(converted.track_id, "4cOdK2wGLETKBW3PvgPWqT");

    let json: Value = serde_json::from_str(&build_panel_snapshot_json(Some(&converted))).unwrap();
    assert_eq!(json["statusLine"], "Playing: Resonance — HOME");
    assert_eq!(json["isPlaying"], true);
    assert_eq!(json["trackId"], "4cOdK2wGLETKBW3PvgPWqT");
    assert_eq!(json["controls"].as_array().unwrap().len(), 3);
}

#[test]
fn spotify_controls_lifecycle_polls_dedups_handles_actions_and_cleans_up() {
    let mut host = MockV2Host::for_spotify();
    let mut plugin = SpotifyControls::default();

    let mut cx = Cx::new(&mut host);
    plugin.enable(&mut cx).unwrap();
    assert!(host.panel_items.contains_key(PANEL_STATUS_ITEM_ID));
    assert!(host.panel_items.contains_key(PANEL_PREV_ITEM_ID));
    assert!(host.panel_items.contains_key(PANEL_PLAY_PAUSE_ITEM_ID));
    assert!(host.panel_items.contains_key(PANEL_NEXT_ITEM_ID));

    host.media = Some(MediaTrackSnapshot {
        is_playing: true,
        title: "Nightcall".to_owned(),
        artist: "Kavinsky".to_owned(),
        album: Some("OutRun".to_owned()),
        duration_ms: Some(258_000),
        position_ms: Some(42_000),
        track_url: Some("spotify:track:4cOdK2wGLETKBW3PvgPWqT".to_owned()),
    });

    {
        let mut cx_v2 = CxV2::new(&mut host);
        plugin.on_timer(&mut cx_v2, 1, POLL_INTERVAL_MS);
    }
    assert_eq!(host.timers, vec![(1, POLL_INTERVAL_MS, true)]);
    assert_eq!(host.media_refreshes, 1);
    assert_eq!(host.panel_publish_count, 1);
    let snap: Value = serde_json::from_str(host.panels.get(PANEL_ID).unwrap()).unwrap();
    assert_eq!(snap["statusLine"], "Playing: Nightcall — Kavinsky");
    assert_eq!(host.panel_items[PANEL_STATUS_ITEM_ID].title, "Nightcall");

    // Second tick with unchanged track does not republish panel snapshot.
    {
        let mut cx_v2 = CxV2::new(&mut host);
        plugin.on_timer(&mut cx_v2, 1, POLL_INTERVAL_MS * 2);
    }
    assert_eq!(host.panel_publish_count, 1);

    // Control actions send typed MediaCommand over PluginV2::on_ui_action_v2 and refresh.
    let refreshes_before = host.media_refreshes;
    for act in [ACTION_PREV, ACTION_PLAY_PAUSE, ACTION_NEXT] {
        let mut cx_v2 = CxV2::new(&mut host);
        plugin.on_ui_action_v2(
            &mut cx_v2,
            &UiActionEvent {
                action_id: act.to_owned(),
                target_id: None,
                payload_json: None,
            },
        );
        assert_eq!(plugin.last_action(), Some(act));
    }
    assert_eq!(
        host.media_commands,
        vec![
            MediaCommand::Previous,
            MediaCommand::PlayPause,
            MediaCommand::Next
        ]
    );
    assert_eq!(host.media_refreshes, refreshes_before + 3);

    // Disable cancels timer, clears panel snapshot, removes panel items, and resets track state.
    let mut cx_v2 = CxV2::new(&mut host);
    plugin.disable_v2(&mut cx_v2);
    assert!(host.panel_items.is_empty());
    assert!(host.panels.is_empty());
    assert!(plugin.track_state().is_none());
}

#[test]
fn spotify_controls_truncates_utf8_metadata_and_caps_panel_snapshot() {
    let long_title = "🎵".repeat(700); // 2800 bytes
    let long_artist = "界".repeat(900); // 2700 bytes
    let long_album = "é".repeat(1_500); // 3000 bytes
    let long_url = format!(
        "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?p={}",
        "x".repeat(2_500)
    );
    let converted = media_snapshot_to_track(MediaTrackSnapshot {
        is_playing: true,
        title: long_title,
        artist: long_artist,
        album: Some(long_album),
        duration_ms: Some(1_000),
        position_ms: Some(0),
        track_url: Some(long_url),
    });
    assert_eq!(converted.track_id, "4cOdK2wGLETKBW3PvgPWqT");
    assert!(converted.title.len() <= MAX_METADATA_BYTES);
    assert!(converted.artist.len() <= MAX_METADATA_BYTES);
    assert!(converted.album.as_deref().unwrap().len() <= MAX_METADATA_BYTES);
    assert!(converted.track_url.as_deref().unwrap().len() <= MAX_METADATA_BYTES);

    let item = status_panel_item(Some(&converted));
    assert!(item.title.len() <= MAX_METADATA_BYTES);
    assert!(item.subtitle.as_deref().unwrap().len() <= MAX_METADATA_BYTES);

    // Pathological control-char heavy direct struct still fits within 32 KiB JSON.
    let escape_heavy = "\u{0001}".repeat(2_048);
    let huge = SpotifyTrackState {
        title: escape_heavy.clone(),
        artist: escape_heavy.clone(),
        album: Some(escape_heavy.clone()),
        track_url: Some(escape_heavy),
        is_playing: true,
        ..SpotifyTrackState::default()
    };
    let snap = build_panel_snapshot_json(Some(&huge));
    assert!(snap.len() <= MAX_PANEL_SNAPSHOT_BYTES, "len={}", snap.len());
    let _: Value = serde_json::from_str(&snap).expect("valid json");
}
