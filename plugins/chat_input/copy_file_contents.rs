//! CopyFileContents plugin: renders a native copy button on text/code file attachments, fetches
//! the bytes through Discord's signed-URL attachment fetcher (size-bounded & UTF-8 checked),
//! copies them to the clipboard, and shows a native Discord toast.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use crate::plugins::api::actions::{self, ToastKind};
use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, Ui, UiAction, UiNode, UiTarget,
};

/// Maximum attachment payload copied into the system clipboard (512 KiB).
pub(super) const MAX_COPY_FILE_BYTES: usize = 512 * 1024;
const MAX_CACHED_ATTACHMENT_MSGS: usize = 512;
const MAX_ATTACHMENTS_PER_MSG: usize = 16;

/// File attachment preview rows rendered inside `msg#<id>` (matches `HideMedia`).
const FILE_ROW: UiTarget = UiTarget::IdPrefix("chat-row-");
const TARGETS: &[UiTarget] = &[FILE_ROW];
pub(super) const ACTION_COPY_FILE_BASE: u32 = 100;

static COPY_FILE_CONTENTS_SPEC: PluginSpec = PluginSpec {
    id: "copyFileContents",
    name: "CopyFileContents",
    description: "Adds a button to text file attachments to copy their contents",
    authors: &["aerosstube"],
    tags: &["Utility"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(
        HookCaps::INCOMING_MESSAGE.0 | HookCaps::UI.0 | HookCaps::DYNAMIC_THEME.0,
    ),
    settings: &[],
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TextAttachmentMeta {
    pub(super) att_index: usize,
    pub(super) id: String,
    pub(super) filename: String,
    pub(super) url: String,
    pub(super) size: u64,
}

#[derive(Default)]
struct AttachmentCache {
    by_msg: HashMap<u64, Vec<TextAttachmentMeta>>,
    order: VecDeque<u64>,
}

impl AttachmentCache {
    fn clear(&mut self) {
        self.by_msg.clear();
        self.order.clear();
    }

    fn record(&mut self, msg_id: u64, items: Vec<TextAttachmentMeta>) {
        if items.is_empty() {
            return;
        }
        if !self.by_msg.contains_key(&msg_id) {
            self.order.push_back(msg_id);
            while self.order.len() > MAX_CACHED_ATTACHMENT_MSGS {
                if let Some(old) = self.order.pop_front() {
                    self.by_msg.remove(&old);
                }
            }
        }
        self.by_msg.insert(msg_id, items);
    }

    fn get(&self, msg_id: u64) -> Option<Vec<TextAttachmentMeta>> {
        self.by_msg.get(&msg_id).cloned()
    }
}

pub(super) fn is_text_attachment(att: &Value) -> bool {
    if let Some(ct) = att.get("content_type").and_then(|v| v.as_str()) {
        let lower = ct.to_ascii_lowercase();
        if lower.starts_with("text/")
            || lower.starts_with("application/json")
            || lower.starts_with("application/xml")
            || lower.starts_with("application/javascript")
            || lower.starts_with("application/toml")
            || lower.starts_with("application/x-yaml")
        {
            return true;
        }
    }
    if let Some(name) = att.get("filename").and_then(|v| v.as_str()) {
        if let Some((_, ext)) = name.rsplit_once('.') {
            let ext_lower = ext.to_ascii_lowercase();
            return matches!(
                ext_lower.as_str(),
                "txt"
                    | "md"
                    | "rs"
                    | "js"
                    | "ts"
                    | "tsx"
                    | "jsx"
                    | "json"
                    | "toml"
                    | "yaml"
                    | "yml"
                    | "py"
                    | "sh"
                    | "log"
                    | "csv"
                    | "xml"
                    | "html"
                    | "css"
                    | "c"
                    | "cpp"
                    | "h"
                    | "go"
                    | "java"
                    | "ini"
                    | "cfg"
            );
        }
    }
    false
}

fn json_id_string(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::to_owned)
        .or_else(|| v.as_u64().map(|n| n.to_string()))
}

fn parse_text_attachments(msg: &Value) -> Option<(u64, Vec<TextAttachmentMeta>)> {
    let msg_id = msg.get("id").and_then(json_id_string)?.parse::<u64>().ok()?;
    let attachments = msg.get("attachments").and_then(Value::as_array)?;
    let mut items = Vec::new();
    for (att_index, att) in attachments.iter().take(MAX_ATTACHMENTS_PER_MSG).enumerate() {
        if !is_text_attachment(att) {
            continue;
        }
        let url = att
            .get("url")
            .and_then(Value::as_str)
            .or_else(|| att.get("proxy_url").and_then(Value::as_str))
            .unwrap_or("");
        if !url.starts_with("https://") {
            continue;
        }
        let filename = att
            .get("filename")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("file.txt")
            .to_owned();
        let id = att
            .get("id")
            .and_then(json_id_string)
            .unwrap_or_default();
        let size = att.get("size").and_then(Value::as_u64).unwrap_or(0);
        items.push(TextAttachmentMeta {
            att_index,
            id,
            filename,
            url: url.to_owned(),
            size,
        });
    }
    (!items.is_empty()).then_some((msg_id, items))
}

/// Validates fetched attachment bytes against the size cap and UTF-8 requirement.
pub(super) fn decode_copyable_text(bytes: Vec<u8>) -> Result<String, &'static str> {
    if bytes.len() > MAX_COPY_FILE_BYTES {
        return Err("File is too large to copy (512 KiB limit)");
    }
    String::from_utf8(bytes).map_err(|_| "Cannot copy non-UTF-8 binary file")
}

