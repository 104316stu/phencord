//! WASM v0.2 port of `AutoDNDWhilePlaying` (`autoDndWhilePlaying.discordDesktop`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    AutoDndPolicy, Cx, CxV2, GatewayEvent, HostApiV2, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2, SettingValue, Settings, UserStatus,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct AutoDndSettings {
    #[setting(
        key = "statusToSet",
        label = "Status To Set",
        description = "Status to set while playing a game",
        default = "dnd",
        options = [
            ("Online", "online"),
            ("Idle", "idle"),
            ("Do Not Disturb", "dnd"),
            ("Invisible", "invisible"),
        ]
    )]
    pub status_to_set: String,
}

#[derive(Deserialize)]
struct ReadySessionsPayload {
    #[serde(default)]
    sessions: Vec<RawSessionEntry>,
}

#[derive(Deserialize)]
struct RawSessionClientInfo {
    #[serde(default)]
    client: Option<String>,
}

#[derive(Deserialize)]
struct RawSessionEntry {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    client_info: Option<RawSessionClientInfo>,
}

/// Normalizes a Discord online status string to one of `online`, `idle`, `dnd`, `invisible`.
pub fn normalize_online_status(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "online" => "online",
        "idle" => "idle",
        "invisible" => "invisible",
        _ => "dnd",
    }
}

fn status_from_name(raw: &str) -> Option<UserStatus> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "online" => Some(UserStatus::Online),
        "idle" => Some(UserStatus::Idle),
        "dnd" => Some(UserStatus::Dnd),
        "invisible" => Some(UserStatus::Invisible),
        _ => None,
    }
}

fn status_to_code(name: &str) -> u8 {
    match name {
        "online" => 0,
        "idle" => 1,
        "dnd" => 2,
        "invisible" => 3,
        _ => 2,
    }
}

fn status_from_code(code: u8) -> Option<UserStatus> {
    match code {
        0 => Some(UserStatus::Online),
        1 => Some(UserStatus::Idle),
        2 => Some(UserStatus::Dnd),
        3 => Some(UserStatus::Invisible),
        _ => None,
    }
}

fn extract_session_status(sessions: &[RawSessionEntry]) -> Option<UserStatus> {
    let mut fallback = None;
    for item in sessions {
        let sid = item.session_id.as_deref().unwrap_or("").trim();
        if sid.eq_ignore_ascii_case("all") {
            continue;
        }
        let Some(status) = item.status.as_deref().and_then(status_from_name) else {
            continue;
        };
        let is_desktop = item
            .client_info
            .as_ref()
            .and_then(|c| c.client.as_deref())
            .is_some_and(|c| c.eq_ignore_ascii_case("desktop"));
        if is_desktop {
            return Some(status);
        }
        if fallback.is_none() {
            fallback = Some(status);
        }
    }
    fallback
}

/// Computes the next client status and saved pre-game status when running games change.
pub fn resolve_auto_dnd_transition(
    running_games: &[&str],
    current_status: &str,
    saved_status: Option<&str>,
    target_status: &str,
) -> (String, Option<String>) {
    let target = normalize_online_status(target_status);
    let current = normalize_online_status(current_status);
    let has_games = running_games.iter().any(|g| !g.trim().is_empty());

    if has_games {
        let preserved = saved_status
            .map(normalize_online_status)
            .unwrap_or(current)
            .to_owned();
        (target.to_owned(), Some(preserved))
    } else if let Some(prev) = saved_status {
        (normalize_online_status(prev).to_owned(), None)
    } else {
        (current.to_owned(), None)
    }
}

#[phencord_sdk::plugin_v2(
    id = "autoDndWhilePlaying.discordDesktop",
    name = "AutoDNDWhilePlaying",
    description = "Automatically updates your online status (online, idle, dnd) when launching games",
    authors = ["aerosstube"],
    tags = ["Activity", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, LocalStore],
    needs_v2 = [PresenceControl],
    gateway_events = ["READY", "SESSIONS_REPLACE"],
    hooks = [GatewayEvent],
)]
#[derive(Debug, Default)]
pub struct AutoDndWhilePlaying {
    enabled: bool,
    target_status: String,
    known_status: Option<UserStatus>,
    saved_status: Option<UserStatus>,
    playing: bool,
}

impl AutoDndWhilePlaying {
    pub fn saved_status(&self) -> Option<UserStatus> {
        self.saved_status
    }

    pub fn known_status(&self) -> Option<UserStatus> {
        self.known_status
    }

    pub fn auto_dnd_status_override(&self, has_playing_game: bool, current_status: u8) -> Option<u8> {
        if !self.enabled || !has_playing_game || current_status == 3 || current_status == 4 {
            return None;
        }
        Some(status_to_code(&self.target_status))
    }

    pub fn enable_with_host(&mut self, settings: &AutoDndSettings, host: &mut dyn HostApiV2) {
        let target = normalize_online_status(&settings.status_to_set);
        let target_status = status_from_name(target).unwrap_or(UserStatus::Dnd);
        self.enabled = true;
        self.target_status = target.to_owned();
        self.playing = false;
        self.saved_status = None;

        let _ = host.set_auto_dnd_policy(Some(&AutoDndPolicy {
            enabled: true,
            exclude_invisible: true,
            target_status,
        }));
        let _ = host.restore_status_on_disable(None);
        let _ = host.store_set("state", &json!({ "statusToSet": target }).to_string());
        let _ = host.request_presence_publish();
    }

