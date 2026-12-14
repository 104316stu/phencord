//! SilentMessageToggle, Unindent, and UnsuppressEmbeds plugins.

use std::sync::{Mutex, PoisonError};

use serde_json::Value;

use crate::plugins::api::{
    mutate_json_content, HookCaps, NativePlugin, PluginContext, PluginSpec, SettingDef, SettingKind,
};

use super::helpers::{
    clear_u64_flag_field, json_str_id, set_u64_flag_field, MSG_FLAG_SUPPRESS_EMBEDS,
    MSG_FLAG_SUPPRESS_NOTIFICATIONS,
};

// ===========================================================================
// 11. SilentMessageToggle
// ===========================================================================

static SILENT_MESSAGE_TOGGLE_SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "persistState",
        label: "Persist State",
        description: "Whether to persist the state of the silent message toggle when changing channels",
        kind: SettingKind::Bool { default: false },
        requires_restart: false,
    },
    SettingDef {
        key: "autoDisable",
        label: "Auto Disable",
        description: "Automatically disable the silent message toggle again after sending one",
        kind: SettingKind::Bool { default: true },
        requires_restart: false,
    },
];

static SILENT_MESSAGE_TOGGLE_SPEC: PluginSpec = PluginSpec {
    id: "silentMessageToggle",
    name: "SilentMessageToggle",
    description: "Adds a button to the chat bar to toggle sending a silent message.",
    authors: &["aerosstube"],
    tags: &["Chat", "Utility"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::OUTGOING_MESSAGE,
    settings: SILENT_MESSAGE_TOGGLE_SETTINGS,
};

struct SilentToggleState {
    armed: bool,
    last_channel_id: Option<String>,
}

pub(super) struct SilentMessageTogglePlugin {
    state: Mutex<SilentToggleState>,
}

impl SilentMessageTogglePlugin {
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(SilentToggleState {
                armed: false,
                last_channel_id: None,
            }),
        }
    }

    /// Arms or disarms the toggle; meant for the chat-bar button, which does not exist yet.
    /// The state lives in memory only, like Vencord's: "Persist State" keeps it across channel
    /// switches, never across restarts, so an auto-disabled toggle cannot come back armed.
    #[allow(dead_code)]
    pub fn set_armed(&self, armed: bool, _ctx: &PluginContext<'_>) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.armed = armed;
    }

    #[allow(dead_code)]
    pub fn is_armed(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .armed
    }
}

impl NativePlugin for SilentMessageTogglePlugin {
    fn spec(&self) -> &'static PluginSpec {
        &SILENT_MESSAGE_TOGGLE_SPEC
    }

    fn on_enable(&self, _ctx: &PluginContext<'_>) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.armed = false;
        st.last_channel_id = None;
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.armed = false;
            st.last_channel_id = None;
        }
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn on_outgoing_message(&self, msg: &mut Value, ctx: &PluginContext<'_>) -> bool {
        let persist = ctx.bool("persistState");
        let auto_disable = ctx.bool("autoDisable");
        let current_channel = msg.get("channel_id").and_then(json_str_id);

        // Explicit `@silent ` prefix triggers silent mode and is stripped cleanly from REST content.
        let explicit_prefix = msg
            .get("content")
            .and_then(Value::as_str)
            .is_some_and(|c| c.starts_with("@silent "));

        let should_silence = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if !persist {
                if let (Some(prev), Some(curr)) = (&st.last_channel_id, &current_channel) {
                    if prev != curr {
                        st.armed = false;
                    }
                }
            }
            if let Some(ch) = current_channel {
                st.last_channel_id = Some(ch);
            }
            let active = st.armed || explicit_prefix;
            if st.armed && auto_disable {
                st.armed = false;
            }
            active
        };

        if !should_silence {
            return false;
        }

        let Some(obj) = msg.as_object_mut() else {
            return false;
        };
        let mut modified = set_u64_flag_field(obj, "flags", MSG_FLAG_SUPPRESS_NOTIFICATIONS);
        if let Some(stripped) = obj
            .get("content")
            .and_then(Value::as_str)
            .and_then(|c| c.strip_prefix("@silent "))
            .map(str::to_owned)
        {
            obj.insert("content".to_owned(), Value::String(stripped));
            modified = true;
        }
        modified
    }
}

// ===========================================================================
// 13. Unindent
// ===========================================================================

