//! `MusicRichPresence` external API polling with SSRF URL validation and
//! bounded HTTP reads.
#![cfg_attr(test, allow(dead_code))]

#[cfg(not(test))] use std::time::Duration;

use serde_json::Value;

use super::{
   MusicRpcSnapshot,
   MusicTypedConfig,
   to_ipc_activity_payload,
};
use crate::plugins::permissions_rpc_dev::MusicTrackInfo;

#[cfg(not(test))]
const MAX_HTTP_RESPONSE_BYTES: usize = 256 * 1024;
/// Image Last.fm returns for tracks without cover art.
const LASTFM_PLACEHOLDER_IMAGE: &str = "2a96cbd8b46e442fc41c2b86b821562f";

/// Validates external HTTPS API URLs for `MusicRichPresence` (blocks non-HTTPS,
/// loopback, private, link-local, CGNAT, ULA, IPv4-mapped IPv6,
/// `.localhost`/`.local`/`.internal`, single-label internal hosts, userinfo,
/// and obfuscated numeric IPv4 host literals).
pub fn is_safe_music_api_url(url: &str) -> bool {
   crate::gpui::validate_public_https_url(url.trim()).is_ok()
}

/// API base for the ListenBrainz backends, or `None` when a self-hosted
/// instance URL is not a public `https://` address (the user name is then never sent to another server).
pub fn listenbrainz_api_base(cfg: &MusicRpcSnapshot) -> Option<String> {
   if cfg.backend != "listenbrainz-compatible" {
      return Some("https://api.listenbrainz.org".to_owned());
   }
   is_safe_music_api_url(&cfg.custom_endpoint)
      .then(|| cfg.custom_endpoint.trim_end_matches('/').to_owned())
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

/// Last track of a Last.fm `user.getrecenttracks` reply and whether it is
/// playing now.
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

/// Track of a ListenBrainz `playing-now` reply (empty while nothing plays).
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

/// The activity for a polled track, built from the plugin's own settings.
pub fn music_activity_for(
   cfg: &MusicRpcSnapshot,
   track: &MusicTrackInfo,
   now_playing: bool,
) -> Option<Value> {
   if cfg.hide_when_paused && !now_playing {
      return None;
   }
   let settings = cfg.settings.as_deref()?;
   let (spotify, other) = crate::plugin_bus::outgoing_activity_flags();
   crate::plugins::permissions_rpc_dev::music_activity(track, spotify, other, settings)
}

/// Builds a Discord Rich Presence activity from explicit typed settings
/// without reading or cloning `PhencordConfig`.
pub fn music_activity_from_typed(
   typed: &MusicTypedConfig,
   track: &MusicTrackInfo,
   now_playing: bool,
) -> Option<Value> {
   if typed.hide_when_paused && !now_playing {
      return None;
   }
   let title = track.title.trim();
   let artist = track.artist.trim();
   if title.is_empty() {
      return None;
   }
   let album = track.album.trim();
   let fallback_name = if typed.app_name.trim().is_empty() {
      "some music"
   } else {
      typed.app_name.trim()
   };
   let activity_name = match typed.name_format {
      1 => {
         track
            .service_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_name)
            .to_owned()
      },
      2 if !artist.is_empty() => format!("{artist} - {title}"),
      3 if !artist.is_empty() => format!("{title} - {artist}"),
      4 if !artist.is_empty() => artist.to_owned(),
      5 => title.to_owned(),
      6 if !album.is_empty() => album.to_owned(),
      _ => fallback_name.to_owned(),
   };
   let activity_type = if typed.use_listening_status {
      2
   } else {
      typed.activity_type
   };
   let lastfm = typed.provider == "lastfm";
   let missing_art = if lastfm && typed.missing_art != 1 {
      "lastfm-large"
   } else {
      "placeholder"
   };
   let large_image = if typed.show_album_cover {
      track
         .album_art_url
         .as_deref()
         .filter(|u| is_safe_music_api_url(u) && u.chars().count() <= 300)
         .unwrap_or(missing_art)
   } else {
      "placeholder"
   };
   let mut assets = serde_json::Map::new();
   assets.insert(
      "large_image".to_owned(),
      Value::String(large_image.to_owned()),
   );
   if album.chars().count() >= 2 {
      assets.insert("large_text".to_owned(), Value::String(album.to_owned()));
   }
   if typed.show_logo && lastfm {
      assets.insert(
         "small_image".to_owned(),
         Value::String("lastfm-small".to_owned()),
      );
      assets.insert("small_text".to_owned(), Value::String("Last.fm".to_owned()));
   }
   let mut buttons = Vec::new();
   let mut button_urls = Vec::new();
   if typed.share_username && !typed.username.trim().is_empty() {
      let base = match typed.provider.as_str() {
         "listenbrainz" => "https://listenbrainz.org",
         "listenbrainz-compatible" => {
            typed
               .api_base
               .as_deref()
               .filter(|u| is_safe_music_api_url(u))
               .unwrap_or("https://listenbrainz.org")
         },
         _ => "https://www.last.fm",
      };
      let label = if lastfm { "Last.fm" } else { "ListenBrainz" };
      buttons.push(Value::String(format!("View {label} Profile")));
      button_urls.push(Value::String(format!(
         "{}/user/{}",
         base.trim_end_matches('/'),
         percent_encode(typed.username.trim())
      )));
   }
   if typed.clickable_links {
      if let Some(t_url) = track
         .track_url
         .as_deref()
         .filter(|u| is_safe_music_api_url(u))
      {
         buttons.push(Value::String("View Track".to_owned()));
         button_urls.push(Value::String(t_url.to_owned()));
      }
   }
   let mut activity = serde_json::Map::new();
   activity.insert(
      "application_id".to_owned(),
      Value::String("1108588077900898414".to_owned()),
   );
   activity.insert("name".to_owned(), Value::String(activity_name));
   activity.insert("type".to_owned(), Value::from(activity_type));
   activity.insert(
      "status_display_type".to_owned(),
      Value::from(typed.status_display_type),
   );
   if title.chars().count() >= 2 {
      activity.insert("details".to_owned(), Value::String(title.to_owned()));
   }
   if artist.chars().count() >= 2 {
      activity.insert("state".to_owned(), Value::String(artist.to_owned()));
   }
   activity.insert("assets".to_owned(), Value::Object(assets));
   if !buttons.is_empty() {
      activity.insert("buttons".to_owned(), Value::Array(buttons));
      activity.insert(
         "metadata".to_owned(),
         serde_json::json!({ "button_urls": button_urls }),
      );
   }
   Some(Value::Object(activity))
}

