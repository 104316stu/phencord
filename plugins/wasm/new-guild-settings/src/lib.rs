//! WASM v0.2 port of `NewGuildSettings` (`newGuildSettings`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use phencord_sdk::{
    deserialize_opt_id, Cx, CxV2, GatewayEvent, GuildNotificationPatch, HostApiV2, HostError,
    LogLevel, PatchGuildSettingsRoute, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, RestResponse, RestRoute, Settings,
};
use serde::Deserialize;
use serde_json::{Map, Value};

/// Discord `UserGuildSettings` flag bit disabling opt-in channels (shows all channels).
pub const USER_GUILD_SETTINGS_SHOW_ALL_CHANNELS_FLAG: u32 = 1 << 14;
const MAX_KNOWN_GUILDS: usize = 2048;
const MAX_IN_FLIGHT_REQUESTS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct NewGuildSettingsConfig {
    #[setting(
        key = "guild",
        label = "Guild",
        description = "Mute Guild automatically",
        default = true
    )]
    pub guild: bool,
    #[setting(
        key = "messages",
        label = "Messages",
        description = "Server Notification Settings",
        default = "3",
        options = [
            ("All messages", "0"),
            ("Only @mentions", "1"),
            ("Nothing", "2"),
            ("Server default", "3"),
        ]
    )]
    pub messages: String,
    #[setting(
        key = "everyone",
        label = "Everyone",
        description = "Suppress @everyone and @here",
        default = true
    )]
    pub everyone: bool,
    #[setting(
        key = "role",
        label = "Role",
        description = "Suppress All Role @mentions",
        default = true
    )]
    pub role: bool,
    #[setting(
        key = "highlights",
        label = "Highlights",
        description = "Suppress Highlights automatically",
        default = true
    )]
    pub highlights: bool,
    #[setting(
        key = "events",
        label = "Events",
        description = "Mute New Events automatically",
        default = true
    )]
    pub events: bool,
    #[setting(
        key = "showAllChannels",
        label = "Show All Channels",
        description = "Show all channels automatically",
        default = true
    )]
    pub show_all_channels: bool,
}

/// Builds the typed ABI v2 `GuildNotificationPatch` sent via `host-rest::rest-send`.
pub fn build_guild_notification_patch(settings: &NewGuildSettingsConfig) -> GuildNotificationPatch {
    let msg_level = settings.messages.trim().parse::<u8>().unwrap_or(3);
    GuildNotificationPatch {
        suppress_everyone: Some(settings.everyone),
        suppress_roles: Some(settings.role),
        muted: Some(settings.guild),
        message_notifications: (msg_level <= 2).then_some(msg_level),
        mobile_push: None,
        mute_scheduled_events: Some(settings.events),
        notify_highlights: Some(if settings.highlights { 1u8 } else { 0u8 }),
        flags: settings
            .show_all_channels
            .then_some(USER_GUILD_SETTINGS_SHOW_ALL_CHANNELS_FLAG),
    }
}

/// Builds the full Discord `PATCH /users/@me/guilds/{guild_id}/settings` JSON payload,
/// honoring all 7 `NewGuildSettings` options including `notify_highlights`.
pub fn build_new_guild_settings_payload(settings: &NewGuildSettingsConfig) -> Value {
    let mut obj = Map::new();
    obj.insert("muted".to_owned(), Value::Bool(settings.guild));
    obj.insert("suppress_everyone".to_owned(), Value::Bool(settings.everyone));
    obj.insert("suppress_roles".to_owned(), Value::Bool(settings.role));
    obj.insert(
        "mute_scheduled_events".to_owned(),
        Value::Bool(settings.events),
    );
    obj.insert(
        "notify_highlights".to_owned(),
        Value::from(if settings.highlights { 1u8 } else { 0u8 }),
    );
    let msg_level = settings.messages.trim().parse::<u8>().unwrap_or(3);
    if msg_level <= 2 {
        obj.insert("message_notifications".to_owned(), Value::from(msg_level));
    }
    if settings.show_all_channels {
        obj.insert(
            "flags".to_owned(),
            Value::from(USER_GUILD_SETTINGS_SHOW_ALL_CHANNELS_FLAG),
        );
    }
    Value::Object(obj)
}

