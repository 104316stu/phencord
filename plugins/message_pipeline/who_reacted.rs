//! WhoReacted plugin: observes visible reaction pills via the UI tap, fetches reacting users
//! through Discord's authenticated REST API with bounded LRU/TTL caching and rate-limit backoff,
//! and renders reactor display names cleanly on each reaction pill.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::plugins::api::actions::{self, Method, RestError};
use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, SettingDef, SettingKind, Ui, UiColor,
    UiNode, UiTarget,
};

use super::helpers::{is_snowflake, json_str_id};
pub(super) use super::who_reacted_cache::{
    extract_reactors_from_reaction, format_reactor_names, parse_users_array, ReactionEmojiMeta,
    ReactorAvatar, WhoReactedCache,
};
#[cfg(test)]
pub(super) use super::who_reacted_cache::WHO_REACTED_CACHE_TTL;

const WHO_REACTED_FETCH_LIMIT: usize = 10;
const WHO_REACTED_MAX_IN_FLIGHT: usize = 3;

const REACTION_PILL: UiTarget = UiTarget::IdPrefix("reaction-");
const TARGETS: &[UiTarget] = &[REACTION_PILL];

static WHO_REACTED_SETTINGS: &[SettingDef] = &[SettingDef {
    key: "clickableAvatars",
    label: "Clickable Avatars",
    description: "While this is enabled, clicking a reacting user's avatar will open their profile instead of adding the reaction",
    kind: SettingKind::Bool { default: true },
    requires_restart: true,
}];

static WHO_REACTED_SPEC: PluginSpec = PluginSpec {
    id: "whoReacted",
    name: "WhoReacted",
    description: "Renders the avatars of users who reacted to a message",
    authors: &["aerosstube"],
    tags: &["Reactions", "Chat", "Appearance"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(
        HookCaps::INCOMING_MESSAGE.0
            | HookCaps::GATEWAY.0
            | HookCaps::UI.0
            | HookCaps::DYNAMIC_THEME.0,
    ),
    settings: WHO_REACTED_SETTINGS,
};

/// Parses Discord's reaction pill element id (`reaction-<msg_id>-<emoji>-n`, `-b`, or `-<index>`)
/// into `(msg_id, emoji_part)`. Rejects non-pill controls like `reaction-add-<msg_id>`.
pub(super) fn parse_reaction_element_id(
    id_name: &str,
    ancestor_msg_id: Option<u64>,
) -> Option<(String, String)> {
    let rest = id_name.strip_prefix("reaction-")?;
    if rest.is_empty()
        || rest.starts_with("add-")
        || rest.starts_with("tooltip-")
        || rest.starts_with("count-")
        || rest.starts_with("picker-")
    {
        return None;
    }
    let (msg_id, after_msg) = match rest.split_once('-') {
        Some((head, tail)) if is_snowflake(head) => (head.to_owned(), tail),
        _ => (ancestor_msg_id?.to_string(), rest),
    };
    if after_msg.is_empty() {
        return None;
    }
    let emoji = match after_msg.rsplit_once('-') {
        Some((left, suffix))
            if !left.is_empty()
                && (suffix == "n"
                    || suffix == "b"
                    || (!suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))) =>
        {
            left
        }
        _ => after_msg,
    };
    if emoji.is_empty() {
        return None;
    }
    Some((msg_id, emoji.to_owned()))
}

/// Percent-encodes a Discord reaction `{emoji}` REST path segment (RFC 3986 unreserved + `:`).
pub(super) fn encode_reaction_emoji_segment(emoji: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(emoji.len() * 3);
    for &b in emoji.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b':') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

pub(super) struct WhoReactedPlugin {
    pub(super) cache: Arc<Mutex<WhoReactedCache>>,
}

impl WhoReactedPlugin {
    pub(super) fn new() -> Self {
        Self {
            cache: Arc::new(Mutex::new(WhoReactedCache::default())),
        }
    }

    /// Evaluates a visible reaction pill `(msg_id, raw_emoji)` at `now`: returns formatted reactor
    /// names if cached, and enqueues at most one REST fetch on a cache miss when not throttled.
    #[cfg(test)]
    pub(super) fn observe_reaction_pill(
        &self,
        msg_id: &str,
        raw_emoji: &str,
        now: Instant,
    ) -> Option<String> {
        self.observe_reaction_pill_with_label(msg_id, raw_emoji, None, now)
    }

