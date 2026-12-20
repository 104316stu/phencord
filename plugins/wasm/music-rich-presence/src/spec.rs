//! MusicRichPresence settings schema matching native
//! `MUSIC_RICH_PRESENCE_SETTINGS` 1-to-1.

use std::fmt;

use phencord_sdk::{
   SelectChoice,
   SelectSpec,
   SettingDef,
   SettingKind,
   SettingReader,
   Settings,
   StringSpec,
   read_bool,
   read_string,
};

/// Active settings snapshot for `MusicRichPresence`.
#[derive(Clone, PartialEq, Eq)]
pub struct MusicRichPresenceSettings {
   pub scrobbler_backend:     String,
   pub instance_base_url:     String,
   pub instance_api_base_url: String,
   pub api_key:               String,
   pub username:              String,
   pub share_username:        bool,
   pub clickable_links:       bool,
   pub hide_with_spotify:     bool,
   pub hide_with_activity:    bool,
   pub status_name:           String,
   pub status_display_type:   String,
   pub name_format:           String,
   pub use_listening_status:  bool,
   pub missing_art:           String,
   pub show_logo:             bool,
   pub show_album_cover:      bool,
}

impl fmt::Debug for MusicRichPresenceSettings {
   fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.debug_struct("MusicRichPresenceSettings")
         .field("scrobbler_backend", &self.scrobbler_backend)
         .field("instance_base_url", &self.instance_base_url)
         .field("instance_api_base_url", &self.instance_api_base_url)
         .field("api_key", &"<redacted>")
         .field("username", &self.username)
         .field("share_username", &self.share_username)
         .field("clickable_links", &self.clickable_links)
         .field("hide_with_spotify", &self.hide_with_spotify)
         .field("hide_with_activity", &self.hide_with_activity)
         .field("status_name", &self.status_name)
         .field("status_display_type", &self.status_display_type)
         .field("name_format", &self.name_format)
         .field("use_listening_status", &self.use_listening_status)
         .field("missing_art", &self.missing_art)
         .field("show_logo", &self.show_logo)
         .field("show_album_cover", &self.show_album_cover)
         .finish()
   }
}

impl Default for MusicRichPresenceSettings {
   fn default() -> Self {
      Self {
         scrobbler_backend:     "lastfm".to_owned(),
         instance_base_url:     String::new(),
         instance_api_base_url: String::new(),
         api_key:               String::new(),
         username:              String::new(),
         share_username:        false,
         clickable_links:       true,
         hide_with_spotify:     true,
         hide_with_activity:    false,
         status_name:           "some music".to_owned(),
         status_display_type:   "artist".to_owned(),
         name_format:           "status-name".to_owned(),
         use_listening_status:  false,
         missing_art:           "logo".to_owned(),
         show_logo:             true,
         show_album_cover:      true,
      }
   }
}

fn choice(label: &str, value: &str) -> SelectChoice {
   SelectChoice {
      label: label.to_owned(),
      value: value.to_owned(),
   }
}

fn string_def(
   key: &str,
   label: &str,
   description: &str,
   default_val: &str,
   placeholder: &str,
) -> SettingDef {
   SettingDef {
      key:              key.to_owned(),
      label:            label.to_owned(),
      description:      description.to_owned(),
      kind:             SettingKind::String(StringSpec {
         default_val: default_val.to_owned(),
         placeholder: placeholder.to_owned(),
      }),
      requires_restart: false,
   }
}