    pub fn on_setting_changed_with_host(
        &mut self,
        settings: &AutoDndSettings,
        host: &mut dyn HostApiV2,
    ) {
        let target = normalize_online_status(&settings.status_to_set);
        let target_status = status_from_name(target).unwrap_or(UserStatus::Dnd);
        self.target_status = target.to_owned();
        let _ = host.set_auto_dnd_policy(Some(&AutoDndPolicy {
            enabled: true,
            exclude_invisible: true,
            target_status,
        }));
        let _ = host.store_set("state", &json!({ "statusToSet": target }).to_string());
        if self.playing && self.saved_status.is_some() {
            let _ = host.set_status(target_status, None);
        }
        let _ = host.request_presence_publish();
    }

    pub fn on_presence_game_with_host(
        &mut self,
        has_playing_game: bool,
        raw_status_code: u8,
        host: &mut dyn HostApiV2,
    ) {
        if !self.enabled {
            return;
        }
        if has_playing_game && !self.playing {
            self.playing = true;
            let pre_game = self
                .known_status
                .or_else(|| status_from_code(raw_status_code))
                .unwrap_or(UserStatus::Online);
            let target = status_from_name(&self.target_status).unwrap_or(UserStatus::Dnd);
            if pre_game == UserStatus::Invisible || pre_game == target {
                self.saved_status = None;
                let _ = host.restore_status_on_disable(None);
            } else {
                self.saved_status = Some(pre_game);
                // Arm automatic host restoration BEFORE overriding status so traps restore cleanly.
                let _ = host.restore_status_on_disable(Some(pre_game));
                let _ = host.set_status(target, None);
            }
        } else if !has_playing_game && self.playing {
            self.playing = false;
            if let Some(prev) = self.saved_status.take() {
                let _ = host.restore_status_on_disable(None);
                let _ = host.set_status(prev, None);
            }
        }
    }

    pub fn on_gateway_event_with_host(&mut self, event: &GatewayEvent) {
        if !self.enabled || self.playing {
            return;
        }
        // Filter event.name strictly BEFORE any JSON deserialization.
        let status = match event.name.as_str() {
            "READY" => {
                let Ok(data) = serde_json::from_str::<ReadySessionsPayload>(&event.payload_json)
                else {
                    return;
                };
                extract_session_status(&data.sessions)
            }
            "SESSIONS_REPLACE" => {
                let Ok(sessions) = serde_json::from_str::<Vec<RawSessionEntry>>(&event.payload_json)
                else {
                    return;
                };
                extract_session_status(&sessions)
            }
            _ => None,
        };
        if let Some(st) = status {
            self.known_status = Some(st);
        }
    }

    pub fn disable_with_host(&mut self, host: &mut dyn HostApiV2) {
        self.enabled = false;
        self.playing = false;
        self.known_status = None;
        let restore = self.saved_status.take();
        if let Some(prev) = restore {
            // Keep host's automatic restore armed so teardown/trap restores the user's status.
            let _ = host.restore_status_on_disable(Some(prev));
        }
        let _ = host.set_auto_dnd_policy(None);
        let _ = host.request_presence_publish();
    }
}

impl Plugin for AutoDndWhilePlaying {
    type Settings = AutoDndSettings;

    fn manifest() -> PluginManifest {
        AutoDndWhilePlaying::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for AutoDndWhilePlaying {
    fn manifest_v2() -> PluginManifestV2 {
        AutoDndWhilePlaying::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let target = normalize_online_status(&cx.settings().status_to_set);
        let target_status = status_from_name(target).unwrap_or(UserStatus::Dnd);
        self.enabled = true;
        self.target_status = target.to_owned();
        self.playing = false;
        self.saved_status = None;

        let _ = cx.presence().set_auto_dnd_policy(Some(&AutoDndPolicy {
            enabled: true,
            exclude_invisible: true,
            target_status,
        }));
        let _ = cx.presence().restore_status_on_disable(None);
        let _ = cx
            .store()
            .set("state", &json!({ "statusToSet": target }).to_string());
        let _ = cx.presence().request_presence_publish();
        Ok(())
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        let target = normalize_online_status(&cx.settings().status_to_set);
        let target_status = status_from_name(target).unwrap_or(UserStatus::Dnd);
        self.target_status = target.to_owned();
        let _ = cx.presence().set_auto_dnd_policy(Some(&AutoDndPolicy {
            enabled: true,
            exclude_invisible: true,
            target_status,
        }));
        let _ = cx
            .store()
            .set("state", &json!({ "statusToSet": target }).to_string());
        if self.playing && self.saved_status.is_some() {
            let _ = cx.presence().set_status(target_status, None);
        }
        let _ = cx.presence().request_presence_publish();
    }

    fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        self.on_gateway_event_with_host(event);
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.playing = false;
        self.known_status = None;
        if let Some(prev) = self.saved_status.take() {
            let _ = cx.presence().restore_status_on_disable(Some(prev));
        }
        let _ = cx.presence().set_auto_dnd_policy(None);
        let _ = cx.presence().request_presence_publish();
    }
}

#[cfg(test)]
mod tests;