    pub(super) fn observe_reaction_pill_with_label(
        &self,
        msg_id: &str,
        raw_emoji: &str,
        a11y_label: Option<&str>,
        now: Instant,
    ) -> Option<String> {
        let (cached_names, plan, lookup_channel_gen) = {
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            let (emoji_key, api_emoji) = cache.resolve_api_emoji(msg_id, raw_emoji, a11y_label);
            let key = (msg_id.to_owned(), emoji_key.clone());
            let cached_names = cache
                .reactors
                .get(&key)
                .and_then(|list| format_reactor_names(list));

            let should_fetch = !cache.is_fresh(&key, now)
                && !cache.in_flight.contains(&key)
                && cache.in_flight.len() < WHO_REACTED_MAX_IN_FLIGHT
                && cache.backoff_until.is_none_or(|until| now >= until);

            let mut lookup_gen = None;
            let plan = if should_fetch {
                let channel = cache
                    .msg_channels
                    .get(msg_id)
                    .cloned()
                    .or_else(|| cache.visible_channel.clone());
                if let Some(cid) = channel {
                    cache.in_flight.insert(key.clone());
                    let generation = cache.generation;
                    Some((cid, key, api_emoji, generation))
                } else {
                    if !cache.visible_channel_pending {
                        cache.visible_channel_pending = true;
                        lookup_gen = Some(cache.generation);
                    }
                    None
                }
            } else {
                None
            };
            (cached_names, plan, lookup_gen)
        };

        if let Some(expected_gen) = lookup_channel_gen {
            let cache_arc = Arc::clone(&self.cache);
            let queued = actions::visible_channel(move |ch_opt| {
                let mut refresh = false;
                {
                    let mut cache = cache_arc.lock().unwrap_or_else(PoisonError::into_inner);
                    cache.visible_channel_pending = false;
                    if cache.generation == expected_gen {
                        if let Some(ch_id) = ch_opt.filter(|&id| id != 0) {
                            cache.visible_channel = Some(ch_id.to_string());
                            refresh = true;
                        }
                    }
                }
                if refresh {
                    #[cfg(not(test))]
                    crate::ui_tap::request_refresh();
                }
            });
            if !queued {
                self.cache
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .visible_channel_pending = false;
            }
        }

        if let Some((channel_id, key, api_emoji, generation)) = plan {
            let encoded = encode_reaction_emoji_segment(&api_emoji);
            if encoded.is_empty() || !is_snowflake(&channel_id) || !is_snowflake(&key.0) {
                self.cache
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .in_flight
                    .remove(&key);
                return cached_names;
            }
            let path = format!(
                "/channels/{channel_id}/messages/{}/reactions/{encoded}?limit={WHO_REACTED_FETCH_LIMIT}",
                key.0
            );
            let cache_arc = Arc::clone(&self.cache);
            let key_for_cb = key.clone();
            let queued = actions::rest(Method::Get, &path, None, move |res| {
                let done_at = Instant::now();
                let mut should_refresh = false;
                {
                    let mut cache = cache_arc.lock().unwrap_or_else(PoisonError::into_inner);
                    cache.in_flight.remove(&key_for_cb);
                    if cache.generation != generation {
                        return;
                    }
                    match res {
                        Ok(resp) if (200..300).contains(&resp.status) => {
                            let parsed = serde_json::from_slice::<Value>(&resp.body)
                                .ok()
                                .and_then(|v| v.as_array().map(|a| parse_users_array(a)))
                                .unwrap_or_default();
                            should_refresh = !parsed.is_empty();
                            cache.record(key_for_cb.0, key_for_cb.1, parsed, done_at);
                        }
                        Err(RestError::RateLimited { retry_after }) => {
                            let wait = Duration::from_secs_f64(retry_after.clamp(1.0, 300.0));
                            cache.backoff_until = Some(done_at + wait);
                        }
                        _ => {
                            cache.record(key_for_cb.0, key_for_cb.1, Vec::new(), done_at);
                        }
                    }
                }
                if should_refresh {
                    #[cfg(not(test))]
                    crate::ui_tap::request_refresh();
                }
            });
            if !queued {
                self.cache
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .in_flight
                    .remove(&key);
            }
        }
        cached_names
    }
}

