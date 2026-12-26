//! Minimal pure-safe host compatibility shims for unedited host modules while
//! the 76 WASM-migrated plugins finish integrating across parallel Stage 6
//! branches.
//!
//! Retired native plugin queries return inactive defaults (`false`, `None`,
//! empty snapshots) so zero retired native plugin logic remains compiled in
//! `phencord-host`.

pub mod chat_input {
   #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
   pub struct SuperReactionConfig {
      pub enabled:                bool,
      pub super_react_by_default: bool,
      pub unlimited:              bool,
      pub playing_limit:          usize,
   }

   pub fn super_reaction_config() -> SuperReactionConfig {
      SuperReactionConfig::default()
   }

   pub fn effective_burst_playing_count(actual_playing: usize, _cfg: SuperReactionConfig) -> usize {
      actual_playing
   }

   pub fn is_gif_paste_active() -> bool {
      false
   }

   pub fn handle_gif_picker_url(_url: &str) -> bool {
      false
   }

   pub fn is_no_masked_url_paste_active() -> bool {
      false
   }

   pub fn is_sticker_paste_active() -> bool {
      false
   }

   pub fn handle_sticker_picker_id(_sticker_id: u64) -> bool {
      false
   }

   pub fn quick_reaction_count_override() -> Option<usize> {
      None
   }

   pub fn is_anonymise_file_names_active() -> bool {
      false
   }

   pub fn anonymise_upload_filename(_orig_name: &str) -> Option<String> {
      None
   }
}

pub mod message_pipeline {
   pub fn is_no_unblock_to_jump_active() -> bool {
      false
   }
}

pub mod network_urls {
   pub fn rewrite_external_url_if_active(_url: &str) -> Option<String> {
      None
   }
}

pub mod notifications_state {
   #[cfg(test)]
   use std::sync::{
      LazyLock,
      Mutex,
   };

   #[cfg(test)]
   pub(crate) static GLOBAL_TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

   #[cfg(test)]
   #[derive(Clone, Debug, PartialEq, Eq)]
   #[allow(dead_code)]
   pub struct RelationshipRemovalEvent {
      pub name: String,
   }

   #[cfg(test)]
   pub fn relationship_notifier_take_notices() -> Vec<RelationshipRemovalEvent> {
      Vec::new()
   }

   pub fn is_one_ping_per_dm_enabled() -> bool {
      false
   }

   pub fn should_mute_message_ping(_channel_id: u64, _message_id: u64) -> bool {
      false
   }

   pub fn should_suppress_system_badge() -> bool {
      false
   }

   pub fn should_suppress_typing(_channel_id: &str, _guild_id: Option<&str>) -> bool {
      false
   }
}

pub mod permissions_rpc_dev {
   use std::collections::BTreeMap;

   use phencord_common::PhencordConfig;
   use serde_json::Value;

   #[derive(Clone, Debug, Default)]
   #[allow(dead_code)]
   pub struct MusicTrackInfo {
      pub title:         String,
      pub artist:        String,
      pub album:         String,
      pub track_url:     Option<String>,
      pub artist_url:    Option<String>,
      pub album_art_url: Option<String>,
      pub service_name:  Option<String>,
   }

   #[derive(Clone, Debug, Default, PartialEq, Eq)]
   #[allow(dead_code)]
   pub struct SpotifyTrackState {
      pub track_id:    String,
      pub album_id:    String,
      pub artist_id:   String,
      pub title:       String,
      pub artist:      String,
      pub position_ms: u64,
      pub duration_ms: u64,
      pub is_playing:  bool,
   }

   #[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
   #[allow(dead_code)]
   pub struct ServerInfoSummary {
      pub id:                 String,
      pub name:               String,
      pub owner_id:           Option<String>,
      pub created_at_ms:      Option<u64>,
      pub verification_level: String,
      pub boost_tier:         u64,
      pub boost_count:        u64,
      pub member_count:       u64,
      pub channel_count:      usize,
      pub role_count:         usize,
      pub emoji_count:        usize,
      pub icon_url:           Option<String>,
      pub banner_url:         Option<String>,
      pub features:           Vec<String>,
   }

   #[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
   pub struct ServerInfoExtra {
      pub owner_name:       Option<String>,
      pub joined_at_ms:     Option<u64>,
      pub preferred_locale: Option<String>,
   }

   #[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
   #[serde(rename_all = "camelCase")]
   pub struct GameActivityState {
      pub show_current_game:     bool,
      pub show_spotify_activity: bool,
   }

   impl Default for GameActivityState {
      fn default() -> Self {
         Self {
            show_current_game:     true,
            show_spotify_activity: true,
         }
      }
   }

   #[derive(Clone, Copy, Debug, PartialEq, Eq)]
   pub struct IdlePolicy {
      pub timeout_ms: Option<u64>,
   }

   #[allow(dead_code)]
   pub fn music_activity(
      _track: &MusicTrackInfo,
      _spotify_running: bool,
      _other_activity_running: bool,
      _config: &PhencordConfig,
   ) -> Option<Value> {
      None
   }

   pub fn get_spotify_track_state() -> Option<SpotifyTrackState> {
      None
   }

   #[cfg(not(test))]
   pub fn set_spotify_track_state(_state: Option<SpotifyTrackState>) {}

   const GAME_ACTIVITY: &str = "gameActivityToggle";

   /// What the plugin says about its two switches.
   pub fn game_activity_state() -> GameActivityState {
      crate::wasm_bridge::get_panel_snapshot(GAME_ACTIVITY, GAME_ACTIVITY)
         .and_then(|raw| serde_json::from_str(&raw).ok())
         .unwrap_or_default()
   }

