//! WASM v0.2 port of `SpotifyShareCommands` (`spotifyShareCommands`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, HostApiV2, MediaTrackSnapshot, NoSettings, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2, Verdict,
};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpotifyTrackState {
    pub track_id: String,
    pub album_id: String,
    pub artist_id: String,
    pub title: String,
    pub artist: String,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub is_playing: bool,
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

fn extract_spotify_id(kind: &str, token: &str) -> Option<String> {
    let t = token.trim();
    if t.is_empty() {
        return None;
    }
    let uri_prefix = format!("spotify:{kind}:");
    if let Some(rest) = t.strip_prefix(&uri_prefix) {
        let id = rest.split(['?', '#', '/']).next().unwrap_or("");
        return format_spotify_link(kind, id, false);
    }
    if let Some(pos) = t.find("open.spotify.com/") {
        let path = &t[pos + "open.spotify.com/".len()..];
        let path = match path.split_once('/') {
            Some((lang, rest)) if lang.starts_with("intl-") => rest,
            _ => path,
        };
        let after = path.strip_prefix(kind)?.strip_prefix('/')?;
        let id = after.split(['?', '#', '/']).next().unwrap_or("");
        return format_spotify_link(kind, id, false);
    }
    format_spotify_link(kind, t, false)
}

fn parse_command_prefix(content: &str) -> Option<(&'static str, &str)> {
    let trimmed = content.trim();
    let (kind, rest) = trimmed
        .strip_prefix("/track")
        .map(|r| ("track", r))
        .or_else(|| trimmed.strip_prefix("/album").map(|r| ("album", r)))
        .or_else(|| trimmed.strip_prefix("/artist").map(|r| ("artist", r)))?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((kind, rest.trim()))
}

/// Expands `/track`, `/album`, or `/artist` outgoing commands using an explicit argument
/// or a structured `SpotifyTrackState` snapshot.
pub fn expand_spotify_share_command(
    content: &str,
    current_track: Option<&SpotifyTrackState>,
) -> Option<String> {
    let (kind, arg) = parse_command_prefix(content)?;
    if arg.is_empty() {
        let state = current_track?;
        let id = match kind {
            "track" => state.track_id.as_str(),
            "album" => state.album_id.as_str(),
            "artist" => state.artist_id.as_str(),
            _ => return None,
        };
        format_spotify_link(kind, id, false)
    } else {
        let mut parts = arg.splitn(2, char::is_whitespace);
        let first = parts.next().unwrap_or("");
        let trailing = parts.next().map(str::trim).unwrap_or("");
        let url = extract_spotify_id(kind, first)?;
        if trailing.is_empty() {
            Some(url)
        } else {
            Some(format!("{url} {trailing}"))
        }
    }
}

/// Expands `/track`, `/album`, or `/artist` using an explicit argument or host `MediaTrackSnapshot`.
pub fn expand_spotify_share_command_from_media(
    content: &str,
    media: Option<&MediaTrackSnapshot>,
) -> Option<String> {
    let (kind, arg) = parse_command_prefix(content)?;
    if arg.is_empty() {
        let url = media?.track_url.as_deref()?;
        extract_spotify_id(kind, url)
    } else {
        expand_spotify_share_command(content, None)
    }
}

#[phencord_sdk::plugin_v2(
    id = "spotifyShareCommands",
    name = "SpotifyShareCommands",
    description = "Turns /track, /album or /artist followed by a Spotify link, URI or ID into an open.spotify.com link. Without an argument it uses the track SpotifyControls last saw, which carries an ID only on macOS",
    authors = ["aerosstube"],
    tags = ["Media", "Commands"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage],
    needs_v2 = [MediaControl],
    hooks = [OutgoingMessage],
)]
#[derive(Debug, Default)]
pub struct SpotifyShareCommands;

impl SpotifyShareCommands {
    pub fn on_outgoing_message_with_host(
        &mut self,
        payload_json: &str,
        host: &mut dyn HostApiV2,
    ) -> Verdict {
        // Fast path: skip JSON parsing when no share command token appears.
        if !payload_json.contains("/track")
            && !payload_json.contains("/album")
            && !payload_json.contains("/artist")
        {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(content) = msg.get("content").and_then(Value::as_str) else {
            return Verdict::Pass;
        };
        let Some((_kind, arg)) = parse_command_prefix(content) else {
            return Verdict::Pass;
        };
        let updated = if arg.is_empty() {
            let media = host.get_media_snapshot().ok().flatten();
            let result = expand_spotify_share_command_from_media(content, media.as_ref());
            // Keep the host snapshot fresh when SpotifyControls is disabled (rate-limited at 5/10s).
            let _ = host.request_media_refresh();
            result
        } else {
            expand_spotify_share_command(content, None)
        };
        let Some(updated) = updated else {
            return Verdict::Pass;
        };
        if updated == content {
            return Verdict::Pass;
        }
        if let Some(obj) = msg.as_object_mut() {
            obj.insert("content".to_owned(), Value::String(updated));
            if let Ok(encoded) = serde_json::to_string(&msg) {
                return Verdict::Modified(encoded);
            }
        }
        Verdict::Pass
    }
}

impl Plugin for SpotifyShareCommands {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        SpotifyShareCommands::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for SpotifyShareCommands {
    fn manifest_v2() -> PluginManifestV2 {
        SpotifyShareCommands::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let _ = cx.system().request_media_refresh();
        Ok(())
    }

    fn on_outgoing_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !payload_json.contains("/track")
            && !payload_json.contains("/album")
            && !payload_json.contains("/artist")
        {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(content) = msg.get("content").and_then(Value::as_str) else {
            return Verdict::Pass;
        };
        let Some((_kind, arg)) = parse_command_prefix(content) else {
            return Verdict::Pass;
        };
        let updated = if arg.is_empty() {
            let media = cx.system().get_media_snapshot().ok().flatten();
            let result = expand_spotify_share_command_from_media(content, media.as_ref());
            let _ = cx.system().request_media_refresh();
            result
        } else {
            expand_spotify_share_command(content, None)
        };
        let Some(updated) = updated else {
            return Verdict::Pass;
        };
        if updated == content {
            return Verdict::Pass;
        }
        if let Some(obj) = msg.as_object_mut() {
            obj.insert("content".to_owned(), Value::String(updated));
            if let Ok(encoded) = serde_json::to_string(&msg) {
                return Verdict::Modified(encoded);
            }
        }
        Verdict::Pass
    }
}

#[cfg(test)]
mod tests;