impl Settings for MusicRichPresenceSettings {
   fn schema() -> Vec<SettingDef> {
      vec![
            SettingDef {
                key: "scrobblerBackend".to_owned(),
                label: "Scrobbler Backend".to_owned(),
                description: "The scrobbler backend to use.".to_owned(),
                kind: SettingKind::Select(SelectSpec {
                    default_val: "lastfm".to_owned(),
                    options: vec![
                        choice("Last.FM", "lastfm"),
                        choice("ListenBrainz", "listenbrainz"),
                        choice(
                            "ListenBrainz Compatible (self-hosted)",
                            "listenbrainz-compatible",
                        ),
                    ],
                }),
                requires_restart: false,
            },
            string_def(
                "instanceBaseURL",
                "Instance Base URL",
                "The base url of your ListenBrainz instance.",
                "",
                "https://listenbrainz.org",
            ),
            string_def(
                "instanceAPIBaseUrl",
                "Instance API Base Url",
                "The base url of your ListenBrainz API.",
                "",
                "https://api.listenbrainz.org",
            ),
            string_def(
                "apiKey",
                "API Key",
                "Last.fm API key. A Last.fm Pro account is required",
                "",
                "Last.fm API key",
            ),
            string_def(
                "username",
                "Username",
                "Username",
                "",
                "Scrobbler username",
            ),
            SettingDef {
                key: "shareUsername".to_owned(),
                label: "Share Username".to_owned(),
                description: "Show link to scrobbler profile".to_owned(),
                kind: SettingKind::Bool(false),
                requires_restart: false,
            },
            SettingDef {
                key: "clickableLinks".to_owned(),
                label: "Clickable Links".to_owned(),
                description: "Make track, artist and album names clickable links".to_owned(),
                kind: SettingKind::Bool(true),
                requires_restart: false,
            },
            SettingDef {
                key: "hideWithSpotify".to_owned(),
                label: "Hide With Spotify".to_owned(),
                description: "Hide presence if Spotify is running".to_owned(),
                kind: SettingKind::Bool(true),
                requires_restart: false,
            },
            SettingDef {
                key: "hideWithActivity".to_owned(),
                label: "Hide With Activity".to_owned(),
                description: "Hide presence if you have any other presence".to_owned(),
                kind: SettingKind::Bool(false),
                requires_restart: false,
            },
            string_def(
                "statusName",
                "Status Name",
                "Custom status text. You can use the following variables: {artist} | {album} | {title}",
                "some music",
                "some music",
            ),
            SettingDef {
                key: "statusDisplayType".to_owned(),
                label: "Status Display Type".to_owned(),
                description: "Show the track / artist name in the member list".to_owned(),
                kind: SettingKind::Select(SelectSpec {
                    default_val: "artist".to_owned(),
                    options: vec![
                        choice("Don't show (shows generic listening message)", "off"),
                        choice("Show artist name", "artist"),
                        choice("Show track name", "track"),
                    ],
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "nameFormat".to_owned(),
                label: "Name Format".to_owned(),
                description: "Show name of song and artist in status name".to_owned(),
                kind: SettingKind::Select(SelectSpec {
                    default_val: "status-name".to_owned(),
                    options: vec![
                        choice("Use custom status name", "status-name"),
                        choice(
                            "Use music service name (falls back to custom status text)",
                            "service-name",
                        ),
                        choice("Use format 'artist - song'", "artist-first"),
                        choice("Use format 'song - artist'", "song-first"),
                        choice("Use artist name only", "artist"),
                        choice("Use song name only", "song"),
                        choice(
                            "Use album name (falls back to custom status text if song has no album)",
                            "album",
                        ),
                    ],
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "useListeningStatus".to_owned(),
                label: "Use Listening Status".to_owned(),
                description: "Show \"Listening to\" status instead of \"Playing\"".to_owned(),
                kind: SettingKind::Bool(false),
                requires_restart: false,
            },
            SettingDef {
                key: "missingArt".to_owned(),
                label: "Missing Art".to_owned(),
                description: "When album or album art is missing".to_owned(),
                kind: SettingKind::Select(SelectSpec {
                    default_val: "logo".to_owned(),
                    options: vec![
                        choice("Use large scrobbler logo", "logo"),
                        choice("Use generic placeholder", "placeholder"),
                    ],
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "showLogo".to_owned(),
                label: "Show Scrobbler Logo".to_owned(),
                description: "Show the scrobbler service logo by the album cover".to_owned(),
                kind: SettingKind::Bool(true),
                requires_restart: false,
            },
            SettingDef {
                key: "showAlbumCover".to_owned(),
                label: "Show Album Cover".to_owned(),
                description: "Show album cover. Disabling this will display a placeholder. Useful if your music has inappropriate art".to_owned(),
                kind: SettingKind::Bool(true),
                requires_restart: false,
            },
        ]
   }

   fn load(reader: &dyn SettingReader) -> Self {
      let backend = read_string(reader, "scrobblerBackend", "lastfm");
      Self {
         scrobbler_backend:     if backend.trim().is_empty() {
            "lastfm".to_owned()
         } else {
            backend.trim().to_owned()
         },
         instance_base_url:     read_string(reader, "instanceBaseURL", ""),
         instance_api_base_url: read_string(reader, "instanceAPIBaseUrl", ""),
         api_key:               read_string(reader, "apiKey", ""),
         username:              read_string(reader, "username", ""),
         share_username:        read_bool(reader, "shareUsername", false),
         clickable_links:       read_bool(reader, "clickableLinks", true),
         hide_with_spotify:     read_bool(reader, "hideWithSpotify", true),
         hide_with_activity:    read_bool(reader, "hideWithActivity", false),
         status_name:           read_string(reader, "statusName", "some music"),
         status_display_type:   read_string(reader, "statusDisplayType", "artist"),
         name_format:           read_string(reader, "nameFormat", "status-name"),
         use_listening_status:  read_bool(reader, "useListeningStatus", false),
         missing_art:           read_string(reader, "missingArt", "logo"),
         show_logo:             read_bool(reader, "showLogo", true),
         show_album_cover:      read_bool(reader, "showAlbumCover", true),
      }
   }
}
