//! WASM `@0.2.0` port of `JumpToTop` (`jumpToTop`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;

use cache::{ChannelGuildCache, ChannelRef, GuildPayload, ReadyPayload, StoreChannelJson};
pub use cache::{validate_snowflake, MAX_CHANNELS};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, HostError, NavRoute, NavigateStatus, NoSettings, Plugin, PluginError,
    PluginManifest, PluginManifestV2, PluginV2, StoreQuery, StoreSnapshotEntry, ToastKind,
    UiActionEvent, UiElement, UiIconButtonSpec, UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp,
    UiTarget,
};

pub const ACTION_JUMP_TO_TOP: &str = "jump-to-top";
pub const CHANNEL_HEADER_ANCHOR: &str = "channel-header";
/// Smallest 17-digit valid Discord snowflake (2015-01-28), predating public launch
/// while passing the host's `is_valid_snowflake` route validator (`17..=22` ASCII digits, > 0).
pub const FIRST_MESSAGE_SNOWFLAKE: &str = "10000000000000000";

/// `2.0.101686`-compatible channel header selector.
pub fn jump_to_top_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
        CHANNEL_HEADER_ANCHOR.to_owned(),
    ))]
}

/// Builds the Jump to Top icon button using the host-allowlisted `ChevronSmallUp` icon.
pub fn jump_to_top_button() -> UiElement {
    UiElement::Leaf(UiLeafElement::IconButton(UiIconButtonSpec {
        action_id: ACTION_JUMP_TO_TOP.to_owned(),
        icon_name: "ChevronSmallUp".to_owned(),
        tooltip: Some("Jump to Top".to_owned()),
        target_id: None,
        payload_json: None,
        color: None,
        active: false,
    }))
}

/// Builds the `NavRoute` targeting the earliest valid message snowflake in `channel_id`.
pub fn build_top_route(guild_id: Option<&str>, channel_id: &str) -> Option<NavRoute> {
    let cid = validate_snowflake(channel_id)?;
    match guild_id {
        Some(raw_gid) => {
            let gid = validate_snowflake(raw_gid)?;
            Some(NavRoute::GuildMessage(
                gid.to_owned(),
                cid.to_owned(),
                FIRST_MESSAGE_SNOWFLAKE.to_owned(),
            ))
        }
        None => Some(NavRoute::DmMessage(
            cid.to_owned(),
            FIRST_MESSAGE_SNOWFLAKE.to_owned(),
        )),
    }
}

#[phencord_sdk::plugin_v2(
    id = "jumpToTop",
    name = "JumpToTop",
    description = "Adds a button to jump to the first message in a channel",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = true,
    needs = [Gateway, Notifications, UiSurface],
    needs_v2 = [UiTapLayout, Navigation, DiscordStoreRead],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "CHANNEL_CREATE",
        "CHANNEL_UPDATE",
        "CHANNEL_DELETE",
    ],
    hooks = [GatewayEvent, UiLayout, UiAction, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct JumpToTop {
    enabled: bool,
    channels: ChannelGuildCache,
    pending_visible_req: Option<u64>,
    pending_store_req: Option<(u64, String)>,
}

impl JumpToTop {
    pub fn channel_guild(&self, channel_id: &str) -> Option<&Option<String>> {
        self.channels.get(channel_id)
    }

    #[cfg(test)]
    pub(crate) fn cache_len(&self) -> usize {
        self.channels.len()
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.pending_visible_req = None;
        self.pending_store_req = None;
        cx.ui_tap().set_ui_targets(&jump_to_top_targets())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        if let Some(req_id) = self.pending_visible_req.take() {
            let _ = cx.rest().cancel_request(req_id);
        }
        if let Some((req_id, _)) = self.pending_store_req.take() {
            let _ = cx.rest().cancel_request(req_id);
        }
        self.enabled = false;
        self.channels.clear();
        let _ = cx.ui_tap().set_ui_targets(&[]);
    }

    fn navigate_to_top(
        cx: &mut CxV2<'_, NoSettings>,
        guild_id: Option<&str>,
        channel_id: &str,
    ) {
        let Some(route) = build_top_route(guild_id, channel_id) else {
            let _ = cx
                .system()
                .show_typed_toast("Unable to determine channel route", ToastKind::Failure);
            return;
        };
        match cx.system().navigate(&route) {
            Ok(NavigateStatus::Navigated | NavigateStatus::AlreadyThere) => {}
            Ok(NavigateStatus::Unavailable) => {
                let _ = cx.system().show_typed_toast(
                    "Jump to top is unavailable: host cannot open message links",
                    ToastKind::Failure,
                );
            }
            Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Failed to jump to top", ToastKind::Failure);
            }
        }
    }
}

