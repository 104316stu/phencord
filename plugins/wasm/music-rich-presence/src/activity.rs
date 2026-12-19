//! Pure-Rust MusicRichPresence activity builder, scrobbler parser, and typed snapshot mapper.

use phencord_sdk::{MediaTrackSnapshot, MusicRpcSnapshot};
use serde_json::{json, Map, Value};

use crate::spec::MusicRichPresenceSettings;
use crate::url_guard::{is_valid_http_url, is_valid_http_url_with_max, MAX_LISTENBRAINZ_URL_BYTES};

pub const MUSIC_APP_ID: &str = "1108588077900898414";
const LASTFM_PLACEHOLDER_IMAGE: &str = "2a96cbd8b46e442fc41c2b86b821562f";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MusicTrackInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub track_url: Option<String>,
    pub artist_url: Option<String>,
    pub album_art_url: Option<String>,
    pub service_name: Option<String>,
}

fn sanitize_rpc_text(raw: &str, max_chars: usize) -> String {
    raw.trim().chars().take(max_chars).collect()
}

fn percent_encode_path_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for &b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Single-pass template expansion for `{artist}`, `{album}`, and `{title}` (never re-scans values).
pub fn expand_music_status_template(
    template: &str,
    artist: &str,
    album: &str,
    title: &str,
) -> String {
    let mut out = String::with_capacity(template.len().min(256));
    let mut rest = template;
    while !rest.is_empty() && out.len() < 256 {
        if let Some(after) = rest.strip_prefix("{artist}") {
            out.push_str(artist);
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{album}") {
            out.push_str(album);
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{title}") {
            out.push_str(title);
            rest = after;
        } else if let Some(ch) = rest.chars().next() {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        } else {
            break;
        }
    }
    sanitize_rpc_text(&out, 128)
}

/// Validates external public `https://` API URLs for `MusicRichPresence`.
pub fn is_safe_music_api_url(url: &str) -> bool {
    is_valid_http_url_with_max(url, MAX_LISTENBRAINZ_URL_BYTES)
}

/// Resolves the raw custom ListenBrainz endpoint string (API URL takes precedence over base URL).
pub fn raw_listenbrainz_endpoint(settings: &MusicRichPresenceSettings) -> String {
    let api = settings.instance_api_base_url.trim();
    let raw = if !api.is_empty() {
        api
    } else {
        settings.instance_base_url.trim()
    };
    let trimmed = raw.trim_end_matches('/');
    trimmed.strip_suffix("/1").unwrap_or(trimmed).to_owned()
}

/// Returns the effective ListenBrainz API base, or `None` when a self-hosted URL is invalid.
pub fn listenbrainz_api_base(settings: &MusicRichPresenceSettings) -> Option<String> {
    if settings.scrobbler_backend.trim() != "listenbrainz-compatible" {
        return Some("https://api.listenbrainz.org".to_owned());
    }
    let endpoint = raw_listenbrainz_endpoint(settings);
    is_safe_music_api_url(&endpoint).then_some(endpoint)
}

/// Resolves `(profile_url, api_endpoint, backend_label)` from `MusicRichPresence` settings.
pub fn resolve_music_backend_urls(
    settings: &MusicRichPresenceSettings,
) -> (String, String, &'static str) {
    let encoded_user = percent_encode_path_segment(settings.username.trim());
    match settings.scrobbler_backend.trim() {
        "listenbrainz" => {
            let profile = if encoded_user.is_empty() {
                String::new()
            } else {
                format!("https://listenbrainz.org/user/{encoded_user}")
            };
            (
                profile,
                "https://api.listenbrainz.org/1".to_owned(),
                "ListenBrainz",
            )
        }
        "listenbrainz-compatible" => {
            let base = settings.instance_base_url.trim().trim_end_matches('/');
            let api_base = settings.instance_api_base_url.trim().trim_end_matches('/');
            let effective_base = if is_safe_music_api_url(base) {
                base
            } else {
                "https://listenbrainz.org"
            };
            let effective_api = if is_safe_music_api_url(api_base) {
                api_base.to_owned()
            } else {
                format!("{effective_base}/1")
            };
            let profile = if encoded_user.is_empty() {
                String::new()
            } else {
                format!("{effective_base}/user/{encoded_user}")
            };
            (profile, effective_api, "ListenBrainz")
        }
        _ => {
            let profile = if encoded_user.is_empty() {
                String::new()
            } else {
                format!("https://www.last.fm/user/{encoded_user}")
            };
            (
                profile,
                "https://ws.audioscrobbler.com/2.0/".to_owned(),
                "Last.fm",
            )
        }
    }
}

