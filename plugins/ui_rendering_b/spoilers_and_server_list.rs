//! `RevealAllSpoilers` and `ServerListIndicators` native plugins.

use std::sync::{LazyLock, PoisonError, RwLock};

use serde_json::Value;

use super::helpers::{
    BoundedStringMap, MAX_CACHE_ENTRIES, MAX_ID_LEN, is_escaped, non_empty_str,
    setting_select_value,
};
use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, SelectChoice, SettingDef, SettingKind,
    mutate_json_content, transform_outside_code,
};

// ===========================================================================
// 8. RevealAllSpoilers (`revealAllSpoilers`)
// ===========================================================================

fn strip_spoilers_in_plain_chunk(chunk: &str) -> String {
    let bytes = chunk.as_bytes();
    let mut out = String::with_capacity(chunk.len());
    let mut i = 0usize;

    while i < bytes.len() {
        if i + 1 < bytes.len()
            && bytes[i] == b'|'
            && bytes[i + 1] == b'|'
            && !is_escaped(bytes, i)
        {
            let mut j = i + 2;
            let mut closing = None;
            while j + 1 < bytes.len() {
                if bytes[j] == b'|' && bytes[j + 1] == b'|' && !is_escaped(bytes, j) {
                    if j > i + 2 {
                        closing = Some(j);
                    }
                    break;
                }
                j += 1;
            }
            if let Some(end) = closing {
                out.push_str(&chunk[i + 2..end]);
                i = end + 2;
                continue;
            }
            out.push_str("||");
            i += 2;
            continue;
        }
        if let Some(ch) = chunk[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Removes Markdown `||...||` spoiler delimiters outside inline and fenced code blocks.
pub fn reveal_spoilers_in_text(text: &str) -> String {
    if !text.contains("||") {
        return text.to_owned();
    }
    transform_outside_code(text, strip_spoilers_in_plain_chunk)
}

/// Strips leading `SPOILER_` prefix(es) from a Discord attachment filename.
pub fn strip_spoiler_filename_prefix(filename: &str) -> Option<String> {
    let mut current = filename;
    let mut stripped = false;
    while let Some(rest) = current.strip_prefix("SPOILER_") {
        if rest.is_empty() {
            break;
        }
        current = rest;
        stripped = true;
    }
    if stripped {
        Some(current.to_owned())
    } else {
        None
    }
}

/// Reveals all spoilers in a single message payload when explicitly triggered by the user
/// (e.g., Ctrl-click on a spoiler).
pub fn reveal_message_spoilers(msg: &mut Value) -> bool {
    let mut modified = mutate_json_content(msg, |content| {
        let revealed = reveal_spoilers_in_text(content);
        if revealed != content {
            Some(revealed)
        } else {
            None
        }
    });

    if let Some(attachments) = msg.get_mut("attachments").and_then(Value::as_array_mut) {
        for att in attachments.iter_mut() {
            let Some(obj) = att.as_object_mut() else {
                continue;
            };
            if let Some(name) = obj.get("filename").and_then(Value::as_str) {
                if let Some(clean_name) = strip_spoiler_filename_prefix(name) {
                    obj.insert("filename".to_owned(), Value::String(clean_name));
                    modified = true;
                }
            }
            if obj.get("spoiler").and_then(Value::as_bool) == Some(true) {
                obj.insert("spoiler".to_owned(), Value::Bool(false));
                modified = true;
            }
        }
    }

    modified
}

static REVEALED_SPOILER_IDS: LazyLock<RwLock<BoundedStringMap>> =
    LazyLock::new(|| RwLock::new(BoundedStringMap::default()));

/// Marks an individual message ID as explicitly spoiler-revealed via UI trigger.
#[allow(dead_code)]
pub fn mark_message_spoilers_revealed(message_id: &str) {
    if message_id.is_empty() || message_id.len() > MAX_ID_LEN {
        return;
    }
    let mut state = REVEALED_SPOILER_IDS
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    state.insert(message_id.to_owned(), String::new(), MAX_CACHE_ENTRIES);
}

pub struct RevealAllSpoilersPlugin;

pub const REVEAL_ALL_SPOILERS_SPEC: PluginSpec = PluginSpec {
    id: "revealAllSpoilers",
    name: "RevealAllSpoilers",
    description: "Reveal all spoilers in a message by Ctrl-clicking a spoiler, or in the chat with Ctrl+Shift-click",
    authors: &["aerosstube"],
    tags: &["Accessibility", "Chat", "Shortcuts", "Utility"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
    settings: &[],
};

impl NativePlugin for RevealAllSpoilersPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &REVEAL_ALL_SPOILERS_SPEC
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        REVEALED_SPOILER_IDS
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn dynamic_css(&self, _ctx: &PluginContext<'_>) -> Option<String> {
        Some(
            ":root { --phencord-reveal-all-spoilers: 1; }\n\
             .vc-reveal-all-spoilers-revealed [class*=\"spoilerContent\"][class*=\"hidden\"] { opacity: 1 !important; filter: none !important; }\n\
             .vc-reveal-all-spoilers-revealed [class*=\"obscuredTextContent\"] { opacity: 1 !important; }\n"
                .to_owned(),
        )
    }

    fn on_incoming_message(&self, msg: &mut Value, _ctx: &PluginContext<'_>) -> bool {
        // Never destructively wipe spoilers on untriggered incoming messages.
        let Some(msg_id) = non_empty_str(msg, "id") else {
            return false;
        };
        let explicitly_revealed = REVEALED_SPOILER_IDS
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(msg_id)
            .is_some();
        if !explicitly_revealed {
            return false;
        }
        reveal_message_spoilers(msg)
    }
}

// ===========================================================================
// 9. ServerListIndicators (`serverListIndicators`)
// ===========================================================================

const SERVER_LIST_INDICATORS_MODE_OPTIONS: &[SelectChoice] = &[
    SelectChoice {
        label: "Only online friend count",
        value: "2",
    },
    SelectChoice {
        label: "Only server count",
        value: "1",
    },
    SelectChoice {
        label: "Both server and online friend counts",
        value: "3",
    },
];

const SERVER_LIST_INDICATORS_SETTINGS: &[SettingDef] = &[SettingDef {
    key: "mode",
    label: "Mode",
    description: "Mode",
    kind: SettingKind::Select {
        default: "2",
        options: SERVER_LIST_INDICATORS_MODE_OPTIONS,
    },
    requires_restart: false,
}];

/// Formats indicator labels enabled by bitmask `mode` (`1` = servers, `2` = online friends, `3` = both).
pub fn format_server_list_indicators(
    mode: u8,
    online_friends: usize,
    server_count: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    if (mode & 2) != 0 {
        out.push(format!("{online_friends} Online"));
    }
    if (mode & 1) != 0 {
        out.push(format!("{server_count} Servers"));
    }
    out
}

pub struct ServerListIndicatorsPlugin;

pub const SERVER_LIST_INDICATORS_SPEC: PluginSpec = PluginSpec {
    id: "serverListIndicators",
    name: "ServerListIndicators",
    description: "Add online friend count or server count in the server list",
    authors: &["aerosstube"],
    tags: &["Servers", "Appearance"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &["_api/serverList"],
    capabilities: HookCaps::GATEWAY.union(HookCaps::DYNAMIC_THEME),
    settings: SERVER_LIST_INDICATORS_SETTINGS,
};

impl NativePlugin for ServerListIndicatorsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &SERVER_LIST_INDICATORS_SPEC
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let mode_bits = match setting_select_value(ctx, "mode").as_str() {
            "1" => 1u8,
            "3" => 3u8,
            _ => 2u8,
        };
        let show_servers = (mode_bits & 1) != 0;
        let show_friends = (mode_bits & 2) != 0;
        let active_slots = format_server_list_indicators(mode_bits, 0, 0).len();
        let servers_disp = if show_servers { "flex" } else { "none" };
        let friends_disp = if show_friends { "flex" } else { "none" };

        Some(format!(
            ":root {{ --phencord-sli-mode: {mode_bits}; --phencord-sli-slots: {active_slots}; }}\n\
             .vc-sli-container {{ display: flex; flex-direction: column; align-items: center; gap: 4px; font-size: 11px; font-weight: 600; color: var(--text-muted); }}\n\
             .vc-sli-friends-count {{ display: {friends_disp} !important; align-items: center; gap: 4px; }}\n\
             .vc-sli-servers-count {{ display: {servers_disp} !important; align-items: center; gap: 4px; }}\n"
        ))
    }
}