#[derive(Deserialize)]
struct ReadyGuildsPayload {
    #[serde(default)]
    guilds: Vec<GuildIdPayload>,
}

#[derive(Deserialize)]
struct GuildIdPayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    id: Option<String>,
}

#[derive(Deserialize)]
struct GuildDeletePayload {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    id: Option<String>,
    #[serde(default)]
    unavailable: Option<bool>,
}

fn clean_numeric_guild_id(raw: Option<String>) -> Option<String> {
    let id = raw?;
    let trimmed = id.trim();
    (!trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()))
        .then(|| trimmed.to_owned())
}

#[phencord_sdk::plugin_v2(
    id = "newGuildSettings",
    name = "NewGuildSettings",
    description = "Automatically mute new servers and change various other settings upon joining",
    authors = ["aerosstube"],
    tags = ["Servers", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway],
    needs_v2 = [DiscordRestWrite],
    gateway_events = ["READY", "GUILD_CREATE", "GUILD_DELETE"],
    hooks = [GatewayEvent, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct NewGuildSettings {
    active: bool,
    ready_seen: bool,
    known_ids: BTreeSet<String>,
    known_order: VecDeque<String>,
    in_flight: BTreeMap<u64, String>,
}

impl NewGuildSettings {
    pub fn known_guild_count(&self) -> usize {
        self.known_ids.len()
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    fn insert_known_id(&mut self, id: String) -> bool {
        if self.known_ids.contains(&id) {
            return false;
        }
        while self.known_ids.len() >= MAX_KNOWN_GUILDS {
            let Some(oldest) = self.known_order.pop_front() else {
                break;
            };
            self.known_ids.remove(&oldest);
        }
        self.known_order.push_back(id.clone());
        self.known_ids.insert(id)
    }

    fn remove_known_id(&mut self, id: &str) {
        if self.known_ids.remove(id) {
            if let Some(pos) = self.known_order.iter().position(|existing| existing == id) {
                self.known_order.remove(pos);
            }
        }
    }

    fn clear_known(&mut self) {
        self.known_ids.clear();
        self.known_order.clear();
    }

    pub fn on_gateway_event_with_host(
        &mut self,
        settings: &NewGuildSettingsConfig,
        event: &GatewayEvent,
        host: &mut dyn HostApiV2,
    ) {
        if !self.active {
            return;
        }
        // Filter event.name strictly BEFORE any JSON deserialization.
        match event.name.as_str() {
            "READY" => {
                let Ok(data) = serde_json::from_str::<ReadyGuildsPayload>(&event.payload_json)
                else {
                    return;
                };
                self.ready_seen = true;
                self.clear_known();
                // Record every guild READY lists, including `unavailable: true`,
                // so deferred `GUILD_CREATE` is never mistaken for a new join.
                for g in data.guilds {
                    if let Some(id) = clean_numeric_guild_id(g.id) {
                        let _ = self.insert_known_id(id);
                    }
                }
            }
            "GUILD_CREATE" => {
                let Ok(data) = serde_json::from_str::<GuildIdPayload>(&event.payload_json) else {
                    return;
                };
                let Some(id) = clean_numeric_guild_id(data.id) else {
                    return;
                };
                let is_newly_joined = if !self.ready_seen {
                    let _ = self.insert_known_id(id.clone());
                    false
                } else {
                    self.insert_known_id(id.clone())
                };
                if !is_newly_joined {
                    return;
                }
                if self.in_flight.len() >= MAX_IN_FLIGHT_REQUESTS {
                    host.log(
                        LogLevel::Warn,
                        &format!("newGuildSettings: too many in-flight PATCH calls for guild {id}"),
                    );
                    return;
                }
                let patch = build_guild_notification_patch(settings);
                let route = RestRoute::PatchGuildSettings(PatchGuildSettingsRoute {
                    guild_id: id.clone(),
                    patch,
                });
                host.log(
                    LogLevel::Info,
                    &format!("newGuildSettings: applying settings to newly joined guild {id}"),
                );
                match host.rest_send(&route) {
                    Ok(req_id) => {
                        self.in_flight.insert(req_id, id);
                    }
                    Err(err) => {
                        host.log(
                            LogLevel::Warn,
                            &format!(
                                "newGuildSettings: could not queue PATCH for guild {id}: {err:?}"
                            ),
                        );
                    }
                }
            }
            "GUILD_DELETE" => {
                let Ok(data) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json)
                else {
                    return;
                };
                if data.unavailable == Some(true) {
                    return;
                }
                if let Some(id) = clean_numeric_guild_id(data.id) {
                    self.remove_known_id(&id);
                }
            }
            _ => {}
        }
    }

    pub fn disable_with_host(&mut self, host: &mut dyn HostApiV2) {
        self.active = false;
        self.ready_seen = false;
        self.clear_known();
        for req_id in std::mem::take(&mut self.in_flight).into_keys() {
            let _ = host.cancel_request(req_id);
        }
    }
}

impl Plugin for NewGuildSettings {
    type Settings = NewGuildSettingsConfig;

    fn manifest() -> PluginManifest {
        NewGuildSettings::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.active = true;
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.active = false;
        self.ready_seen = false;
        self.clear_known();
        self.in_flight.clear();
    }
}

impl PluginV2 for NewGuildSettings {
    fn manifest_v2() -> PluginManifestV2 {
        NewGuildSettings::manifest_v2()
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        self.ready_seen = false;
        self.clear_known();
        for req_id in std::mem::take(&mut self.in_flight).into_keys() {
            let _ = cx.rest().cancel_request(req_id);
        }
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.active {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                let Ok(data) = serde_json::from_str::<ReadyGuildsPayload>(&event.payload_json)
                else {
                    return;
                };
                self.ready_seen = true;
                self.clear_known();
                for g in data.guilds {
                    if let Some(id) = clean_numeric_guild_id(g.id) {
                        let _ = self.insert_known_id(id);
                    }
                }
            }
            "GUILD_CREATE" => {
                let Ok(data) = serde_json::from_str::<GuildIdPayload>(&event.payload_json) else {
                    return;
                };
                let Some(id) = clean_numeric_guild_id(data.id) else {
                    return;
                };
                let is_newly_joined = if !self.ready_seen {
                    let _ = self.insert_known_id(id.clone());
                    false
                } else {
                    self.insert_known_id(id.clone())
                };
                if !is_newly_joined {
                    return;
                }
                if self.in_flight.len() >= MAX_IN_FLIGHT_REQUESTS {
                    cx.log().warn(&format!(
                        "newGuildSettings: too many in-flight PATCH calls for guild {id}"
                    ));
                    return;
                }
                let patch = build_guild_notification_patch(cx.settings());
                let route = RestRoute::PatchGuildSettings(PatchGuildSettingsRoute {
                    guild_id: id.clone(),
                    patch,
                });
                cx.log().info(&format!(
                    "newGuildSettings: applying settings to newly joined guild {id}"
                ));
                match cx.rest().rest_send(&route) {
                    Ok(req_id) => {
                        self.in_flight.insert(req_id, id);
                    }
                    Err(err) => {
                        cx.log().warn(&format!(
                            "newGuildSettings: could not queue PATCH for guild {id}: {err:?}"
                        ));
                    }
                }
            }
            "GUILD_DELETE" => {
                let Ok(data) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json)
                else {
                    return;
                };
                if data.unavailable == Some(true) {
                    return;
                }
                if let Some(id) = clean_numeric_guild_id(data.id) {
                    self.remove_known_id(&id);
                }
            }
            _ => {}
        }
    }

    fn on_rest_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        let Some(gid) = self.in_flight.remove(&req_id) else {
            return;
        };
        match res {
            Ok(resp) => {
                cx.log().info(&format!(
                    "newGuildSettings: PATCH guild {gid} settings -> HTTP {}",
                    resp.status_code
                ));
            }
            Err(err) => {
                cx.log().warn(&format!(
                    "newGuildSettings: PATCH guild {gid} settings failed: {err:?}"
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests;