fn rpc_line(text: &str) -> Option<String> {
    let text = sanitize_rpc_text(text, 128);
    (text.chars().count() >= 2).then_some(text)
}

pub fn media_snapshot_to_track_info(snap: &MediaTrackSnapshot) -> MusicTrackInfo {
    MusicTrackInfo {
        title: snap.title.clone(),
        artist: snap.artist.clone(),
        album: snap.album.clone().unwrap_or_default(),
        track_url: snap.track_url.clone(),
        artist_url: None,
        album_art_url: None,
        service_name: Some("Media".to_owned()),
    }
}

fn format_activity_name(
    settings: &MusicRichPresenceSettings,
    track: &MusicTrackInfo,
    custom_status: &str,
) -> String {
    let title = track.title.trim();
    let artist = track.artist.trim();
    let album = track.album.trim();
    match settings.name_format.as_str() {
        "service-name" => track
            .service_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| custom_status.to_owned()),
        "artist-first" => {
            if artist.is_empty() {
                title.to_owned()
            } else {
                format!("{artist} - {title}")
            }
        }
        "song-first" => {
            if artist.is_empty() {
                title.to_owned()
            } else {
                format!("{title} - {artist}")
            }
        }
        "artist" => {
            if artist.is_empty() {
                custom_status.to_owned()
            } else {
                artist.to_owned()
            }
        }
        "song" => title.to_owned(),
        "album" => {
            if album.is_empty() {
                custom_status.to_owned()
            } else {
                album.to_owned()
            }
        }
        _ => custom_status.to_owned(),
    }
}

