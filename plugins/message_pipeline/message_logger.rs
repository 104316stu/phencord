//! MessageLogger plugin implementation.

use std::sync::{Mutex, PoisonError};

use serde_json::{json, Value};

use crate::plugins::api::{parse_id_list, NativePlugin, PluginContext, PluginSpec};

use super::helpers::{
    format_iso8601_from_ms, is_foreign_author, is_msg_self, json_str_id, msg_author_id,
    msg_author_name, truncate_chars, truncate_utf8_bytes, unix_now_ms,
};
use super::message_logger_state::{
    escape_logger_markdown, EditHistoryEntry, LoggedMessage, MessageLoggerState,
    MESSAGE_LOGGER_SPEC,
};

const MESSAGE_LOGGER_CAPACITY: usize = 1024;
pub(super) const MESSAGE_LOGGER_MAX_EDITS_PER_MSG: usize = 32;
const MESSAGE_LOGGER_MAX_ENTRY_BYTES: usize = 4096;
const MESSAGE_LOGGER_MAX_HISTORY_CHARS: usize = 2000;

pub(super) struct MessageLoggerPlugin {
    pub(super) state: Mutex<MessageLoggerState>,
}

impl MessageLoggerPlugin {
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(MessageLoggerState::with_capacity(MESSAGE_LOGGER_CAPACITY)),
        }
    }

    #[cfg(test)]
    pub(super) fn with_capacity(cap: usize) -> Self {
        Self {
            state: Mutex::new(MessageLoggerState::with_capacity(cap)),
        }
    }

    fn should_ignore(msg: &Value, ctx: &PluginContext<'_>) -> bool {
        if ctx.bool("ignoreBots")
            && msg
                .get("author")
                .and_then(|a| a.get("bot"))
                .and_then(Value::as_bool)
                == Some(true)
        {
            return true;
        }
        if let Some(uid) = msg_author_id(msg) {
            if parse_id_list(ctx.str("ignoreUsers")).contains(&uid.as_str()) {
                return true;
            }
        }
        if let Some(cid) = msg.get("channel_id").and_then(json_str_id) {
            if parse_id_list(ctx.str("ignoreChannels")).contains(&cid.as_str()) {
                return true;
            }
        }
        if let Some(gid) = msg.get("guild_id").and_then(json_str_id) {
            if parse_id_list(ctx.str("ignoreGuilds")).contains(&gid.as_str()) {
                return true;
            }
        }
        false
    }
}