static UNINDENT_SPEC: PluginSpec = PluginSpec {
    id: "unindent",
    name: "Unindent",
    description: "Trims leading indentation from codeblocks",
    authors: &["aerosstube"],
    tags: &["Chat", "Utility"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::EDIT_MESSAGE.0),
    settings: &[],
};

pub(super) struct UnindentPlugin;

fn unindent_body(body: &str) -> String {
    let expanded = body.replace('\t', "    ");
    let min_indent = expanded
        .split('\n')
        .filter(|line| line.chars().any(|c| !c.is_whitespace()))
        .map(|line| line.bytes().take_while(|&b| b == b' ').count())
        .min()
        .unwrap_or(0);

    if min_indent == 0 {
        return expanded;
    }

    let mut out = String::with_capacity(expanded.len());
    for (idx, line) in expanded.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let leading_spaces = line.bytes().take_while(|&b| b == b' ').count();
        let strip = leading_spaces.min(min_indent);
        out.push_str(&line[strip..]);
    }
    out
}

/// Trims common leading indentation inside every fenced Markdown code block (```...```).
pub fn unindent_codeblocks(text: &str) -> Option<String> {
    if !text.contains("```") {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    let mut changed = false;

    while i < bytes.len() {
        if bytes[i] == b'`' {
            let mut ticks = 0usize;
            while i + ticks < bytes.len() && bytes[i + ticks] == b'`' {
                ticks += 1;
            }
            if ticks >= 3 {
                let open_end = i + ticks;
                let mut j = open_end;
                let mut close_pos = None;
                while j < bytes.len() {
                    if bytes[j] == b'`' {
                        let mut c = 0usize;
                        while j + c < bytes.len() && bytes[j + c] == b'`' {
                            c += 1;
                        }
                        if c == ticks {
                            close_pos = Some(j);
                            break;
                        }
                        j += c;
                    } else {
                        j += 1;
                    }
                }
                if let Some(cpos) = close_pos {
                    let inner = &text[open_end..cpos];
                    let fence = &text[i..open_end];
                    out.push_str(fence);
                    if let Some(nl) = inner.find('\n') {
                        let header = &inner[..nl];
                        let is_lang_tag = !header.contains(' ') && !header.contains('\t');
                        if is_lang_tag {
                            out.push_str(header);
                            out.push('\n');
                            let body = &inner[nl + 1..];
                            let unindented = unindent_body(body);
                            if unindented != body {
                                changed = true;
                            }
                            out.push_str(&unindented);
                        } else {
                            let unindented = unindent_body(inner);
                            if unindented != inner {
                                changed = true;
                            }
                            out.push_str(&unindented);
                        }
                    } else {
                        out.push_str(inner);
                    }
                    out.push_str(fence);
                    i = cpos + ticks;
                    continue;
                }
            }
            out.push_str(&text[i..i + ticks]);
            i += ticks;
            continue;
        }
        let Some(ch) = text[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }

    if changed && out != text {
        Some(out)
    } else {
        None
    }
}

impl NativePlugin for UnindentPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &UNINDENT_SPEC
    }

    fn on_outgoing_message(&self, msg: &mut Value, _ctx: &PluginContext<'_>) -> bool {
        mutate_json_content(msg, unindent_codeblocks)
    }

    fn on_edit_message(&self, content: &mut String, _ctx: &PluginContext<'_>) -> bool {
        if let Some(updated) = unindent_codeblocks(content) {
            *content = updated;
            true
        } else {
            false
        }
    }
}

// ===========================================================================
// 14. UnsuppressEmbeds
// ===========================================================================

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
    capabilities: HookCaps::INCOMING_MESSAGE,
    settings: &[],
};

pub(super) struct UnsuppressEmbedsPlugin;

fn unsuppress_recursive(msg: &mut Value) -> bool {
    let Some(obj) = msg.as_object_mut() else {
        return false;
    };
    let mut modified = clear_u64_flag_field(obj, "flags", MSG_FLAG_SUPPRESS_EMBEDS);
    if let Some(referenced) = obj.get_mut("referenced_message") {
        if unsuppress_recursive(referenced) {
            modified = true;
        }
    }
    modified
}

impl NativePlugin for UnsuppressEmbedsPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &UNSUPPRESS_EMBEDS_SPEC
    }

    fn on_incoming_message(&self, msg: &mut Value, _ctx: &PluginContext<'_>) -> bool {
        unsuppress_recursive(msg)
    }
}