/// Builds a Discord Rich Presence JSON payload for a scrobbling track.
pub fn build_music_rich_presence(
    track: &MusicTrackInfo,
    spotify_running: bool,
    other_activity_running: bool,
    settings: &MusicRichPresenceSettings,
) -> Option<Value> {
    if spotify_running && settings.hide_with_spotify {
        return None;
    }
    if other_activity_running && settings.hide_with_activity {
        return None;
    }
    let title = track.title.trim();
    let artist = track.artist.trim();
    let album = track.album.trim();
    if title.is_empty() {
        return None;
    }

    let (profile_url, _api_endpoint, backend_label) = resolve_music_backend_urls(settings);
    let backend_key = settings.scrobbler_backend.trim();
    let expanded = expand_music_status_template(&settings.status_name, artist, album, title);
    let custom_status = if expanded.is_empty() {
        "some music".to_owned()
    } else {
        expanded
    };

    let activity_name = sanitize_rpc_text(&format_activity_name(settings, track, &custom_status), 128);
    let activity_type: u8 = if settings.use_listening_status { 2 } else { 0 };
    let status_display_type: u8 = match settings.status_display_type.as_str() {
        "off" => 0,
        "track" => 2,
        _ => 1,
    };

    let mut assets = Map::new();
    let lastfm = backend_key == "lastfm";
    let missing_art = if lastfm && settings.missing_art != "placeholder" {
        "lastfm-large"
    } else {
        "placeholder"
    };
    let large_image = if settings.show_album_cover {
        track
            .album_art_url
            .as_deref()
            .filter(|u| is_valid_http_url(u) && u.chars().count() <= 300)
            .unwrap_or(missing_art)
    } else {
        "placeholder"
    };
    assets.insert("large_image".to_owned(), Value::String(large_image.to_owned()));
    if let Some(album_line) = rpc_line(album) {
        assets.insert("large_text".to_owned(), Value::String(album_line));
    }
    if settings.show_logo && lastfm {
        assets.insert("small_image".to_owned(), Value::String("lastfm-small".to_owned()));
        assets.insert("small_text".to_owned(), Value::String(backend_label.to_owned()));
    }

    let mut buttons: Vec<Value> = Vec::new();
    let mut button_urls: Vec<Value> = Vec::new();
    if settings.share_username && is_valid_http_url(&profile_url) {
        buttons.push(Value::String(format!("View {backend_label} Profile")));
        button_urls.push(Value::String(profile_url));
    }
    if settings.clickable_links {
        if let Some(t_url) = track.track_url.as_deref().filter(|u| is_valid_http_url(u)) {
            buttons.push(Value::String("View Track".to_owned()));
            button_urls.push(Value::String(t_url.to_owned()));
        }
    }

    let mut activity = Map::new();
    activity.insert("application_id".to_owned(), Value::String(MUSIC_APP_ID.to_owned()));
    if !activity_name.is_empty() {
        activity.insert("name".to_owned(), Value::String(activity_name));
    }
    activity.insert("type".to_owned(), Value::from(activity_type));
    activity.insert("status_display_type".to_owned(), Value::from(status_display_type));
    if let Some(title_line) = rpc_line(title) {
        activity.insert("details".to_owned(), Value::String(title_line));
    }
    if let Some(artist_line) = rpc_line(artist) {
        activity.insert("state".to_owned(), Value::String(artist_line));
    }
    if settings.clickable_links {
        let link = |url: Option<&str>| {
            url.filter(|u| is_valid_http_url(u) && u.chars().count() <= 256)
                .map(|u| Value::String(u.to_owned()))
        };
        if let Some(u) = link(track.track_url.as_deref()) {
            activity.insert("details_url".to_owned(), u);
        }
        if let Some(u) = link(track.artist_url.as_deref()) {
            activity.insert("state_url".to_owned(), u);
        }
    }
    activity.insert("assets".to_owned(), Value::Object(assets));
    if !buttons.is_empty() {
        activity.insert("buttons".to_owned(), Value::Array(buttons));
        activity.insert("metadata".to_owned(), json!({ "button_urls": button_urls }));
    }
    Some(Value::Object(activity))
}

/// Builds a typed WIT v0.2 [`MusicRpcSnapshot`] without cloning host configuration.
pub fn build_music_rpc_snapshot(
    settings: &MusicRichPresenceSettings,
    validated_lb_base: Option<String>,
    current_track: Option<&MusicTrackInfo>,
) -> Option<MusicRpcSnapshot> {
    let username = settings.username.trim().to_owned();
    if username.is_empty() {
        return None;
    }
    let provider = {
        let b = settings.scrobbler_backend.trim();
        if b.is_empty() {
            "lastfm".to_owned()
        } else {
            b.to_owned()
        }
    };
    let api_base = match provider.as_str() {
        "listenbrainz-compatible" => validated_lb_base.or_else(|| listenbrainz_api_base(settings)),
        "listenbrainz" => Some("https://api.listenbrainz.org".to_owned()),
        _ => Some("https://ws.audioscrobbler.com/2.0/".to_owned()),
    };
    let app_name = match current_track {
        Some(track) => {
            let expanded = expand_music_status_template(
                &settings.status_name,
                track.artist.trim(),
                track.album.trim(),
                track.title.trim(),
            );
            let custom = if expanded.is_empty() {
                "some music".to_owned()
            } else {
                expanded
            };
            sanitize_rpc_text(&format_activity_name(settings, track, &custom), 128)
        }
        None => {
            let raw = sanitize_rpc_text(&settings.status_name, 128);
            if raw.is_empty() {
                "some music".to_owned()
            } else {
                raw
            }
        }
    };

    let api_key = {
        let trimmed = settings.api_key.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };
    let status_display_type: u8 = match settings.status_display_type.as_str() {
        "off" => 0,
        "track" => 2,
        _ => 1,
    };
    let name_format: u8 = match settings.name_format.as_str() {
        "service-name" => 1,
        "artist-first" => 2,
        "song-first" => 3,
        "artist" => 4,
        "song" => 5,
        "album" => 6,
        _ => 0,
    };
    let missing_art: u8 = match settings.missing_art.as_str() {
        "placeholder" => 1,
        _ => 0,
    };

    Some(MusicRpcSnapshot {
        provider,
        username,
        api_base,
        api_key,
        share_username: settings.share_username,
        clickable_links: settings.clickable_links,
        status_display_type,
        name_format,
        missing_art,
        show_logo: settings.show_logo,
        show_album_cover: settings.show_album_cover,
        app_name,
        activity_type: if settings.use_listening_status { 2 } else { 0 },
        hide_when_paused: true,
        show_timestamps: true,
        use_listening_status: settings.use_listening_status,
    })
}