impl NativePlugin for MessageLoggerPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &MESSAGE_LOGGER_SPEC
    }

    fn on_enable(&self, ctx: &PluginContext<'_>) {
        // Strictly RAM-only cache (never reads or persists private messages/DMs on disk).
        self.sync_theme(ctx);
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        // Wipe RAM cache completely on disable — never dump private DMs/messages to disk.
        {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.clear();
        }
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn dynamic_css(&self, ctx: &PluginContext<'_>) -> Option<String> {
        let edit_rule = if ctx.bool("inlineEdits") {
            ".messagelogger-edited, [data-ml-edited=\"true\"] { opacity: 0.75; text-decoration: line-through; }"
        } else {
            ".messagelogger-edited, [data-ml-edited=\"true\"] { border-left: 2px solid #faa61a; padding-left: 6px; }"
        };
        Some(edit_rule.to_owned())
    }

    fn on_incoming_message(&self, msg: &mut Value, ctx: &PluginContext<'_>) -> bool {
        if Self::should_ignore(msg, ctx) {
            return false;
        }
        // Own messages stay untouched: their stored text fills the edit box and would be sent.
        if is_msg_self(msg, None) {
            return false;
        }
        let Some(id) = msg.get("id").and_then(json_str_id) else {
            return false;
        };
        let channel_id = msg
            .get("channel_id")
            .and_then(json_str_id)
            .unwrap_or_default();
        let guild_id = msg.get("guild_id").and_then(json_str_id);
        let author_id = msg_author_id(msg).unwrap_or_default();
        let author_name = truncate_utf8_bytes(&msg_author_name(msg), 64);
        // Text as the server sent it: a copy from Discord's disk cache may carry our earlier rendering.
        let raw_content_opt = msg
            .get("content")
            .and_then(Value::as_str)
            .map(|s| strip_rendered_history(s).to_owned());
        let incoming_content = raw_content_opt
            .as_deref()
            .map(|s| truncate_utf8_bytes(s, MESSAGE_LOGGER_MAX_ENTRY_BYTES))
            .unwrap_or_default();

        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        // Skip edit recording when `"content"` field is absent (e.g. embed-only `MESSAGE_UPDATE`).
        let Some(raw_content) = raw_content_opt else {
            if st.entries.contains_key(&id) {
                st.touch(&id);
            }
            return false;
        };
        let Some(existing) = st.entries.get_mut(&id) else {
            // First sighting: store in bounded RAM-only LRU cache without modifying the payload.
            st.upsert(LoggedMessage {
                id,
                channel_id,
                guild_id,
                author_id,
                author_name,
                latest_content: incoming_content,
                edits: Vec::new(),
            });
            return false;
        };
        if existing.latest_content != incoming_content {
            let prev_content = std::mem::replace(&mut existing.latest_content, incoming_content);
            let edit_ts = msg
                .get("edited_timestamp")
                .and_then(Value::as_str)
                .map(|s| truncate_utf8_bytes(s, 64))
                .unwrap_or_else(|| format_iso8601_from_ms(unix_now_ms()));
            if ctx.bool("logEdits")
                && !prev_content.trim().is_empty()
                && existing.edits.last().is_none_or(|e| e.content != prev_content)
            {
                if existing.edits.len() >= MESSAGE_LOGGER_MAX_EDITS_PER_MSG {
                    let excess = existing.edits.len() + 1 - MESSAGE_LOGGER_MAX_EDITS_PER_MSG;
                    existing.edits.drain(..excess);
                }
                existing.edits.push(EditHistoryEntry {
                    timestamp: edit_ts,
                    content: prev_content,
                });
            }
        }
        let edits = existing.edits.clone();
        st.touch(&id);
        drop(st);
        // Shown only where we know the author is someone else, and again on every parse
        // (channel reload, disk cache) so the history does not vanish.
        if edits.is_empty() || !ctx.bool("logEdits") || !is_foreign_author(msg) {
            return false;
        }
        let Some(obj) = msg.as_object_mut() else {
            return false;
        };
        if ctx.bool("inlineEdits") {
            let rendered = format!("{}{raw_content}", render_history_lines(&edits));
            obj.insert("content".to_owned(), Value::String(rendered));
        } else {
            let history = render_history_embed(&edits);
            let embeds = obj
                .entry("embeds".to_owned())
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(arr) = embeds.as_array_mut() {
                arr.retain(|e| !is_history_embed(e));
                arr.push(history);
            }
        }
        true
    }
}

const HISTORY_LINE_SUFFIX: &str = "~~ *(edited)*";

/// Old versions as single strikethrough lines, newest last, at most `MESSAGE_LOGGER_MAX_HISTORY_CHARS`.
/// Only old versions are shortened or dropped, never the current text.
fn render_history_lines(edits: &[EditHistoryEntry]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut used = 0;
    for edit in edits.iter().rev() {
        let one_line = escape_logger_markdown(&edit.content).replace(['\r', '\n'], " ");
        let line = format!("~~{}{HISTORY_LINE_SUFFIX}\n", truncate_chars(one_line.trim(), 300));
        used += line.chars().count();
        if used > MESSAGE_LOGGER_MAX_HISTORY_CHARS {
            break;
        }
        lines.push(line);
    }
    lines.reverse();
    lines.concat()
}

/// Removes the history lines `render_history_lines` put in front of a message text.
pub(super) fn strip_rendered_history(content: &str) -> &str {
    let mut rest = content;
    while let Some((line, tail)) = rest.split_once('\n') {
        if line.len() > HISTORY_LINE_SUFFIX.len() + 2
            && line.starts_with("~~")
            && line.ends_with(HISTORY_LINE_SUFFIX)
        {
            rest = tail;
        } else {
            break;
        }
    }
    rest
}

fn render_history_embed(edits: &[EditHistoryEntry]) -> Value {
    let history_raw = edits
        .iter()
        .map(|e| format!("• {}", escape_logger_markdown(&e.content)))
        .collect::<Vec<_>>()
        .join("\n");
    json!({
        "type": "rich",
        "title": HISTORY_EMBED_TITLE,
        "description": truncate_chars(&history_raw, MESSAGE_LOGGER_MAX_HISTORY_CHARS),
        "color": HISTORY_EMBED_COLOR,
    })
}

const HISTORY_EMBED_TITLE: &str = "Edit History";
const HISTORY_EMBED_COLOR: u64 = 0xFAA61A;

fn is_history_embed(embed: &Value) -> bool {
    embed.get("title").and_then(Value::as_str) == Some(HISTORY_EMBED_TITLE)
        && embed.get("color").and_then(Value::as_u64) == Some(HISTORY_EMBED_COLOR)
}