impl NativePlugin for WhoReactedPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &WHO_REACTED_SPEC
    }

    fn ui_targets(&self) -> &'static [UiTarget] {
        TARGETS
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let clickable = ctx.bool("clickableAvatars");
        let (cursor, pointer_events) = if clickable {
            ("pointer", "auto")
        } else {
            ("default", "none")
        };
        Some(format!(
            ".vc-reactors {{ display: inline-flex; align-items: center; margin-left: 4px; }}\n\
             .vc-reactor-avatar {{\n\
               width: 16px;\n\
               height: 16px;\n\
               border-radius: 50%;\n\
               margin-left: -4px;\n\
               border: 1px solid var(--background-primary, #313338);\n\
               cursor: {cursor};\n\
               pointer-events: {pointer_events};\n\
             }}\n\
             .vc-reactor-avatar:first-child {{ margin-left: 0; }}"
        ))
    }

    fn on_incoming_message(&self, msg: &mut Value, _ctx: &PluginContext<'_>) -> bool {
        let Some(msg_id) = msg.get("id").and_then(json_str_id) else {
            return false;
        };
        let channel_id = msg.get("channel_id").and_then(json_str_id);
        let reactions = msg.get("reactions").and_then(Value::as_array);

        let mut metas = Vec::new();
        let mut inline_reactors: Vec<(String, Vec<ReactorAvatar>)> = Vec::new();
        if let Some(arr) = reactions {
            for reaction in arr {
                let emoji_id = reaction.get("emoji").and_then(|e| e.get("id")).and_then(json_str_id);
                let emoji_name = reaction
                    .get("emoji")
                    .and_then(|e| e.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                if emoji_id.is_some() || !emoji_name.is_empty() {
                    let meta = ReactionEmojiMeta {
                        id: emoji_id,
                        name: emoji_name,
                    };
                    let key = meta.key();
                    let extracted = extract_reactors_from_reaction(reaction);
                    if !extracted.is_empty() {
                        inline_reactors.push((key, extracted));
                    }
                    metas.push(meta);
                }
            }
        }

        if channel_id.is_some() || !metas.is_empty() || !inline_reactors.is_empty() {
            let now = Instant::now();
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            cache.record_msg_meta(msg_id.clone(), channel_id, metas);
            for (emoji_key, avatars) in inline_reactors {
                cache.record(msg_id.clone(), emoji_key, avatars, now);
            }
        }

        false
    }

    fn on_gateway_event(&self, event: &str, payload: &Value, ctx: &PluginContext<'_>) {
        if !matches!(
            event,
            "MESSAGE_REACTION_ADD"
                | "MESSAGE_REACTION_REMOVE"
                | "MESSAGE_REACTION_REMOVE_ALL"
                | "MESSAGE_REACTION_REMOVE_EMOJI"
        ) {
            return;
        }
        let Some(msg_id) = payload.get("message_id").and_then(json_str_id) else {
            return;
        };
        let emoji_key = payload.get("emoji").and_then(|e| {
            e.get("id")
                .and_then(json_str_id)
                .or_else(|| e.get("name").and_then(Value::as_str).map(str::to_owned))
        });
        {
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(cid) = payload.get("channel_id").and_then(json_str_id) {
                cache.record_msg_meta(msg_id.clone(), Some(cid), Vec::new());
            }
            cache.invalidate_message(&msg_id, emoji_key.as_deref());
        }
        ctx.refresh_ui();
    }

    fn on_ui(&self, node: &mut UiNode<'_>, _ctx: &PluginContext<'_>) {
        let Some(id_name) = node.id_name() else {
            return;
        };
        let Some((msg_id, raw_emoji)) =
            parse_reaction_element_id(id_name, node.ancestor_number("msg"))
        else {
            return;
        };
        if let Some(names) = self.observe_reaction_pill_with_label(
            &msg_id,
            &raw_emoji,
            node.label(),
            Instant::now(),
        ) {
            node.push(&Ui::text(names).color(UiColor::Muted).size(11.0));
        }
    }
}