/// Selects which cached text attachment in `items` corresponds to a `chat-row-*` element id.
///
/// Matches Discord Phoenix's plaintext preview controls row (`.ktext-<att_idx>.1`) and generic
/// file rows while rejecting preview bodies (`.ktext-<att_idx>.0`), embeds (`.kembed-`), and
/// inline message/embed links (`.r<N>`).
pub(super) fn match_attachment_for_row<'a>(
    items: &'a [TextAttachmentMeta],
    row_id: Option<&str>,
) -> Option<(usize, &'a TextAttachmentMeta)> {
    if items.is_empty() {
        return None;
    }
    if let Some(id_str) = row_id {
        if id_str.contains(".kembed-") {
            return None;
        }
        if let Some((_, tail)) = id_str.rsplit_once('.') {
            if tail
                .strip_prefix('r')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
        }
        if let Some((_, after_ktext)) = id_str.split_once(".ktext-") {
            let (idx_str, part) = after_ktext.split_once('.')?;
            // `.ktext-<idx>.0` is the preview text area; `.ktext-<idx>.1` is the controls footer.
            if part != "1" {
                return None;
            }
            if let Ok(att_idx) = idx_str.parse::<usize>() {
                if let Some((pos, att)) = items
                    .iter()
                    .enumerate()
                    .find(|(_, a)| a.att_index == att_idx)
                {
                    return Some((pos, att));
                }
                if let Some(att) = items.get(att_idx) {
                    return Some((att_idx, att));
                }
            }
            return Some((0, &items[0]));
        }
        if let Some((idx, att)) = items
            .iter()
            .enumerate()
            .find(|(_, a)| !a.id.is_empty() && id_str.contains(&a.id))
        {
            return Some((idx, att));
        }
        if let Some((_, suffix)) = id_str.rsplit_once('-') {
            if let Ok(idx) = suffix.parse::<usize>() {
                if let Some((pos, att)) =
                    items.iter().enumerate().find(|(_, a)| a.att_index == idx)
                {
                    return Some((pos, att));
                }
                if let Some(att) = items.get(idx) {
                    return Some((idx, att));
                }
            }
        }
    }
    Some((0, &items[0]))
}

