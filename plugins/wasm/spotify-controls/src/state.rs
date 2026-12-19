//! SpotifyControls track state, paused-track retention, link formatting, and panel JSON.

use phencord_sdk::{MediaTrackSnapshot, UiPanelItem};
use serde_json::json;

pub const PANEL_ID: &str = "spotifyControls";
pub const PANEL_STATUS_ITEM_ID: &str = "spotify-controls:status";
pub const PANEL_PREV_ITEM_ID: &str = "spotify-controls:prev";
pub const PANEL_PLAY_PAUSE_ITEM_ID: &str = "spotify-controls:play-pause";
pub const PANEL_NEXT_ITEM_ID: &str = "spotify-controls:next";

pub const ACTION_PREV: &str = "spotify:prev";
pub const ACTION_PLAY_PAUSE: &str = "spotify:play-pause";
pub const ACTION_NEXT: &str = "spotify:next";
pub const ACTION_REFRESH: &str = "spotify:refresh";

pub const POLL_INTERVAL_MS: u64 = 3_000;
pub const MAX_METADATA_BYTES: usize = 2_048;
pub const MAX_PANEL_SNAPSHOT_BYTES: usize = 32 * 1024;

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn truncate_owned(s: String, max_bytes: usize) -> String {
    let trimmed = truncate_utf8_bytes(&s, max_bytes);
    if trimmed.len() == s.len() {
        s
    } else {
        trimmed.to_owned()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpotifyTrackState {
    pub track_id: String,
    pub album_id: String,
    pub artist_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub is_playing: bool,
    pub track_url: Option<String>,
}

fn extract_spotify_track_id(track_url: Option<&str>) -> String {
    let Some(raw) = track_url.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let candidate = if let Some(rest) = raw.strip_prefix("spotify:track:") {
        rest.split(['?', '#', '/']).next().unwrap_or("")
    } else if let Some(pos) = raw.find("open.spotify.com/") {
        let path = &raw[pos + "open.spotify.com/".len()..];
        let path = match path.split_once('/') {
            Some((lang, rest)) if lang.starts_with("intl-") => rest,
            _ => path,
        };
        path.strip_prefix("track/")
            .map(|r| r.split(['?', '#', '/']).next().unwrap_or(""))
            .unwrap_or("")
    } else {
        ""
    };
    if candidate.len() == 22 && candidate.bytes().all(|b| b.is_ascii_alphanumeric()) {
        candidate.to_owned()
    } else {
        String::new()
    }
}

/// Converts a WIT v0.2 [`MediaTrackSnapshot`] into [`SpotifyTrackState`], bounding metadata
/// strings to [`MAX_METADATA_BYTES`] on UTF-8 char boundaries.
pub fn media_snapshot_to_track(snap: MediaTrackSnapshot) -> SpotifyTrackState {
    let track_id = extract_spotify_track_id(snap.track_url.as_deref());
    SpotifyTrackState {
        track_id,
        album_id: String::new(),
        artist_id: String::new(),
        title: truncate_owned(snap.title, MAX_METADATA_BYTES),
        artist: truncate_owned(snap.artist, MAX_METADATA_BYTES),
        album: snap.album.map(|a| truncate_owned(a, MAX_METADATA_BYTES)),
        position_ms: snap.position_ms.unwrap_or(0),
        duration_ms: snap.duration_ms.unwrap_or(0),
        is_playing: snap.is_playing,
        track_url: snap
            .track_url
            .map(|u| truncate_owned(u, MAX_METADATA_BYTES)),
    }
}

/// Retains the previously displayed track when a paused OS snapshot carries no title.
pub fn keep_paused_track(
    state: Option<SpotifyTrackState>,
    previous: Option<&SpotifyTrackState>,
) -> Option<SpotifyTrackState> {
    let state = state?;
    if state.is_playing || !state.title.is_empty() {
        return Some(state);
    }
    match previous.filter(|prev| !prev.title.is_empty()) {
        Some(prev) => Some(SpotifyTrackState {
            is_playing: false,
            ..prev.clone()
        }),
        None => Some(state),
    }
}

/// Formats a Spotify resource link as `spotify:{kind}:{id}` or `https://open.spotify.com/{kind}/{id}`.
pub fn format_spotify_link(kind: &str, id: &str, use_spotify_uris: bool) -> Option<String> {
    let valid_kind = match kind.trim().to_ascii_lowercase().as_str() {
        "track" => "track",
        "album" => "album",
        "artist" => "artist",
        "playlist" => "playlist",
        _ => return None,
    };
    let clean_id = id.trim();
    if clean_id.len() != 22 || !clean_id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    if use_spotify_uris {
        Some(format!("spotify:{valid_kind}:{clean_id}"))
    } else {
        Some(format!("https://open.spotify.com/{valid_kind}/{clean_id}"))
    }
}

/// Formats the status line matching `Settings > Phencord > Spotify Controls`.
pub fn format_status_line(track: Option<&SpotifyTrackState>) -> String {
    match track {
        Some(st) if !st.title.is_empty() => {
            let glyph = if st.is_playing { "Playing" } else { "Paused" };
            format!("{glyph}: {} — {}", st.title, st.artist)
        }
        _ => "Spotify not running or no active track.".to_owned(),
    }
}

/// Builds the JSON payload published to `host-ui-tap::publish-panel-snapshot`, capped to
/// [`MAX_PANEL_SNAPSHOT_BYTES`] (32 KiB) on valid UTF-8 char boundaries.
pub fn build_panel_snapshot_json(track: Option<&SpotifyTrackState>) -> String {
    let encode = |cap: usize| {
        let (is_playing, title, artist, album, position_ms, duration_ms, track_url, track_id) =
            match track {
                Some(st) => (
                    st.is_playing,
                    truncate_utf8_bytes(&st.title, cap),
                    truncate_utf8_bytes(&st.artist, cap),
                    st.album.as_deref().map(|a| truncate_utf8_bytes(a, cap)),
                    st.position_ms,
                    st.duration_ms,
                    st.track_url.as_deref().map(|u| truncate_utf8_bytes(u, cap)),
                    (!st.track_id.is_empty()).then_some(st.track_id.as_str()),
                ),
                None => (false, "", "", None, 0, 0, None, None),
            };
        let status_line = match track {
            Some(st) if !st.title.is_empty() => {
                let glyph = if st.is_playing { "Playing" } else { "Paused" };
                format!("{glyph}: {title} — {artist}")
            }
            _ => "Spotify not running or no active track.".to_owned(),
        };
        json!({
            "statusLine": status_line,
            "isPlaying": is_playing,
            "title": title,
            "artist": artist,
            "album": album,
            "positionMs": position_ms,
            "durationMs": duration_ms,
            "trackUrl": track_url,
            "trackId": track_id,
            "controls": [
                { "id": "pc-sp-prev", "label": "Previous", "actionId": ACTION_PREV },
                { "id": "pc-sp-pp", "label": "Play / Pause", "actionId": ACTION_PLAY_PAUSE },
                { "id": "pc-sp-next", "label": "Next", "actionId": ACTION_NEXT }
            ]
        })
        .to_string()
    };

    let mut cap = MAX_METADATA_BYTES;
    loop {
        let out = encode(cap);
        if out.len() <= MAX_PANEL_SNAPSHOT_BYTES || cap == 0 {
            return out;
        }
        cap /= 2;
    }
}

pub(crate) fn status_panel_item(track: Option<&SpotifyTrackState>) -> UiPanelItem {
    let title = match track {
        Some(st) if !st.title.is_empty() => {
            truncate_utf8_bytes(&st.title, MAX_METADATA_BYTES).to_owned()
        }
        _ => "Spotify Controls".to_owned(),
    };
    let subtitle = match track {
        Some(st) if !st.title.is_empty() => {
            let state = if st.is_playing { "Playing" } else { "Paused" };
            let raw = format!("{state} — {}", st.artist);
            Some(truncate_utf8_bytes(&raw, MAX_METADATA_BYTES).to_owned())
        }
        _ => Some("Spotify not running or no active track.".to_owned()),
    };
    UiPanelItem {
        id: PANEL_STATUS_ITEM_ID.to_owned(),
        title,
        subtitle,
        action_id: Some(ACTION_REFRESH.to_owned()),
    }
}

pub(crate) fn control_panel_items() -> [UiPanelItem; 3] {
    [
        UiPanelItem {
            id: PANEL_PREV_ITEM_ID.to_owned(),
            title: "Previous".to_owned(),
            subtitle: None,
            action_id: Some(ACTION_PREV.to_owned()),
        },
        UiPanelItem {
            id: PANEL_PLAY_PAUSE_ITEM_ID.to_owned(),
            title: "Play / Pause".to_owned(),
            subtitle: None,
            action_id: Some(ACTION_PLAY_PAUSE.to_owned()),
        },
        UiPanelItem {
            id: PANEL_NEXT_ITEM_ID.to_owned(),
            title: "Next".to_owned(),
            subtitle: None,
            action_id: Some(ACTION_NEXT.to_owned()),
        },
    ]
}
