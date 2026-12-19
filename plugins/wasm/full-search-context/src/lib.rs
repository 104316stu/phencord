//! WASM v0.2 port of `FullSearchContext` (`fullSearchContext`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::{HashMap, VecDeque};

use phencord_sdk::{
    deserialize_opt_id, Cx, CxV2, DynamicMenuItem, HostError, MenuKind, MenuTarget, NavRoute,
    NavigateStatus, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    StoreQuery, StoreSnapshotEntry, ToastKind,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

const ITEM_COPY_LINK: &str = "phencord-fsc-copy-link";
const ITEM_JUMP: &str = "phencord-fsc-jump";
const ITEM_COPY_MSG_ID: &str = "phencord-fsc-copy-msg-id";
const ITEM_VIEW_RAW: &str = "phencord-fsc-view-raw";
const ITEM_COPY_AUTHOR_ID: &str = "phencord-fsc-copy-author-id";
const MAX_PENDING_REQUESTS: usize = 8;

const DYNAMIC_CSS: &str = "/* Phencord: FullSearchContext */\n\
    [class*=\"searchResult\"] [class*=\"buttons\"] {\n\
      display: flex !important;\n\
    }\n";

#[derive(Debug, Default, Deserialize, Serialize)]
struct StoreChannelJson {
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    guild_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "type", default)]
    channel_type: Option<u64>,
    #[serde(default)]
    topic: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct StoreUserJson {
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    global_name: Option<String>,
}

#[derive(Clone, Debug)]
struct RawTargetIds {
    message_id: String,
    channel_id: Option<String>,
    guild_id: Option<String>,
    author_id: Option<String>,
}

#[derive(Clone, Debug)]
enum PendingOp {
    Jump {
        channel_id: String,
        message_id: Option<String>,
    },
    ViewRaw {
        ids: RawTargetIds,
        has_user_query: bool,
    },
}

fn validate_snowflake(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if !(17..=22).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().filter(|&n| n != 0).map(|_| trimmed)
}

pub fn full_search_context_actions(
    is_own_message: bool,
    can_manage_messages: bool,
) -> Vec<&'static str> {
    let mut actions = vec![
        "add-reaction",
        "reply",
        "copy-text",
        "copy-link",
        "copy-id",
        "mark-unread",
        "jump-to-message",
    ];
    if can_manage_messages {
        actions.push("pin-message");
    }
    if is_own_message {
        actions.push("edit-message");
    }
    if is_own_message || can_manage_messages {
        actions.push("delete-message");
    }
    actions
}

pub fn search_message_link(guild_id: Option<&str>, channel_id: &str, message_id: &str) -> String {
    match guild_id {
        Some(gid) => format!("https://discord.com/channels/{gid}/{channel_id}/{message_id}"),
        None => format!("https://discord.com/channels/@me/{channel_id}/{message_id}"),
    }
}

pub fn search_result_raw_json(target: &MenuTarget) -> Option<String> {
    let mid = target.message_id.as_deref().and_then(validate_snowflake)?;
    let ch = target.channel_id.as_deref().and_then(validate_snowflake);
    let gid = target.guild_id.as_deref().and_then(validate_snowflake);
    let uid = target.user_id.as_deref().and_then(validate_snowflake);
    let fallback = json!({
        "author_id": uid,
        "channel_id": ch,
        "guild_id": gid,
        "id": mid,
    });
    serde_json::to_string_pretty(&fallback).ok()
}

fn format_enriched_raw_json(
    ids: &RawTargetIds,
    channel: Option<StoreChannelJson>,
    author: Option<StoreUserJson>,
) -> Option<String> {
    let resolved_guild = ids.guild_id.as_deref().or_else(|| {
        channel
            .as_ref()
            .and_then(|c| c.guild_id.as_deref())
            .and_then(validate_snowflake)
    });
    let payload = json!({
        "author": author,
        "author_id": ids.author_id,
        "channel": channel,
        "channel_id": ids.channel_id,
        "guild_id": resolved_guild,
        "id": ids.message_id,
    });
    serde_json::to_string_pretty(&payload).ok()
}