/// What Discord gets for a polled track, in the format of its local RPC.
pub(super) fn now_playing_payload(
   cfg: &MusicRpcSnapshot,
   typed: Option<&MusicTypedConfig>,
   track: &MusicTrackInfo,
   now_playing: bool,
) -> Option<Value> {
   let activity = match typed {
      Some(t) => music_activity_from_typed(t, track, now_playing),
      None => music_activity_for(cfg, track, now_playing),
   };
   activity.as_ref().map(to_ipc_activity_payload)
}

#[cfg(not(test))]
pub(super) fn poll_music_now_playing(
   cfg: &MusicRpcSnapshot,
   typed: Option<&MusicTypedConfig>,
) -> Option<Value> {
   let agent = crate::gpui::hardened_http_agent_with_timeout(Duration::from_secs(6));

   let (track, now_playing) = match cfg.backend.as_str() {
      "lastfm" => {
         if cfg.api_key.trim().is_empty() {
            return None;
         }
         let url = format!(
            "https://ws.audioscrobbler.com/2.0/?method=user.getrecenttracks&user={}&api_key={}&format=json&limit=1",
            percent_encode(&cfg.username),
            percent_encode(&cfg.api_key),
         );
         parse_lastfm_track(&fetch_json_bounded(&agent, &url)?)?
      },
      _ => {
         let base = listenbrainz_api_base(cfg)?;
         let url = format!(
            "{base}/1/user/{}/playing-now",
            percent_encode(&cfg.username)
         );
         (
            parse_listenbrainz_track(&fetch_json_bounded(&agent, &url)?)?,
            true,
         )
      },
   };
   now_playing_payload(cfg, typed, &track, now_playing)
}

#[cfg(not(test))]
fn fetch_json_bounded(agent: &ureq::Agent, url: &str) -> Option<Value> {
   if !is_safe_music_api_url(url) {
      return None;
   }
   let resp = agent
      .get(url)
      .set("User-Agent", "Phencord/1.0")
      .call()
      .ok()?;
   if resp.status() != 200 {
      return None;
   }
   let mut buf = Vec::new();
   use std::io::Read;
   resp
      .into_reader()
      .take(MAX_HTTP_RESPONSE_BYTES as u64)
      .read_to_end(&mut buf)
      .ok()?;
   serde_json::from_slice(&buf).ok()
}

fn percent_encode(input: &str) -> String {
   let mut out = String::with_capacity(input.len());
   for b in input.bytes() {
      if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
         out.push(b as char);
      } else {
         out.push_str(&format!("%{b:02X}"));
      }
   }
   out
}
