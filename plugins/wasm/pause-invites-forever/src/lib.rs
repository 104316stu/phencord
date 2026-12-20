//! WASM `@0.2.0` port of `PauseInvitesForever` (`pauseInvitesForever`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod time;

use std::collections::BTreeMap;

use phencord_sdk::{
    Cx, CxV2, DynamicMenuItem, HostError, MenuKind, MenuTarget, NoSettings, Plugin, PluginError,
    PluginManifest, PluginManifestV2, PluginV2, RestResponse, RestRoute, ToastKind,
};
use time::{clamp_utf8, extract_error_message, format_iso_utc, is_valid_snowflake, MAX_PAUSE_SECONDS};

pub const ITEM_PAUSE_INVITES: &str = "pause-invites-max";
pub const ITEM_RESUME_INVITES: &str = "resume-invites";
pub const MAX_TOAST_BYTES: usize = 256;
const MAX_PENDING_OPS: usize = 16;

#[derive(Clone, Debug)]
struct PendingAction {
    guild_id: String,
    pause: bool,
    until_iso: Option<String>,
}

#[phencord_sdk::plugin_v2(
    id = "pauseInvitesForever",
    name = "PauseInvitesForever",
    description = "Brings back the option to pause invites indefinitely that stupit Discord removed.",
    authors = ["aerosstube"],
    tags = ["Servers"],
    default_enabled = false,
    requires_restart = true,
    needs = [Notifications, Time],
    needs_v2 = [ContextMenus, DiscordRestWrite],
    hooks = [MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct PauseInvitesForever {
    enabled: bool,
    pending: BTreeMap<u64, PendingAction>,
}

impl PauseInvitesForever {
    fn toast(&self, cx: &mut CxV2<'_, NoSettings>, body: &str, kind: ToastKind) {
        let _ = cx
            .system()
            .show_typed_toast(&clamp_utf8(body, MAX_TOAST_BYTES), kind);
    }

    fn has_pending_guild(&self, guild_id: &str) -> bool {
        self.pending.values().any(|p| p.guild_id == guild_id)
    }

    fn compute_max_pause_iso(cx: &mut CxV2<'_, NoSettings>) -> Option<String> {
        let unix_ms = cx.time().unix_ms().ok().filter(|&ms| ms > 0)?;
        let until_secs = (unix_ms / 1_000).saturating_add(MAX_PAUSE_SECONDS);
        format_iso_utc(until_secs)
    }
}

impl Plugin for PauseInvitesForever {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        PauseInvitesForever::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for PauseInvitesForever {
    fn manifest_v2() -> PluginManifestV2 {
        PauseInvitesForever::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.ui_tap().register_menu_contributor(&[MenuKind::Guild])?;
        self.enabled = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let ids: Vec<u64> = self.pending.keys().copied().collect();
        self.pending.clear();
        for id in ids {
            let _ = cx.rest().cancel_request(id);
        }
        let _ = cx.ui_tap().unregister_menu_contributors();
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.enabled
            || target.kind != MenuKind::Guild
            || !target.guild_id.as_deref().is_some_and(is_valid_snowflake)
        {
            return Vec::new();
        }
        vec![
            DynamicMenuItem {
                item_id: ITEM_PAUSE_INVITES.to_owned(),
                label: "Pause Invites (Max)".to_owned(),
                sublabel: Some("Disables guild invites for 24h".to_owned()),
                danger: true,
                disabled: false,
            },
            DynamicMenuItem {
                item_id: ITEM_RESUME_INVITES.to_owned(),
                label: "Resume Invites".to_owned(),
                sublabel: Some("Re-enables guild invites".to_owned()),
                danger: false,
                disabled: false,
            },
        ]
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        if !self.enabled || target.kind != MenuKind::Guild {
            return;
        }
        let pause = match item_id {
            ITEM_PAUSE_INVITES => true,
            ITEM_RESUME_INVITES => false,
            _ => return,
        };
        let Some(guild_id) = target
            .guild_id
            .as_deref()
            .filter(|s| is_valid_snowflake(s))
            .map(str::to_owned)
        else {
            return;
        };
        if self.has_pending_guild(&guild_id) {
            return;
        }
        if self.pending.len() >= MAX_PENDING_OPS {
            self.toast(cx, "Too many invite actions in flight", ToastKind::Warning);
            return;
        }
        let until_iso = if pause {
            let Some(ts) = Self::compute_max_pause_iso(cx) else {
                self.toast(cx, "Could not read current time", ToastKind::Failure);
                return;
            };
            Some(ts)
        } else {
            None
        };
        let route = RestRoute::PutGuildIncidents(guild_id.clone(), until_iso.clone(), None);
        match cx.rest().rest_send(&route) {
            Ok(req_id) => {
                self.pending.insert(
                    req_id,
                    PendingAction {
                        guild_id,
                        pause,
                        until_iso,
                    },
                );
            }
            Err(HostError::LimitExceeded) => {
                self.toast(cx, "Rate limited; try again shortly", ToastKind::Warning);
            }
            Err(_) => {
                self.toast(cx, "Failed to update invite state", ToastKind::Failure);
            }
        }
    }

    fn on_rest_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        let Some(action) = self.pending.remove(&req_id) else {
            return;
        };
        if !self.enabled {
            return;
        }
        match res {
            Ok(resp) if (200..300).contains(&resp.status_code) => {
                if action.pause {
                    let msg = match action.until_iso.as_deref() {
                        Some(ts) => format!("Paused invites until {ts}"),
                        None => "Paused server invites (max)".to_owned(),
                    };
                    self.toast(cx, &msg, ToastKind::Success);
                } else {
                    self.toast(cx, "Resumed server invites", ToastKind::Success);
                }
            }
            Ok(resp) if resp.status_code == 400 => {
                let msg = match extract_error_message(&resp.body_json) {
                    Some(detail) => format!("Invalid invite action (400): {detail}"),
                    None => "Discord rejected invite action (400)".to_owned(),
                };
                self.toast(cx, &msg, ToastKind::Failure);
            }
            Ok(resp) if resp.status_code == 403 => {
                self.toast(
                    cx,
                    "Missing Manage Server permission to change invites (403)",
                    ToastKind::Failure,
                );
            }
            Ok(resp) if resp.status_code == 429 => {
                self.toast(cx, "Rate limited updating invites (429)", ToastKind::Warning);
            }
            Ok(resp) => {
                self.toast(
                    cx,
                    &format!("Failed to update invite state ({})", resp.status_code),
                    ToastKind::Failure,
                );
            }
            Err(_) => {
                self.toast(cx, "Failed to update invite state", ToastKind::Failure);
            }
        }
    }
}

#[cfg(test)]
mod tests;
