//! Unit tests ported from `permissions_rpc_dev/{tests_presence,tests_b}.rs`.

use phencord_sdk::testing::MockHost;
use phencord_sdk::{
    GrantV2, HostApi, HostApiV2, HostError, ImplementedHooks, LogLevel, MediaTrackSnapshot,
    PluginV2, SettingReader, Verdict,
};
use serde_json::{json, Value};

use crate::{
    expand_spotify_share_command, format_spotify_link, SpotifyShareCommands, SpotifyTrackState,
};

struct MediaMockHost {
    inner: MockHost,
    snapshot: Option<MediaTrackSnapshot>,
    refresh_calls: usize,
}

impl MediaMockHost {
    fn new(snapshot: Option<MediaTrackSnapshot>) -> Self {
        Self {
            inner: MockHost::for_plugin::<SpotifyShareCommands>(),
            snapshot,
            refresh_calls: 0,
        }
    }
}

impl SettingReader for MediaMockHost {
    fn get_bool(&self, k: &str) -> Option<bool> {
        self.inner.get_bool(k)
    }
    fn get_string(&self, k: &str) -> Option<String> {
        self.inner.get_string(k)
    }
    fn get_number(&self, k: &str) -> Option<f64> {
        self.inner.get_number(k)
    }
}

impl HostApi for MediaMockHost {
    fn log(&mut self, l: LogLevel, m: &str) {
        self.inner.log(l, m);
    }
    fn now_ms(&mut self) -> Result<u64, HostError> {
        self.inner.now_ms()
    }
    fn unix_ms(&mut self) -> Result<u64, HostError> {
        self.inner.unix_ms()
    }
    fn store_get(&mut self, k: &str) -> Result<Option<String>, HostError> {
        self.inner.store_get(k)
    }
    fn store_set(&mut self, k: &str, v: &str) -> Result<(), HostError> {
        self.inner.store_set(k, v)
    }
    fn store_remove(&mut self, k: &str) -> Result<(), HostError> {
        self.inner.store_remove(k)
    }
    fn store_clear(&mut self) -> Result<(), HostError> {
        self.inner.store_clear()
    }
    fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.current_user_id()
    }
    fn is_own_account(&mut self, id: &str) -> Result<bool, HostError> {
        self.inner.is_own_account(id)
    }
    fn is_foreign_user(&mut self, id: &str) -> Result<bool, HostError> {
        self.inner.is_foreign_user(id)
    }
    fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_channel_id()
    }
    fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
        self.inner.active_guild_id()
    }
    fn emit_local_notice(&mut self, c: &str, b: &str) -> Result<(), HostError> {
        self.inner.emit_local_notice(c, b)
    }
    fn set_call_idle_policy(&mut self, a: bool, b: bool) -> Result<(), HostError> {
        self.inner.set_call_idle_policy(a, b)
    }
    fn set_notification_volume_scale(&mut self, s: Option<f32>) -> Result<(), HostError> {
        self.inner.set_notification_volume_scale(s)
    }
    fn set_volume_boost(&mut self, m: Option<f64>) -> Result<(), HostError> {
        self.inner.set_volume_boost(m)
    }
    fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
        self.inner.os_double_click_ms()
    }
    fn request_streamer_mode(&mut self, e: bool) -> Result<(), HostError> {
        self.inner.request_streamer_mode(e)
    }
    fn narrator_speak(&mut self, u: &phencord_sdk::NarratorUtterance) -> Result<(), HostError> {
        self.inner.narrator_speak(u)
    }
    fn narrator_stop(&mut self) -> Result<(), HostError> {
        self.inner.narrator_stop()
    }
    fn show_toast(&mut self, t: &str, b: &str) -> Result<(), HostError> {
        self.inner.show_toast(t, b)
    }
    fn upsert_badge(&mut self, b: &phencord_sdk::UiBadge) -> Result<(), HostError> {
        self.inner.upsert_badge(b)
    }
    fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_badge(id)
    }
    fn upsert_panel_item(&mut self, i: &phencord_sdk::UiPanelItem) -> Result<(), HostError> {
        self.inner.upsert_panel_item(i)
    }
    fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.remove_panel_item(id)
    }
    fn register_menu_item(&mut self, i: &phencord_sdk::UiMenuItem) -> Result<(), HostError> {
        self.inner.register_menu_item(i)
    }
    fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> {
        self.inner.unregister_menu_item(id)
    }
    fn set_css(&mut self, css: &str) -> Result<(), HostError> {
        self.inner.set_css(css)
    }
    fn clear_css(&mut self) -> Result<(), HostError> {
        self.inner.clear_css()
    }
    fn set_semantic_tokens(&mut self, t: &[phencord_sdk::ThemeToken]) -> Result<(), HostError> {
        self.inner.set_semantic_tokens(t)
    }
    fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
        self.inner.clear_semantic_tokens()
    }
    fn request_refresh(&mut self) -> Result<(), HostError> {
        self.inner.request_refresh()
    }
}