   pub fn toggle_game_activity() -> GameActivityState {
      crate::wasm_bridge::press_plugin_button(GAME_ACTIVITY, "toggle_game", None);
      game_activity_state()
   }

   pub fn toggle_spotify_activity() -> GameActivityState {
      crate::wasm_bridge::press_plugin_button(GAME_ACTIVITY, "toggle_spotify", None);
      game_activity_state()
   }

   pub fn active_custom_idle_policy() -> Option<IdlePolicy> {
      None
   }

   pub fn auto_dnd_on_presence_game(_has_playing_game: bool, _current_status: u8) {}

   pub fn auto_dnd_status_override(_has_playing_game: bool, _current_status: u8) -> Option<u8> {
      None
   }

   pub fn should_filter_outbound_activity(_kind: u8, _name: &str, _app_id: Option<u64>) -> bool {
      false
   }

   const SERVER_INFO: &str = "serverInfo";

   /// The servers the plugin knows, the chosen one, and what else it found out.
   pub fn server_info_picker_snapshot() -> (
      Vec<ServerInfoSummary>,
      Option<String>,
      BTreeMap<String, ServerInfoExtra>,
   ) {
      #[derive(Default, serde::Deserialize)]
      struct Snapshot {
         guilds:            Vec<ServerInfoSummary>,
         selected_guild_id: Option<String>,
         extras:            BTreeMap<String, ServerInfoExtra>,
      }
      let Snapshot {
         mut guilds,
         selected_guild_id,
         extras,
      } = crate::wasm_bridge::get_panel_snapshot(SERVER_INFO, "server-info")
         .and_then(|raw| serde_json::from_str(&raw).ok())
         .unwrap_or_default();
      // The plugin puts the chosen one first, the buttons must not jump.
      guilds.sort_by_cached_key(|g| (g.name.to_lowercase(), g.id.clone()));
      (guilds, selected_guild_id, extras)
   }

   pub fn refresh_server_info_from_store() {
      crate::wasm_bridge::press_plugin_button(SERVER_INFO, "refresh", None);
   }

   pub fn select_server_info_guild(guild_id: &str) {
      crate::wasm_bridge::press_plugin_button(SERVER_INFO, "select_server", Some(guild_id));
   }
}

pub mod ui_rendering_a {
   #[cfg(test)] use crate::plugins::api::UiTarget;

   pub fn is_loading_quote_i18n_key(key: &str) -> bool {
      key == "POLLS_MARKETING_EASTER_EGG_LOADING_LINE"
         || key.starts_with("LOADING_TIP_")
         || key.starts_with("LOADING_LINE_")
         || key.starts_with("ACCESSIBILITY_LOADING_TIP_")
         || key.starts_with("LOADING_KEYBIND_TIP_")
   }

   pub fn active_loading_quote() -> Option<&'static str> {
      None
   }

   pub fn live_member_counts_snapshot(_show_voice: bool) -> Vec<(String, String)> {
      Vec::new()
   }

   #[cfg(test)]
   pub struct BetterSearchPlugin;

   #[cfg(test)]
   impl BetterSearchPlugin {
      pub fn ui_targets(&self) -> &'static [UiTarget] {
         &[UiTarget::Id("search-result-row")]
      }
   }
}

pub mod ui_rendering_b {
   #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
   pub struct ShowAllButtonsConfig {
      pub enabled:      bool,
      pub no_reactions: bool,
   }

   pub fn show_all_buttons_config() -> ShowAllButtonsConfig {
      ShowAllButtonsConfig::default()
   }
}

pub mod voice_audio {
   #[derive(Clone, Debug, PartialEq)]
   #[allow(dead_code)]
   pub struct NarratorUtterance {
      pub text:   String,
      pub voice:  Option<String>,
      pub volume: f64,
      pub rate:   f64,
   }

   #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
   pub struct CallIdlePolicy {
      pub suppress_dm_disconnect: bool,
      pub suppress_afk_move:      bool,
   }

   #[derive(Clone, Copy, Debug, PartialEq)]
   pub struct NotificationVolumeState {
      pub enabled:        bool,
      pub volume_percent: f64,
   }

   impl Default for NotificationVolumeState {
      fn default() -> Self {
         Self {
            enabled:        false,
            volume_percent: 100.0,
         }
      }
   }

   #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
   pub struct SecretRingtoneState {
      pub enabled:   bool,
      pub only_snow: bool,
   }

   #[derive(Clone, Copy, Debug, PartialEq)]
   pub struct VolumeBoosterState {
      pub enabled:            bool,
      pub multiplier:         f64,
      pub max_volume_percent: f64,
      pub max_gain_factor:    f64,
   }

   impl Default for VolumeBoosterState {
      fn default() -> Self {
         Self {
            enabled:            false,
            multiplier:         1.0,
            max_volume_percent: 200.0,
            max_gain_factor:    2.0,
         }
      }
   }

   pub fn call_idle_policy() -> CallIdlePolicy {
      CallIdlePolicy::default()
   }

   pub fn notification_volume_state() -> NotificationVolumeState {
      NotificationVolumeState::default()
   }

   pub fn secret_ringtone_state() -> SecretRingtoneState {
      SecretRingtoneState::default()
   }

   pub fn volume_booster_state() -> VolumeBoosterState {
      VolumeBoosterState::default()
   }

   pub fn should_join_voice_channel_click(_channel_id: &str) -> bool {
      true
   }

   pub fn set_double_click_threshold_ms(_ms: u64) {}

   pub fn apply_streamer_mode_request<F: FnMut(bool) -> bool>(_apply: F) {}
}