#[phencord_sdk::plugin_v2(
    id = "fullSearchContext",
    name = "FullSearchContext",
    description = "Makes the message context menu in message search results have all options you'd expect",
    authors = ["aerosstube"],
    tags = ["Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme, Notifications],
    needs_v2 = [ContextMenus, ClipboardWrite, Navigation, DiscordStoreRead],
    hooks = [MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct FullSearchContext {
    pending_ops: HashMap<u64, PendingOp>,
    pending_order: VecDeque<u64>,
}

impl FullSearchContext {
    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
        let _ = cx.ui().set_css(DYNAMIC_CSS);
        cx.ui_tap()
            .register_menu_contributor(&[MenuKind::SearchResult])?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        for req_id in self.pending_order.drain(..) {
            let _ = cx.rest().cancel_request(req_id);
        }
        self.pending_ops.clear();
        let _ = cx.ui_tap().unregister_menu_contributors();
        let _ = cx.ui().clear_css();
    }

    fn copy_and_toast(cx: &mut CxV2<'_, NoSettings>, text: &str, success_msg: &str) {
        match cx.system().copy_text(text) {
            Ok(true) => {
                let _ = cx.system().show_typed_toast(success_msg, ToastKind::Success);
            }
            Ok(false) | Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Failed to copy to clipboard", ToastKind::Failure);
            }
        }
    }

    fn track_pending(&mut self, cx: &mut CxV2<'_, NoSettings>, req_id: u64, op: PendingOp) {
        while self.pending_ops.len() >= MAX_PENDING_REQUESTS {
            let Some(old) = self.pending_order.pop_front() else {
                break;
            };
            if self.pending_ops.remove(&old).is_some() {
                let _ = cx.rest().cancel_request(old);
            }
        }
        self.pending_order.push_back(req_id);
        self.pending_ops.insert(req_id, op);
    }
}

impl Plugin for FullSearchContext {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        FullSearchContext::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for FullSearchContext {
    fn manifest_v2() -> PluginManifestV2 {
        FullSearchContext::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if target.kind != MenuKind::SearchResult {
            return Vec::new();
        }
        let has_ch = target.channel_id.as_deref().and_then(validate_snowflake).is_some();
        let has_mid = target.message_id.as_deref().and_then(validate_snowflake).is_some();
        let has_uid = target.user_id.as_deref().and_then(validate_snowflake).is_some();
        let mut items = Vec::new();
        if has_ch && has_mid {
            items.push(DynamicMenuItem {
                item_id: ITEM_COPY_LINK.to_owned(),
                label: "Copy Message Link".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            });
            items.push(DynamicMenuItem {
                item_id: ITEM_JUMP.to_owned(),
                label: "Jump to Message".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            });
        }
        if has_mid {
            items.push(DynamicMenuItem {
                item_id: ITEM_COPY_MSG_ID.to_owned(),
                label: "Copy Message ID".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            });
            items.push(DynamicMenuItem {
                item_id: ITEM_VIEW_RAW.to_owned(),
                label: "View Raw".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            });
        }
        if has_uid {
            items.push(DynamicMenuItem {
                item_id: ITEM_COPY_AUTHOR_ID.to_owned(),
                label: "Copy Author ID".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            });
        }
        items
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        match item_id {
            ITEM_COPY_LINK => {
                let (Some(ch), Some(mid)) = (
                    target.channel_id.as_deref().and_then(validate_snowflake),
                    target.message_id.as_deref().and_then(validate_snowflake),
                ) else {
                    return;
                };
                let gid = target.guild_id.as_deref().and_then(validate_snowflake);
                let link = search_message_link(gid, ch, mid);
                Self::copy_and_toast(cx, &link, "Copied message link");
            }
            ITEM_JUMP => {
                let Some(ch) = target.channel_id.as_deref().and_then(validate_snowflake) else {
                    return;
                };
                let mid = target
                    .message_id
                    .as_deref()
                    .and_then(validate_snowflake)
                    .map(str::to_owned);
                match cx.rest().store_read(&[StoreQuery::Channel(ch.to_owned())]) {
                    Ok(req_id) => {
                        self.track_pending(
                            cx,
                            req_id,
                            PendingOp::Jump {
                                channel_id: ch.to_owned(),
                                message_id: mid,
                            },
                        );
                    }
                    Err(_) => {
                        let _ = cx
                            .system()
                            .show_typed_toast("Discord store is unavailable", ToastKind::Failure);
                    }
                }
            }
            ITEM_COPY_MSG_ID => {
                if let Some(mid) = target.message_id.as_deref().and_then(validate_snowflake) {
                    Self::copy_and_toast(cx, mid, "Copied message ID");
                }
            }
            ITEM_VIEW_RAW => {
                let Some(mid) = target.message_id.as_deref().and_then(validate_snowflake) else {
                    let _ = cx
                        .system()
                        .show_typed_toast("Raw message JSON unavailable", ToastKind::Failure);
                    return;
                };
                let ids = RawTargetIds {
                    message_id: mid.to_owned(),
                    channel_id: target.channel_id.as_deref().and_then(validate_snowflake).map(str::to_owned),
                    guild_id: target.guild_id.as_deref().and_then(validate_snowflake).map(str::to_owned),
                    author_id: target.user_id.as_deref().and_then(validate_snowflake).map(str::to_owned),
                };
                if let Some(ch) = ids.channel_id.clone() {
                    let mut queries = vec![StoreQuery::Channel(ch)];
                    let has_user_query = if let Some(uid) = ids.author_id.clone() {
                        queries.push(StoreQuery::User(uid));
                        true
                    } else {
                        false
                    };
                    if let Ok(req_id) = cx.rest().store_read(&queries) {
                        self.track_pending(cx, req_id, PendingOp::ViewRaw { ids, has_user_query });
                        return;
                    }
                }
                match format_enriched_raw_json(&ids, None, None) {
                    Some(raw) => Self::copy_and_toast(cx, &raw, "Copied raw message JSON"),
                    None => {
                        let _ = cx
                            .system()
                            .show_typed_toast("Raw message JSON unavailable", ToastKind::Failure);
                    }
                }
            }
            ITEM_COPY_AUTHOR_ID => {
                if let Some(uid) = target.user_id.as_deref().and_then(validate_snowflake) {
                    Self::copy_and_toast(cx, uid, "Copied author ID");
                }
            }
            _ => {}
        }
    }

