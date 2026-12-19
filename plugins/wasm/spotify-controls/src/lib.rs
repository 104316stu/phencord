//! WASM Component v0.2 port of `SpotifyControls` (`spotifyControls`).
//!
//! Uses WIT v0.2 `host-system::{get-media-snapshot, request-media-refresh}`,
//! `host-ui` panel items, `host-ui-tap::publish-panel-snapshot`, and `guest-timers`.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod state;

use phencord_sdk::{
    Cx, CxV2, MediaCommand, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, UiActionEvent,
};
pub use state::{
    build_panel_snapshot_json, format_spotify_link, format_status_line, keep_paused_track,
    media_snapshot_to_track, SpotifyTrackState, ACTION_NEXT, ACTION_PLAY_PAUSE, ACTION_PREV,
    ACTION_REFRESH, PANEL_ID, PANEL_NEXT_ITEM_ID, PANEL_PLAY_PAUSE_ITEM_ID, PANEL_PREV_ITEM_ID,
    PANEL_STATUS_ITEM_ID, POLL_INTERVAL_MS,
};
use state::{control_panel_items, status_panel_item};

#[phencord_sdk::plugin_v2(
    id = "spotifyControls",
    name = "SpotifyControls",
    description = "Shows the track playing in the Spotify app with Previous, Play / Pause and Next buttons in Settings > Phencord",
    authors = ["aerosstube"],
    tags = ["Media", "Activity"],
    default_enabled = false,
    requires_restart = false,
    needs = [UiSurface],
    needs_v2 = [MediaControl, SettingsPanelSnapshot, Timers],
    hooks = [UiAction, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct SpotifyControls {
    enabled: bool,
    timer_id: Option<u64>,
    track: Option<SpotifyTrackState>,
    last_panel_json: Option<String>,
    last_action: Option<String>,
    controls_published: bool,
}

impl SpotifyControls {
    pub fn track_state(&self) -> Option<&SpotifyTrackState> {
        self.track.as_ref()
    }

    pub fn last_action(&self) -> Option<&str> {
        self.last_action.as_deref()
    }

    fn publish_panel_items(&mut self, cx: &mut Cx<'_, NoSettings>) {
        if !self.controls_published {
            for item in control_panel_items() {
                let _ = cx.ui().upsert_panel_item(&item);
            }
            self.controls_published = true;
        }
        let _ = cx
            .ui()
            .upsert_panel_item(&status_panel_item(self.track.as_ref()));
    }

    fn publish_panel_items_v2(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        if !self.controls_published {
            for item in control_panel_items() {
                let _ = cx.ui().upsert_panel_item(&item);
            }
            self.controls_published = true;
        }
        let _ = cx
            .ui()
            .upsert_panel_item(&status_panel_item(self.track.as_ref()));
    }

    /// Arms the 3s polling timer, refreshes the OS media snapshot, and updates UI surfaces on change.
    pub fn sync_v2(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        if self.timer_id.is_none() {
            if let Ok(id) = cx.system().set_timer(POLL_INTERVAL_MS, true) {
                self.timer_id = Some(id);
            }
        }

        let _ = cx.system().request_media_refresh();

        let incoming = cx
            .system()
            .get_media_snapshot()
            .ok()
            .flatten()
            .map(media_snapshot_to_track);
        let next = keep_paused_track(incoming, self.track.as_ref());
        let track_changed = next != self.track;
        self.track = next;

        let snapshot_json = build_panel_snapshot_json(self.track.as_ref());
        let json_changed = self.last_panel_json.as_deref() != Some(snapshot_json.as_str());
        if track_changed || json_changed {
            self.publish_panel_items_v2(cx);
            if cx
                .ui_tap()
                .publish_panel_snapshot(PANEL_ID, &snapshot_json)
                .is_ok()
            {
                self.last_panel_json = Some(snapshot_json);
            }
        }
    }
}

impl Plugin for SpotifyControls {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        SpotifyControls::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.publish_panel_items(cx);
        Ok(())
    }

    fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        self.timer_id = None;
        self.track = None;
        self.last_panel_json = None;
        self.last_action = None;
        self.controls_published = false;
        for id in [
            PANEL_STATUS_ITEM_ID,
            PANEL_PREV_ITEM_ID,
            PANEL_PLAY_PAUSE_ITEM_ID,
            PANEL_NEXT_ITEM_ID,
        ] {
            let _ = cx.ui().remove_panel_item(id);
        }
    }

    fn on_ui_action(&mut self, _cx: &mut Cx<'_, Self::Settings>, action: &UiActionEvent) {
        if !self.enabled {
            return;
        }
        match action.action_id.as_str() {
            ACTION_PREV | ACTION_PLAY_PAUSE | ACTION_NEXT | ACTION_REFRESH => {
                self.last_action = Some(action.action_id.clone());
            }
            _ => {}
        }
    }
}

impl PluginV2 for SpotifyControls {
    fn manifest_v2() -> PluginManifestV2 {
        SpotifyControls::manifest_v2()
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
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
        cx.with_v1(|v1| self.disable(v1));
    }

    fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
        if !self.enabled {
            return;
        }
        let cmd = match action.action_id.as_str() {
            ACTION_PREV => Some(MediaCommand::Previous),
            ACTION_PLAY_PAUSE => Some(MediaCommand::PlayPause),
            ACTION_NEXT => Some(MediaCommand::Next),
            ACTION_REFRESH => None,
            _ => return,
        };
        self.last_action = Some(action.action_id.clone());
        if let Some(cmd) = cmd {
            let _ = cx.system().send_media_command(cmd);
        }
        self.sync_v2(cx);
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
