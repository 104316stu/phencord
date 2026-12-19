//! WASM Component v0.2 port of `MusicRichPresence` (`musicRichPresence`).
//!
//! Replaces `ctx.config.clone()` with typed WIT v0.2
//! `host-system::{update-music-rpc, validate-listenbrainz-base}` and `guest-timers`.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod activity;
mod spec;
mod url_guard;

pub use activity::{
    build_music_rich_presence, build_music_rpc_snapshot, expand_music_status_template,
    is_safe_music_api_url, listenbrainz_api_base, media_snapshot_to_track_info, music_activity_for,
    parse_lastfm_track, parse_listenbrainz_track, raw_listenbrainz_endpoint,
    resolve_music_backend_urls, MusicTrackInfo, MUSIC_APP_ID,
};
use phencord_sdk::{
    deserialize_opt_id, Cx, CxV2, GatewayEvent, MusicRpcSnapshot, Plugin, PluginError,
    PluginManifest, PluginManifestV2, PluginV2, SettingValue,
};
use serde::{Deserialize, Deserializer};
use serde_json::json;
pub use spec::MusicRichPresenceSettings;

const SYNC_TIMER_INTERVAL_MS: u64 = 15_000;
const STORE_KEY_STATE: &str = "state";
const INVALID_LB_NOTICE: &str =
    "The instance URL must be a public https:// address, nothing is polled";

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Default, Deserialize)]
struct PresenceUserPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct PresenceActivityPayload {
    #[serde(rename = "type", default, deserialize_with = "deserialize_null_default")]
    kind: u8,
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    application_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct PresenceUpdatePayload {
    #[serde(default)]
    user: Option<PresenceUserPayload>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    activities: Vec<PresenceActivityPayload>,
}

#[phencord_sdk::plugin_v2(
    id = "musicRichPresence",
    name = "MusicRichPresence",
    description = "Rich Presence for Last.FM/Listenbrainz",
    authors = ["aerosstube"],
    tags = ["Activity", "Media"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, LocalStore, Notifications],
    needs_v2 = [PresenceControl, RpcIpc, Timers],
    gateway_events = ["PRESENCE_UPDATE"],
    hooks = [GatewayEvent, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct MusicRichPresence {
    enabled: bool,
    timer_id: Option<u64>,
    last_notice: String,
    spotify_running: bool,
    other_activity_running: bool,
    own_app_ids: Vec<String>,
    dirty: bool,
    last_published: Option<Option<MusicRpcSnapshot>>,
}

impl MusicRichPresence {
    pub fn spotify_running(&self) -> bool {
        self.spotify_running
    }

    pub fn other_activity_running(&self) -> bool {
        self.other_activity_running
    }

    fn show_notice_once(&mut self, cx: &mut Cx<'_, MusicRichPresenceSettings>, notice: &str) {
        if self.last_notice == notice {
            return;
        }
        notice.clone_into(&mut self.last_notice);
        if !notice.is_empty() {
            cx.log().warn(&format!("MusicRichPresence: {notice}"));
            let _ = cx.ui().show_toast("MusicRichPresence", notice);
        }
    }

    fn persist_metadata_and_validate(&mut self, cx: &mut Cx<'_, MusicRichPresenceSettings>) {
        let (invalid_lb, meta) = {
            let settings = cx.settings();
            let (_, api_endpoint, backend_label) = resolve_music_backend_urls(settings);
            let invalid = settings.scrobbler_backend.trim() == "listenbrainz-compatible"
                && listenbrainz_api_base(settings).is_none();
            // Persist non-secret metadata only; never write `apiKey` to local store.
            let meta = json!({
                "backend": backend_label,
                "apiEndpoint": api_endpoint,
                "useListeningStatus": settings.use_listening_status,
                "nameFormat": settings.name_format,
            });
            (invalid, meta)
        };
        self.show_notice_once(cx, if invalid_lb { INVALID_LB_NOTICE } else { "" });
        let _ = cx.store().set(STORE_KEY_STATE, &meta.to_string());
        self.dirty = true;
    }

    /// Synchronizes host timer, own RPC IDs, ListenBrainz validation, and RPC IPC.
    pub fn sync_v2(&mut self, cx: &mut CxV2<'_, MusicRichPresenceSettings>) {
        if self.timer_id.is_none() {
            if let Ok(id) = cx.system().set_timer(SYNC_TIMER_INTERVAL_MS, true) {
                self.timer_id = Some(id);
            }
        }
        if let Ok(ids) = cx.presence().own_rpc_app_ids() {
            self.own_app_ids = ids;
        }

        let settings = cx.settings().clone();
        let validated_lb = if settings.scrobbler_backend.trim() == "listenbrainz-compatible" {
            let raw = raw_listenbrainz_endpoint(&settings);
            cx.system()
                .validate_listenbrainz_base(&raw)
                .ok()
                .flatten()
                .filter(|u| is_safe_music_api_url(u))
        } else {
            None
        };

        let hidden = (self.spotify_running && settings.hide_with_spotify)
            || (self.other_activity_running && settings.hide_with_activity);
        let invalid_self_hosted = settings.scrobbler_backend.trim() == "listenbrainz-compatible"
            && validated_lb.is_none();

        let next = if hidden || invalid_self_hosted {
            None
        } else {
            build_music_rpc_snapshot(&settings, validated_lb, None)
        };

        if !self.dirty && self.last_published.as_ref() == Some(&next) {
            return;
        }
        if cx.system().update_music_rpc(next.as_ref()).is_ok() {
            self.last_published = Some(next);
            self.dirty = false;
        }
    }
}

impl Plugin for MusicRichPresence {
    type Settings = MusicRichPresenceSettings;

    fn manifest() -> PluginManifest {
        MusicRichPresence::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.persist_metadata_and_validate(cx);
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        self.timer_id = None;
        self.last_notice.clear();
        self.spotify_running = false;
        self.other_activity_running = false;
        self.own_app_ids.clear();
        self.dirty = false;
        self.last_published = None;
    }

    fn on_setting_changed(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        self.persist_metadata_and_validate(cx);
    }

    fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
        // Guard event.name strictly before typed JSON deserialization.
        if !self.enabled || event.name != "PRESENCE_UPDATE" {
            return;
        }
        let Ok(payload) = serde_json::from_str::<PresenceUpdatePayload>(&event.payload_json) else {
            return;
        };
        let me = event
            .current_user_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .or_else(|| cx.gateway().current_user_id().ok().flatten());
        let user_id = payload.user.as_ref().and_then(|u| u.id.as_deref());
        if me.is_none() || user_id != me.as_deref() {
            return;
        }

        let mut spotify = false;
        let mut other = false;
        for act in &payload.activities {
            if act.kind == 4 {
                continue;
            }
            if let Some(app_id) = act.application_id.as_deref() {
                if app_id == MUSIC_APP_ID || self.own_app_ids.iter().any(|id| id == app_id) {
                    continue;
                }
            }
            let is_spotify = act.kind == 2
                && act.application_id.is_none()
                && act
                    .name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case("spotify"));
            if is_spotify {
                spotify = true;
            }
            // Match native `plugin_bus::presence::activity_flags`: built-in Spotify also counts as another activity.
            other = true;
        }

        if spotify != self.spotify_running || other != self.other_activity_running {
            self.spotify_running = spotify;
            self.other_activity_running = other;
            self.dirty = true;
        }
    }
}

impl PluginV2 for MusicRichPresence {
    fn manifest_v2() -> PluginManifestV2 {
        MusicRichPresence::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.with_v1(|v1| self.enable(v1))?;
        self.sync_v2(cx);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        if let Some(id) = self.timer_id.take() {
            let _ = cx.system().cancel_timer(id);
        }
        let _ = cx.system().update_music_rpc(None);
        cx.with_v1(|v1| self.disable(v1));
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        value: &SettingValue,
    ) {
        cx.with_v1(|v1| self.on_setting_changed(v1, key, value));
        if self.enabled {
            self.sync_v2(cx);
        }
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        let prev_dirty = self.dirty;
        cx.with_v1(|v1| self.on_gateway_event(v1, event));
        if self.dirty && !prev_dirty {
            self.sync_v2(cx);
        }
    }

    fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, _timer_id: u64, _now_ms: u64) {
        if !self.enabled {
            return;
        }
        self.sync_v2(cx);
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_mock;
