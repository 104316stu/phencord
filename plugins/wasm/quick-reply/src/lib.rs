//! WASM `@0.2.0` port of `QuickReply` (`quickReply`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;
mod settings;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use decode::{
    clamp_utf8, parse_channel_messages_batch, parse_single_message, parse_snowflake,
    CachedMessage, MessageDeletePayload, OutgoingContentPayload, RelationshipPayload,
    MAX_MSGS_PER_CHANNEL,
};
use phencord_sdk::{
    ChordKey, Cx, CxV2, GatewayEvent, HostError, KeyChord, KeyModifiers, KeybindEvent, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, RestInterceptClass,
    RestInterceptEvent, RestResponse, SettingValue, ToastKind, Verdict,
};
pub use settings::{
    QuickReplySettings, SHOULD_MENTION_FOLLOW, SHOULD_MENTION_OFF, SHOULD_MENTION_ON,
};

pub const MAX_CHANNELS: usize = 32;
pub const MAX_BLOCKED_USERS: usize = 512;
pub const MAX_TOAST_BYTES: usize = 256;
const DISCORD_REL_BLOCKED: u64 = 2;

/// Registers `Ctrl+ArrowUp`, `Ctrl+ArrowDown`, `Ctrl+Shift+ArrowUp`,
/// `Ctrl+Shift+ArrowDown`, and `Ctrl+Escape`.
///
/// Host `validate_key_chord` requires a primary modifier on non-function keys,
/// so bare `Escape` would reject the whole batch; `on_keybind` still accepts
/// either `Escape` or `Ctrl+Escape`.
pub fn quick_reply_keybinds() -> Vec<KeyChord> {
    vec![
        KeyChord {
            key: ChordKey::ArrowUp,
            modifiers: KeyModifiers::CTRL,
        },
        KeyChord {
            key: ChordKey::ArrowDown,
            modifiers: KeyModifiers::CTRL,
        },
        KeyChord {
            key: ChordKey::ArrowUp,
            modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
        },
        KeyChord {
            key: ChordKey::ArrowDown,
            modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
        },
        KeyChord {
            key: ChordKey::Escape,
            modifiers: KeyModifiers::CTRL,
        },
    ]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedReply {
    pub channel_id: u64,
    pub message_id: u64,
    pub author_id: u64,
    pub author_name: String,
}

#[phencord_sdk::plugin_v2(
    id = "quickReply",
    name = "QuickReply",
    description = "Reply to (ctrl + up/down) and edit (ctrl + shift + up/down) messages via keybinds",
    authors = ["aerosstube"],
    tags = ["Chat", "Shortcuts"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, OutgoingMessage, IncomingMessage, Notifications],
    needs_v2 = [Keybind, DiscordRestIntercept, ComposerWrite, MessageActions],
    gateway_events = [
        "MESSAGE_CREATE",
        "MESSAGE_DELETE",
        "RELATIONSHIP_ADD",
        "RELATIONSHIP_REMOVE",
        "RELATIONSHIP_UPDATE",
    ],
    hooks = [GatewayEvent, OutgoingMessage, IncomingMessage, AsyncCallbacks, Keybind],
)]
#[derive(Debug, Default)]
pub struct QuickReply {
    enabled: bool,
    channels: BTreeMap<u64, VecDeque<CachedMessage>>,
    channel_order: VecDeque<u64>,
    blocked_users: BTreeSet<u64>,
    selected: Option<SelectedReply>,
    selected_mention: bool,
    pending_sends: BTreeSet<u64>,
}

impl QuickReply {
    pub fn selected_reply(&self) -> Option<&SelectedReply> {
        self.selected.as_ref()
    }

    fn toast(&self, cx: &mut CxV2<'_, QuickReplySettings>, body: &str, kind: ToastKind) {
        let _ = cx
            .system()
            .show_typed_toast(&clamp_utf8(body, MAX_TOAST_BYTES), kind);
    }

    fn insert_message(&mut self, msg: CachedMessage) {
        let ch = msg.channel_id;
        if !self.channels.contains_key(&ch) {
            while self.channel_order.len() >= MAX_CHANNELS {
                if let Some(oldest) = self.channel_order.pop_front() {
                    self.channels.remove(&oldest);
                }
            }
            self.channel_order.push_back(ch);
        }
        let ring = self.channels.entry(ch).or_default();
        if let Some(pos) = ring.iter().position(|m| m.message_id == msg.message_id) {
            ring[pos] = msg;
            return;
        }
        let insert_at = ring
            .iter()
            .position(|m| m.message_id > msg.message_id)
            .unwrap_or(ring.len());
        ring.insert(insert_at, msg);
        while ring.len() > MAX_MSGS_PER_CHANNEL {
            ring.pop_front();
        }
    }