    fn on_store_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        let Some(op) = self.pending_ops.remove(&req_id) else {
            return;
        };
        self.pending_order.retain(|&id| id != req_id);
        match op {
            PendingOp::Jump {
                channel_id,
                message_id,
            } => {
                let Ok(entries) = res else {
                    let _ = cx
                        .system()
                        .show_typed_toast("Discord store is unavailable", ToastKind::Failure);
                    return;
                };
                let Some(raw) = entries
                    .first()
                    .filter(|e| e.found)
                    .and_then(|e| e.snapshot_json.as_deref())
                else {
                    let _ = cx
                        .system()
                        .show_typed_toast("Channel not found in store", ToastKind::Failure);
                    return;
                };
                let Ok(channel) = serde_json::from_str::<StoreChannelJson>(raw) else {
                    let _ = cx
                        .system()
                        .show_typed_toast("Channel not found in store", ToastKind::Failure);
                    return;
                };
                let route = match (
                    channel.guild_id.filter(|g| validate_snowflake(g).is_some()),
                    message_id,
                ) {
                    (Some(gid), Some(mid)) => NavRoute::GuildMessage(gid, channel_id, mid),
                    (None, Some(mid)) => NavRoute::DmMessage(channel_id, mid),
                    (Some(gid), None) => NavRoute::GuildChannel(gid, channel_id),
                    (None, None) => NavRoute::DmChannel(channel_id),
                };
                match cx.system().navigate(&route) {
                    Ok(NavigateStatus::Navigated | NavigateStatus::AlreadyThere) => {}
                    _ => {
                        let _ = cx
                            .system()
                            .show_typed_toast("Unable to jump to message", ToastKind::Failure);
                    }
                }
            }
            PendingOp::ViewRaw { ids, has_user_query } => {
                let (channel, author) = match res {
                    Ok(entries) => {
                        let ch = entries
                            .first()
                            .filter(|e| e.found)
                            .and_then(|e| e.snapshot_json.as_deref())
                            .and_then(|raw| serde_json::from_str::<StoreChannelJson>(raw).ok());
                        let au = if has_user_query {
                            entries
                                .get(1)
                                .filter(|e| e.found)
                                .and_then(|e| e.snapshot_json.as_deref())
                                .and_then(|raw| serde_json::from_str::<StoreUserJson>(raw).ok())
                        } else {
                            None
                        };
                        (ch, au)
                    }
                    Err(_) => (None, None),
                };
                match format_enriched_raw_json(&ids, channel, author) {
                    Some(raw) => Self::copy_and_toast(cx, &raw, "Copied raw message JSON"),
                    None => {
                        let _ = cx
                            .system()
                            .show_typed_toast("Raw message JSON unavailable", ToastKind::Failure);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
