//! WASM v0.2 port of `GameActivityToggle` (`gameActivityToggle`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, HostApiV2, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, PresenceFilterPolicy, UiActionEvent,
};
use serde_json::{json, Value};

pub const STORE_KEY: &str = "state";
pub const PANEL_ID: &str = "gameActivityToggle";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameActivityState {
    pub show_current_game: bool,
    pub show_spotify_activity: bool,
}

impl Default for GameActivityState {
    fn default() -> Self {
        Self {
            show_current_game: true,
            show_spotify_activity: true,
        }
    }
}

/// Reads the switches saved in local store; a missing value means "shown".
pub fn game_activity_state_from_store(store: &Value) -> GameActivityState {
    let flag = |key: &str| store.get(key).and_then(Value::as_bool).unwrap_or(true);
    GameActivityState {
        show_current_game: flag("showCurrentGame"),
        show_spotify_activity: flag("showSpotifyActivity"),
    }
}

fn state_json(st: GameActivityState) -> String {
    json!({
        "showCurrentGame": st.show_current_game,
        "showSpotifyActivity": st.show_spotify_activity,
    })
    .to_string()
}

fn policy_for(st: GameActivityState) -> Option<PresenceFilterPolicy> {
    if st.show_current_game && st.show_spotify_activity {
        return None;
    }
    let ignored_names = if st.show_spotify_activity {
        Vec::new()
    } else {
        vec!["spotify".to_owned()]
    };
    Some(PresenceFilterPolicy {
        hide_all_games: !st.show_current_game,
        ignore_playing: !st.show_current_game,
        ignore_streaming: false,
        ignore_listening: false,
        ignore_watching: false,
        ignore_competing: false,
        ignored_app_ids: Vec::new(),
        ignored_names,
        whitelist_mode: false,
    })
}

#[phencord_sdk::plugin_v2(
    id = "gameActivityToggle",
    name = "GameActivityToggle",
    description = "Hides your game, and with the second switch your Spotify activity, from other people. The switches are in Settings > Phencord > Phencord Toolbox and are remembered across restarts.",
    authors = ["aerosstube"],
    tags = ["Activity", "Shortcuts"],
    default_enabled = false,
    requires_restart = false,
    deps = ["_api/userSettings"],
    needs = [LocalStore, UiSurface],
    needs_v2 = [PresenceControl, SettingsPanelSnapshot],
    hooks = [UiAction],
)]
#[derive(Debug, Default)]
pub struct GameActivityToggle {
    enabled: bool,
    state: GameActivityState,
}

impl GameActivityToggle {
    pub fn state(&self) -> GameActivityState {
        self.state
    }

    pub fn should_filter_outbound_activity(&self, kind: u8, name: &str, _app_id: Option<u64>) -> bool {
        if !self.enabled {
            return false;
        }
        if kind == 0 && !self.state.show_current_game {
            return true;
        }
        kind == 2 && !self.state.show_spotify_activity && name.eq_ignore_ascii_case("spotify")
    }

    fn apply_policy_and_publish(&self, host: &mut dyn HostApiV2) {
        let policy = policy_for(self.state);
        let _ = host.set_presence_filter(policy.as_ref());
        let _ = host.publish_panel_snapshot(PANEL_ID, &state_json(self.state));
        let _ = host.request_presence_publish();
    }

    pub fn enable_with_host(&mut self, host: &mut dyn HostApiV2) -> Result<(), PluginError> {
        let saved = host
            .store_get(STORE_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .map(|val| game_activity_state_from_store(&val))
            .unwrap_or_default();
        self.state = saved;
        self.enabled = true;
        self.apply_policy_and_publish(host);
        Ok(())
    }

    pub fn disable_with_host(&mut self, host: &mut dyn HostApiV2) {
        self.enabled = false;
        let _ = host.clear_panel_snapshot(PANEL_ID);
        let _ = host.set_presence_filter(None);
        let _ = host.request_presence_publish();
    }

    pub fn toggle_game_activity(&mut self, host: &mut dyn HostApiV2) -> GameActivityState {
        self.state.show_current_game = !self.state.show_current_game;
        let _ = host.store_set(STORE_KEY, &state_json(self.state));
        self.apply_policy_and_publish(host);
        self.state
    }

    pub fn toggle_spotify_activity(&mut self, host: &mut dyn HostApiV2) -> GameActivityState {
        self.state.show_spotify_activity = !self.state.show_spotify_activity;
        let _ = host.store_set(STORE_KEY, &state_json(self.state));
        self.apply_policy_and_publish(host);
        self.state
    }

    pub fn on_ui_action_with_host(&mut self, action: &UiActionEvent, host: &mut dyn HostApiV2) {
        if !self.enabled {
            return;
        }
        match action.action_id.as_str() {
            "toggle_game" | "toggleGame" => {
                let _ = self.toggle_game_activity(host);
            }
            "toggle_spotify" | "toggleSpotify" => {
                let _ = self.toggle_spotify_activity(host);
            }
            _ => {}
        }
    }
}

impl Plugin for GameActivityToggle {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        GameActivityToggle::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for GameActivityToggle {
    fn manifest_v2() -> PluginManifestV2 {
        GameActivityToggle::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let saved = cx
            .store()
            .get(STORE_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .map(|val| game_activity_state_from_store(&val))
            .unwrap_or_default();
        self.state = saved;
        self.enabled = true;
        let policy = policy_for(self.state);
        let _ = cx.presence().set_presence_filter(policy.as_ref());
        let _ = cx
            .ui_tap()
            .publish_panel_snapshot(PANEL_ID, &state_json(self.state));
        let _ = cx.presence().request_presence_publish();
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
        let _ = cx.presence().set_presence_filter(None);
        let _ = cx.presence().request_presence_publish();
    }

    fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
        if !self.enabled {
            return;
        }
        match action.action_id.as_str() {
            "toggle_game" | "toggleGame" => self.state.show_current_game = !self.state.show_current_game,
            "toggle_spotify" | "toggleSpotify" => {
                self.state.show_spotify_activity = !self.state.show_spotify_activity;
            }
            _ => return,
        }
        let encoded = state_json(self.state);
        let _ = cx.store().set(STORE_KEY, &encoded);
        let policy = policy_for(self.state);
        let _ = cx.presence().set_presence_filter(policy.as_ref());
        let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &encoded);
        let _ = cx.presence().request_presence_publish();
    }
}

#[cfg(test)]
mod tests;