pub(super) struct CopyFileContents {
    cache: Arc<Mutex<AttachmentCache>>,
}

impl CopyFileContents {
    pub(super) fn new() -> Self {
        Self {
            cache: Arc::new(Mutex::new(AttachmentCache::default())),
        }
    }

    /// Builds the copy button for a text attachment row under `msg_id`.
    pub(super) fn copy_button_for(&self, msg_id: u64, row_id: Option<&str>) -> Option<Ui> {
        let items = self
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(msg_id)?;
        let (idx, att) = match_attachment_for_row(&items, row_id)?;
        Some(Ui::icon_button(
            "Copy",
            format!("Copy contents of {}", att.filename),
            UiAction::new(ACTION_COPY_FILE_BASE + idx as u32, msg_id),
        ))
    }

    #[cfg(test)]
    pub(super) fn cached_attachments(&self, msg_id: u64) -> Option<Vec<TextAttachmentMeta>> {
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(msg_id)
    }
}

impl NativePlugin for CopyFileContents {
    fn spec(&self) -> &'static PluginSpec {
        &COPY_FILE_CONTENTS_SPEC
    }

    fn ui_targets(&self) -> &'static [UiTarget] {
        TARGETS
    }

    fn dynamic_css(&self, _ctx: &PluginContext<'_>) -> Option<String> {
        Some(
            ".vc-cfc-button { position: absolute; top: 8px; right: 40px; opacity: 0.85; cursor: pointer; \
             border-radius: 4px; padding: 4px; background: var(--background-secondary); }\n\
             .vc-cfc-button:hover { opacity: 1; background: var(--background-modifier-hover); }\n"
                .to_owned(),
        )
    }

    fn on_disable(&self, ctx: &PluginContext<'_>) {
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        ctx.clear_css();
        ctx.clear_semantic_tokens();
    }

    fn on_incoming_message(&self, msg: &mut Value, _ctx: &PluginContext<'_>) -> bool {
        if let Some((msg_id, items)) = parse_text_attachments(msg) {
            self.cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .record(msg_id, items);
        }
        false
    }

    fn on_ui(&self, node: &mut UiNode<'_>, _ctx: &PluginContext<'_>) {
        let Some(msg_id) = node.ancestor_number("msg") else {
            return;
        };
        if let Some(btn) = self.copy_button_for(msg_id, node.id_name()) {
            node.push(&btn);
        }
    }

    fn on_ui_action(&self, action: UiAction, _ctx: &PluginContext<'_>) {
        if action.key < ACTION_COPY_FILE_BASE {
            return;
        }
        let idx = (action.key - ACTION_COPY_FILE_BASE) as usize;
        let msg_id = action.arg;
        let Some(att) = self
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(msg_id)
            .and_then(|v| v.into_iter().nth(idx))
        else {
            return;
        };
        if att.size > MAX_COPY_FILE_BYTES as u64 {
            actions::toast(
                "File is too large to copy (512 KiB limit)",
                ToastKind::Error,
            );
            return;
        }
        let fallback_name = att.filename;
        let queued = actions::fetch_attachment(&att.url, move |res| match res {
            Ok((fetched_name, bytes)) => {
                let display_name = if fetched_name.is_empty() {
                    fallback_name
                } else {
                    fetched_name
                };
                match decode_copyable_text(bytes) {
                    Ok(text) => {
                        if actions::copy_text(&text) {
                            actions::toast(
                                &format!("Copied {display_name}"),
                                ToastKind::Success,
                            );
                        } else {
                            actions::toast(
                                "Failed to write to clipboard",
                                ToastKind::Error,
                            );
                        }
                    }
                    Err(reason) => {
                        actions::toast(reason, ToastKind::Error);
                    }
                }
            }
            Err(()) => {
                actions::toast("Failed to fetch attachment", ToastKind::Error);
            }
        });
        if !queued {
            actions::toast("Could not fetch attachment right now", ToastKind::Error);
        }
    }
}