impl HostApiV2 for MediaMockHost {
    fn get_media_snapshot(&mut self) -> Result<Option<MediaTrackSnapshot>, HostError> {
        Ok(self.snapshot.clone())
    }

    fn request_media_refresh(&mut self) -> Result<(), HostError> {
        self.refresh_calls += 1;
        Ok(())
    }
}

#[test]
fn manifest_v2_and_strict_link_expansion_match_native() {
    let manifest = <SpotifyShareCommands as PluginV2>::manifest_v2();
    assert_eq!(manifest.base.id, "spotifyShareCommands");
    assert_eq!(manifest.needs_v2, vec![GrantV2::MediaControl]);
    assert!(manifest.hooks.contains(ImplementedHooks::OUTGOING_MESSAGE));

    assert_eq!(
        format_spotify_link("track", "4cOdK2wGLETKBW3PvgPWqT", true).as_deref(),
        Some("spotify:track:4cOdK2wGLETKBW3PvgPWqT")
    );
    let expand = |text: &str| expand_spotify_share_command(text, None);
    assert_eq!(expand("/artist Metallica"), None);
    assert_eq!(expand("/track hello"), None);
    assert_eq!(expand("/track"), None);
    assert_eq!(
        expand("/track https://open.spotify.com/intl-ru/track/4cOdK2wGLETKBW3PvgPWqT?si=1")
            .as_deref(),
        Some("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT")
    );
    assert_eq!(
        expand("/album spotify:album:6dVIqQ8qmQ5GBnJ9shOYGE listen").as_deref(),
        Some("https://open.spotify.com/album/6dVIqQ8qmQ5GBnJ9shOYGE listen")
    );
    assert_eq!(
        expand("/track https://open.spotify.com/album/6dVIqQ8qmQ5GBnJ9shOYGE"),
        None
    );

    let track_state = SpotifyTrackState {
        track_id: "4cOdK2wGLETKBW3PvgPWqT".to_owned(),
        album_id: "6dVIqQ8qmQ5GBnJ9shOYGE".to_owned(),
        artist_id: "0OdUWJ0sBjDrqHygGUXeCF".to_owned(),
        title: "Song".to_owned(),
        artist: "Band".to_owned(),
        position_ms: 5_000,
        duration_ms: 180_000,
        is_playing: true,
    };
    assert_eq!(
        expand_spotify_share_command("/album", Some(&track_state)).as_deref(),
        Some("https://open.spotify.com/album/6dVIqQ8qmQ5GBnJ9shOYGE")
    );
}

#[test]
fn outgoing_message_expands_explicit_id_and_host_media_snapshot() {
    let mut plugin = SpotifyShareCommands;
    let mut host = MediaMockHost::new(Some(MediaTrackSnapshot {
        is_playing: true,
        title: "Song".to_owned(),
        artist: "Band".to_owned(),
        album: Some("Alb".to_owned()),
        duration_ms: Some(180_000),
        position_ms: Some(5_000),
        track_url: Some("spotify:track:4cOdK2wGLETKBW3PvgPWqT".to_owned()),
    }));

    // Unrelated message skips parsing cleanly.
    assert_eq!(
        plugin.on_outgoing_message_with_host("{\"content\":\"hello\"}", &mut host),
        Verdict::Pass
    );

    // Explicit track ID preserves surrounding JSON fields.
    let Verdict::Modified(out) = plugin.on_outgoing_message_with_host(
        &json!({ "content": "/track 4cOdK2wGLETKBW3PvgPWqT", "nonce": "9" }).to_string(),
        &mut host,
    ) else {
        panic!("expected modified verdict");
    };
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["nonce"], "9");
    assert_eq!(
        parsed["content"],
        "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"
    );

    // Bare `/track` uses host MediaTrackSnapshot::track_url.
    let Verdict::Modified(media_out) = plugin.on_outgoing_message_with_host(
        &json!({ "content": "/track" }).to_string(),
        &mut host,
    ) else {
        panic!("expected modified verdict from media snapshot");
    };
    let parsed_media: Value = serde_json::from_str(&media_out).unwrap();
    assert_eq!(parsed_media["content"], "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT");
    assert_eq!(host.refresh_calls, 1);

    // Bare `/album` does not match a track URL.
    assert_eq!(
        plugin.on_outgoing_message_with_host(
            &json!({ "content": "/album" }).to_string(),
            &mut host,
        ),
        Verdict::Pass
    );
    assert_eq!(host.refresh_calls, 2);
}