/// Builds the activity for a polled track, respecting `hide_when_paused` and presence flags.
pub fn music_activity_for(
    settings: &MusicRichPresenceSettings,
    track: &MusicTrackInfo,
    now_playing: bool,
    spotify_running: bool,
    other_activity_running: bool,
) -> Option<Value> {
    if !now_playing {
        return None;
    }
    build_music_rich_presence(track, spotify_running, other_activity_running, settings)
}

fn text_at<'a>(value: &'a Value, path: &[&str]) -> &'a str {
    let mut cur = value;
    for key in path {
        let Some(next) = cur.get(key) else {
            return "";
        };
        cur = next;
    }
    cur.as_str().unwrap_or("").trim()
}

fn some_url(url: &str) -> Option<String> {
    (!url.is_empty()).then(|| url.to_owned())
}

/// Parses the latest track of a Last.fm `user.getrecenttracks` reply and its `nowplaying` flag.
pub fn parse_lastfm_track(reply: &Value) -> Option<(MusicTrackInfo, bool)> {
    let tracks = reply.get("recenttracks")?.get("track")?;
    let track = tracks.as_array().map_or(Some(tracks), |all| all.first())?;
    let now_playing = text_at(track, &["@attr", "nowplaying"]) == "true";
    let art = track
        .get("image")
        .and_then(Value::as_array)
        .and_then(|images| {
            images
                .iter()
                .rev()
                .map(|i| text_at(i, &["#text"]))
                .find(|u| !u.is_empty())
        })
        .filter(|url| !url.contains(LASTFM_PLACEHOLDER_IMAGE))
        .unwrap_or("");
    let info = MusicTrackInfo {
        title: text_at(track, &["name"]).to_owned(),
        artist: text_at(track, &["artist", "#text"]).to_owned(),
        album: text_at(track, &["album", "#text"]).to_owned(),
        track_url: some_url(text_at(track, &["url"])),
        album_art_url: some_url(art),
        service_name: Some("Last.fm".to_owned()),
        ..MusicTrackInfo::default()
    };
    Some((info, now_playing))
}

/// Parses the active track from a ListenBrainz `playing-now` reply.
pub fn parse_listenbrainz_track(reply: &Value) -> Option<MusicTrackInfo> {
    let listen = reply.get("payload")?.get("listens")?.as_array()?.first()?;
    let meta = listen.get("track_metadata")?;
    let mbid = |key: &str| {
        let mapped = text_at(meta, &["mbid_mapping", key]);
        if mapped.is_empty() {
            text_at(meta, &["additional_info", key])
        } else {
            mapped
        }
    };
    let recording = mbid("recording_mbid");
    let release = mbid("release_mbid");
    let cover = text_at(meta, &["mbid_mapping", "caa_release_mbid"]);
    let cover = if cover.is_empty() { release } else { cover };
    Some(MusicTrackInfo {
        title: text_at(meta, &["track_name"]).to_owned(),
        artist: text_at(meta, &["artist_name"]).to_owned(),
        album: text_at(meta, &["release_name"]).to_owned(),
        track_url: some_url(text_at(meta, &["additional_info", "origin_url"])).or_else(|| {
            (!recording.is_empty()).then(|| format!("https://musicbrainz.org/recording/{recording}"))
        }),
        album_art_url: (!cover.is_empty())
            .then(|| format!("https://coverartarchive.org/release/{cover}/front-250")),
        service_name: Some("ListenBrainz".to_owned()),
        ..MusicTrackInfo::default()
    })
}