    fn remove_message(&mut self, channel_id: u64, message_id: u64) {
        if let Some(ring) = self.channels.get_mut(&channel_id) {
            ring.retain(|m| m.message_id != message_id);
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|s| s.channel_id == channel_id && s.message_id == message_id)
        {
            self.selected = None;
            self.selected_mention = false;
        }
    }

    fn cycle_reply(
        &mut self,
        cx: &mut CxV2<'_, QuickReplySettings>,
        older: bool,
        toggle_mention: bool,
    ) {
        let active_str = match cx.messages().active_channel_id().ok().flatten() {
            Some(s) => s,
            None => return,
        };
        let Some(channel_id) = parse_snowflake(Some(&active_str)) else {
            return;
        };
        let ignore_blocked = cx.settings().ignore_blocked_and_ignored;
        let should_mention = cx.settings().should_mention.clone();
        let candidates: Vec<CachedMessage> = self
            .channels
            .get(&channel_id)
            .map(|ring| {
                ring.iter()
                    .filter(|m| !ignore_blocked || !self.blocked_users.contains(&m.author_id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if candidates.is_empty() {
            self.toast(cx, "No recent messages to reply to", ToastKind::Info);
            return;
        }
        let current_idx = self
            .selected
            .as_ref()
            .filter(|s| s.channel_id == channel_id)
            .and_then(|s| candidates.iter().position(|m| m.message_id == s.message_id));
        let next_idx = if older {
            match current_idx {
                None => Some(candidates.len().saturating_sub(1)),
                Some(idx) => Some(idx.saturating_sub(1)),
            }
        } else {
            match current_idx {
                None => None,
                Some(idx) if idx + 1 < candidates.len() => Some(idx + 1),
                Some(_) => None,
            }
        };
        let Some(idx) = next_idx else {
            if self.selected.take().is_some() {
                self.selected_mention = false;
                self.toast(cx, "Cancelled quick reply", ToastKind::Info);
            }
            return;
        };
        let chosen = &candidates[idx];
        let default_mention = should_mention == SHOULD_MENTION_ON;
        let should_ping = if toggle_mention {
            !default_mention
        } else {
            default_mention
        };
        let changed = self
            .selected
            .as_ref()
            .is_none_or(|s| s.message_id != chosen.message_id);
        let mention_changed = !changed && self.selected_mention != should_ping;
        self.selected = Some(SelectedReply {
            channel_id,
            message_id: chosen.message_id,
            author_id: chosen.author_id,
            author_name: chosen.author_name.clone(),
        });
        self.selected_mention = should_ping;
        if (changed || mention_changed) && should_ping {
            let author_str = chosen.author_id.to_string();
            let is_self = cx.gateway().is_own_account(&author_str).unwrap_or(false);
            if !is_self {
                let _ = cx.composer().composer_mention(&active_str, &author_str);
            }
        }
        let prefix = if should_ping {
            "Replying to"
        } else {
            "Replying silently to"
        };
        let body = if chosen.preview.is_empty() {
            format!("{prefix} {}", chosen.author_name)
        } else {
            format!("{prefix} {}: {}", chosen.author_name, chosen.preview)
        };
        self.toast(cx, &body, ToastKind::Info);
    }

    fn update_relationship(&mut self, payload_json: &str, removed: bool) {
        let Ok(rel) = serde_json::from_str::<RelationshipPayload>(payload_json) else {
            return;
        };
        let Some(uid) = parse_snowflake(rel.id.as_deref()) else {
            return;
        };
        if removed || rel.kind != Some(DISCORD_REL_BLOCKED) {
            self.blocked_users.remove(&uid);
            return;
        }
        if !self.blocked_users.contains(&uid) && self.blocked_users.len() >= MAX_BLOCKED_USERS {
            self.blocked_users.pop_first();
        }
        self.blocked_users.insert(uid);
    }
}

impl Plugin for QuickReply {
    type Settings = QuickReplySettings;

    fn manifest() -> PluginManifest {
        QuickReply::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for QuickReply {
    fn manifest_v2() -> PluginManifestV2 {
        QuickReply::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.keybinds().set_keybinds(&quick_reply_keybinds())?;
        let _ = cx
            .rest()
            .subscribe_rest_responses(&[RestInterceptClass::ChannelMessages]);
        self.enabled = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.channels.clear();
        self.channel_order.clear();
        self.blocked_users.clear();
        self.selected = None;
        self.selected_mention = false;
        let ids: Vec<u64> = self.pending_sends.iter().copied().collect();
        self.pending_sends.clear();
        for id in ids {
            let _ = cx.rest().cancel_request(id);
        }
        let _ = cx.keybinds().set_keybinds(&[]);
        let _ = cx.rest().subscribe_rest_responses(&[]);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if matches!(key, "shouldMention" | "ignoreBlockedAndIgnored") {
            cx.reload_settings();
        }
    }

    fn on_incoming_message_v2(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if self.enabled {
            if let Some(msg) = parse_single_message(payload_json) {
                self.insert_message(msg);
            }
        }
        Verdict::Pass
    }

    fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "MESSAGE_CREATE" => {
                if let Some(msg) = parse_single_message(&event.payload_json) {
                    self.insert_message(msg);
                }
            }
            "MESSAGE_DELETE" => {
                if let Ok(del) = serde_json::from_str::<MessageDeletePayload>(&event.payload_json) {
                    if let (Some(cid), Some(mid)) = (
                        parse_snowflake(del.channel_id.as_deref()),
                        parse_snowflake(del.id.as_deref()),
                    ) {
                        self.remove_message(cid, mid);
                    }
                }
            }
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                self.update_relationship(&event.payload_json, false);
            }
            "RELATIONSHIP_REMOVE" => {
                self.update_relationship(&event.payload_json, true);
            }
            _ => {}
        }
    }

    fn on_rest_intercept(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if self.enabled
            && ev.class == RestInterceptClass::ChannelMessages
            && (200..300).contains(&ev.status_code)
        {
            let fallback_ch = parse_snowflake(ev.channel_id.as_deref());
            for msg in parse_channel_messages_batch(&ev.body_json, fallback_ch) {
                self.insert_message(msg);
            }
        }
        Verdict::Pass
    }

    fn on_keybind(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &KeybindEvent) {
        if !self.enabled {
            return;
        }
        match (ev.chord.key, ev.chord.modifiers) {
            (ChordKey::ArrowUp, mods) if mods == KeyModifiers::CTRL => {
                self.cycle_reply(cx, true, false);
            }
            (ChordKey::ArrowDown, mods) if mods == KeyModifiers::CTRL => {
                self.cycle_reply(cx, false, false);
            }
            (ChordKey::ArrowUp, mods) if mods == (KeyModifiers::CTRL | KeyModifiers::SHIFT) => {
                self.cycle_reply(cx, true, true);
            }
            (ChordKey::ArrowDown, mods) if mods == (KeyModifiers::CTRL | KeyModifiers::SHIFT) => {
                self.cycle_reply(cx, false, true);
            }
            (ChordKey::Escape, mods)
                if (mods == KeyModifiers::EMPTY || mods == KeyModifiers::CTRL)
                    && self.selected.take().is_some() =>
            {
                self.selected_mention = false;
                self.toast(cx, "Cancelled quick reply", ToastKind::Info);
            }
            _ => {}
        }
    }

    fn on_outgoing_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let Some(ref sel) = self.selected else {
            return Verdict::Pass;
        };
        let active = cx
            .messages()
            .active_channel_id()
            .ok()
            .flatten()
            .and_then(|s| parse_snowflake(Some(&s)));
        if active != Some(sel.channel_id) {
            return Verdict::Pass;
        }
        let Ok(payload) = serde_json::from_str::<OutgoingContentPayload>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(content) = payload.content.as_deref().map(str::trim) else {
            return Verdict::Pass;
        };
        if content.is_empty() || content.starts_with('/') {
            return Verdict::Pass;
        }
        let ch_str = sel.channel_id.to_string();
        let reply_str = sel.message_id.to_string();
        match cx
            .actions()
            .send_message(&ch_str, content, Some(&reply_str), None)
        {
            Ok(req_id) => {
                self.pending_sends.insert(req_id);
                self.selected = None;
                self.selected_mention = false;
                Verdict::Block
            }
            Err(_) => {
                self.selected = None;
                self.selected_mention = false;
                self.toast(cx, "Quick reply send unavailable; sending normally", ToastKind::Warning);
                Verdict::Pass
            }
        }
    }

    fn on_rest_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        if !self.pending_sends.remove(&req_id) || !self.enabled {
            return;
        }
        if !matches!(res, Ok(resp) if (200..300).contains(&resp.status_code)) {
            self.toast(cx, "Failed to send quick reply", ToastKind::Failure);
        }
    }
}

#[cfg(test)]
mod tests;