impl Plugin for JumpToTop {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        JumpToTop::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for JumpToTop {
    fn manifest_v2() -> PluginManifestV2 {
        JumpToTop::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
                    self.channels.clear();
                    for dm in &ready.private_channels {
                        if let Some(cid) = dm.id.as_deref() {
                            self.channels.insert(cid, None);
                        }
                    }
                    for guild in &ready.guilds {
                        self.channels.ingest_guild(guild);
                    }
                }
            }
            "GUILD_CREATE" => {
                if let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) {
                    self.channels.ingest_guild(&guild);
                }
            }
            "GUILD_DELETE" => {
                if let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) {
                    if guild.unavailable != Some(true) {
                        if let Some(gid) = guild.id.as_deref().and_then(validate_snowflake) {
                            self.channels.remove_guild(gid);
                        }
                    }
                }
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
                if let Ok(ch) = serde_json::from_str::<ChannelRef>(&event.payload_json) {
                    if let Some(cid) = ch.id.as_deref() {
                        self.channels.insert(cid, ch.guild_id.as_deref());
                    }
                }
            }
            "CHANNEL_DELETE" => {
                if let Ok(ch) = serde_json::from_str::<ChannelRef>(&event.payload_json) {
                    if let Some(cid) = ch.id.as_deref().and_then(validate_snowflake) {
                        self.channels.remove_channel(cid);
                    }
                }
            }
            _ => {}
        }
    }

    fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || node.matched_target_idx != 0 {
            return Vec::new();
        }
        vec![UiOp::PushElement(jump_to_top_button())]
    }

    fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
        if !self.enabled || action.action_id != ACTION_JUMP_TO_TOP {
            return;
        }
        if let Some(prev) = self.pending_visible_req.take() {
            let _ = cx.rest().cancel_request(prev);
        }
        if let Some((prev, _)) = self.pending_store_req.take() {
            let _ = cx.rest().cancel_request(prev);
        }
        match cx.system().request_visible_channel() {
            Ok(req_id) => {
                self.pending_visible_req = Some(req_id);
            }
            Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Unable to read active channel", ToastKind::Failure);
            }
        }
    }

    fn on_visible_channel(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        channel_id: Option<&str>,
    ) {
        if self.pending_visible_req != Some(req_id) {
            return;
        }
        self.pending_visible_req = None;
        if !self.enabled {
            return;
        }
        let Some(cid) = channel_id.and_then(validate_snowflake) else {
            let _ = cx
                .system()
                .show_typed_toast("No active channel to jump in", ToastKind::Failure);
            return;
        };
        if let Some(guild_opt) = self.channels.get(cid).cloned() {
            Self::navigate_to_top(cx, guild_opt.as_deref(), cid);
            return;
        }
        match cx.rest().store_read(&[StoreQuery::Channel(cid.to_owned())]) {
            Ok(store_req_id) => {
                self.pending_store_req = Some((store_req_id, cid.to_owned()));
            }
            Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Channel metadata unavailable", ToastKind::Failure);
            }
        }
    }

    fn on_store_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        let Some((pending_id, cid)) = self.pending_store_req.take() else {
            return;
        };
        if pending_id != req_id {
            self.pending_store_req = Some((pending_id, cid));
            return;
        }
        if !self.enabled {
            return;
        }
        let Some(raw) = res
            .ok()
            .and_then(|entries| entries.first())
            .filter(|e| e.found)
            .and_then(|e| e.snapshot_json.as_deref())
        else {
            let _ = cx
                .system()
                .show_typed_toast("Channel not found in store", ToastKind::Failure);
            return;
        };
        let Ok(ch) = serde_json::from_str::<StoreChannelJson>(raw) else {
            let _ = cx
                .system()
                .show_typed_toast("Channel metadata invalid", ToastKind::Failure);
            return;
        };
        let gid = ch.guild_id.as_deref().and_then(validate_snowflake);
        self.channels.insert(&cid, gid);
        Self::navigate_to_top(cx, gid, &cid);
    }
}

#[cfg(test)]
mod tests;
