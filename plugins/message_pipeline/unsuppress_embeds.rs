//! UnsuppressEmbeds plugin: renders a native hover-bar button on messages with embeds or
//! suppressed embeds and toggles `SUPPRESS_EMBEDS` (`1 << 2`) via Discord's authenticated REST API.

use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex, PoisonError};

use serde_json::{json, Value};

use crate::plugins::api::actions::{self, Method, ToastKind};
use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, Ui, UiAction, UiNode, UiTarget,
};

use super::helpers::{is_snowflake, json_str_id, MSG_FLAG_SUPPRESS_EMBEDS};

const MAX_TRACKED_EMBED_MESSAGES: usize = 512;
const BAR_TEXT: UiTarget = UiTarget::Id("bar-text-{}-{}");
const HOVER_BAR: UiTarget = UiTarget::ParentOf(&BAR_TEXT);
const EMBED_ARTICLE: UiTarget = UiTarget::IdPrefix("embed-article-");
const EMBED_ROW: UiTarget = UiTarget::IdPrefix("chat-row-");
const TARGETS: &[UiTarget] = &[HOVER_BAR, EMBED_ARTICLE, EMBED_ROW];
pub(super) const ACTION_TOGGLE_EMBEDS: u32 = 1;

static UNSUPPRESS_EMBEDS_SPEC: PluginSpec = PluginSpec {
    id: "unsuppressEmbeds",
    name: "UnsuppressEmbeds",
    description: "Allows you to unsuppress embeds in messages",
    authors: &["aerosstube"],
    tags: &["Chat", "Utility"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::GATEWAY.0 | HookCaps::UI.0),
    settings: &[],
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EmbedMessageMeta {
    pub(super) channel_id: String,
    pub(super) flags: u64,
    pub(super) has_embeds: bool,
}

impl EmbedMessageMeta {
    pub(super) const fn is_suppressed(&self) -> bool {
        (self.flags & MSG_FLAG_SUPPRESS_EMBEDS) != 0
    }

    pub(super) const fn should_show_button(&self) -> bool {
        self.has_embeds || self.is_suppressed()
    }
}

#[derive(Default)]
struct EmbedCache {
    entries: HashMap<u64, EmbedMessageMeta>,
    order: VecDeque<u64>,
}

impl EmbedCache {
    fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    fn record(&mut self, msg_id: u64, meta: EmbedMessageMeta) {
        if !self.entries.contains_key(&msg_id) {
            self.order.push_back(msg_id);
            while self.order.len() > MAX_TRACKED_EMBED_MESSAGES {
                if let Some(old) = self.order.pop_front() {
                    self.entries.remove(&old);
                }
            }
        }
        self.entries.insert(msg_id, meta);
    }

    fn record_visible_embed(&mut self, msg_id: u64) {
        if self.entries.contains_key(&msg_id) {
            return;
        }
        self.record(
            msg_id,
            EmbedMessageMeta {
                channel_id: String::new(),
                flags: 0,
                has_embeds: true,
            },
        );
    }

    fn update_channel_and_flags(
        &mut self,
        msg_id: u64,
        channel_id: &str,
        new_flags: u64,
    ) {
        if let Some(entry) = self.entries.get_mut(&msg_id) {
            if entry.channel_id.is_empty() && is_snowflake(channel_id) {
                entry.channel_id = channel_id.to_owned();
            }
            entry.flags = new_flags;
        }
    }

    fn get(&self, msg_id: u64) -> Option<EmbedMessageMeta> {
        self.entries.get(&msg_id).cloned()
    }

    fn update_flags(&mut self, msg_id: u64, new_flags: u64, has_embeds: Option<bool>) -> bool {
        let Some(entry) = self.entries.get_mut(&msg_id) else {
            return false;
        };
        let mut changed = false;
        if entry.flags != new_flags {
            entry.flags = new_flags;
            changed = true;
        }
        if let Some(he) = has_embeds {
            if entry.has_embeds != he {
                entry.has_embeds = he;
                changed = true;
            }
        }
        changed
    }
}

static EMBED_CACHE: LazyLock<Mutex<EmbedCache>> = LazyLock::new(Mutex::default);

pub(super) struct UnsuppressEmbedsPlugin;

impl UnsuppressEmbedsPlugin {
    /// Builds the hover-bar button for `msg_id` if it has embeds or `SUPPRESS_EMBEDS` set.
    pub(super) fn hover_button_for(msg_id: u64) -> Option<Ui> {
        let meta = EMBED_CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(msg_id)?;
        if !meta.should_show_button() {
            return None;
        }
        let (icon, tooltip) = if meta.is_suppressed() {
            ("Eye", "Unsuppress Embeds")
        } else {
            ("EyeSlash", "Suppress Embeds")
        };
        Some(Ui::icon_button(
            icon,
            tooltip,
            UiAction::new(ACTION_TOGGLE_EMBEDS, msg_id),
        ))
    }

    /// Reads the cached embed metadata for `msg_id` (used by tests).
    #[cfg(test)]
    pub(super) fn cached_meta(msg_id: u64) -> Option<EmbedMessageMeta> {
        EMBED_CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(msg_id)
    }

    /// Clears global cache (used by tests).
    #[cfg(test)]
    pub(super) fn clear_cache_for_tests() {
        EMBED_CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

fn parse_embed_meta(msg: &Value) -> Option<(u64, EmbedMessageMeta)> {
    let id_str = msg.get("id").and_then(json_str_id)?;
    let msg_id = id_str.parse::<u64>().ok()?;
    let channel_id = msg.get("channel_id").and_then(json_str_id)?;
    if !is_snowflake(&channel_id) {
        return None;
    }
    let flags = msg.get("flags").and_then(Value::as_u64).unwrap_or(0);
    let has_embeds = msg
        .get("embeds")
        .and_then(Value::as_array)
        .is_some_and(|arr| !arr.is_empty());
    Some((
        msg_id,
        EmbedMessageMeta {
            channel_id,
            flags,
            has_embeds,
        },
    ))
}

fn dispatch_toggle_patch(channel_id: String, msg_id: u64, new_flags: u64, was_suppressed: bool) {
    if !is_snowflake(&channel_id) {
        actions::toast("Could not resolve message channel", ToastKind::Error);
        return;
    }
    let path = format!("/channels/{channel_id}/messages/{msg_id}");
    let cid_for_cb = channel_id;
    let queued = actions::rest(
        Method::Patch,
        &path,
        Some(json!({ "flags": new_flags })),
        move |res| match res {
            Ok(resp) if (200..300).contains(&resp.status) => {
                {
                    let mut cache = EMBED_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
                    cache.update_channel_and_flags(msg_id, &cid_for_cb, new_flags);
                }
                #[cfg(not(test))]
                crate::ui_tap::request_refresh();
                let label = if was_suppressed {
                    "Unsuppressed embeds"
                } else {
                    "Suppressed embeds"
                };
                actions::toast(label, ToastKind::Success);
            }
            _ => {
                let label = if was_suppressed {
                    "Failed to unsuppress embeds"
                } else {
                    "Failed to suppress embeds"
                };
                actions::toast(label, ToastKind::Error);
            }
        },
    );
    if !queued {
        actions::toast("Could not toggle embeds right now", ToastKind::Error);
    }
}

impl NativePlugin for UnsuppressEmbedsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &UNSUPPRESS_EMBEDS_SPEC
    }

    fn ui_targets(&self) -> &'static [UiTarget] {
        TARGETS
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        EMBED_CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn on_incoming_message(&self, msg: &mut Value, _ctx: &PluginContext<'_>) -> bool {
        if let Some((msg_id, meta)) = parse_embed_meta(msg) {
            if meta.should_show_button() {
                EMBED_CACHE
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .record(msg_id, meta);
            }
        }
        // Cache-only: never strip flags locally; toggling goes through Discord's REST API.
        false
    }

    fn on_gateway_event(&self, event: &str, payload: &Value, ctx: &PluginContext<'_>) {
        if event != "MESSAGE_UPDATE" {
            return;
        }
        let Some(msg_id) = payload
            .get("id")
            .and_then(json_str_id)
            .and_then(|s| s.parse::<u64>().ok())
        else {
            return;
        };
        let has_embeds = payload
            .get("embeds")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty());
        let flags_opt = payload.get("flags").and_then(Value::as_u64);
        let updated = {
            let mut cache = EMBED_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(new_flags) = flags_opt {
                if cache.update_flags(msg_id, new_flags, has_embeds) {
                    true
                } else if let Some((_, meta)) = parse_embed_meta(payload) {
                    if meta.should_show_button() {
                        cache.record(msg_id, meta);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            }
        };
        if updated {
            ctx.refresh_ui();
        }
    }

    fn on_ui(&self, node: &mut UiNode<'_>, _ctx: &PluginContext<'_>) {
        let Some(msg_id) = node.ancestor_number("msg") else {
            return;
        };
        match node.target() {
            HOVER_BAR => {
                if let Some(btn) = Self::hover_button_for(msg_id) {
                    node.insert(node.len().saturating_sub(1), &btn);
                }
            }
            EMBED_ARTICLE => {
                EMBED_CACHE
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .record_visible_embed(msg_id);
            }
            EMBED_ROW if node.id_name().is_some_and(|id| id.contains(".kembed-")) => {
                EMBED_CACHE
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .record_visible_embed(msg_id);
            }
            _ => {}
        }
    }

    fn on_ui_action(&self, action: UiAction, _ctx: &PluginContext<'_>) {
        if action.key != ACTION_TOGGLE_EMBEDS {
            return;
        }
        let msg_id = action.arg;
        let Some(meta) = EMBED_CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(msg_id)
        else {
            return;
        };
        let was_suppressed = meta.is_suppressed();
        let new_flags = meta.flags ^ MSG_FLAG_SUPPRESS_EMBEDS;
        if is_snowflake(&meta.channel_id) {
            dispatch_toggle_patch(meta.channel_id, msg_id, new_flags, was_suppressed);
        } else {
            let queued = actions::visible_channel(move |ch_opt| {
                if let Some(ch_id) = ch_opt.filter(|&id| id != 0) {
                    dispatch_toggle_patch(ch_id.to_string(), msg_id, new_flags, was_suppressed);
                } else {
                    actions::toast("Could not resolve message channel", ToastKind::Error);
                }
            });
            if !queued {
                actions::toast("Could not toggle embeds right now", ToastKind::Error);
            }
        }
    }
}
