//! WASM `@0.2.0` port of `PreviewMessage` (`previewMessage`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod markdown;

pub use markdown::{
    render_message_preview, truncate_utf8, RenderedPreview, MAX_PREVIEW_INPUT_BYTES,
    MAX_PREVIEW_OUTPUT_BYTES,
};
use phencord_sdk::{
    Cx, CxV2, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    ToastKind, UiActionEvent, UiElement, UiIconButtonSpec, UiLeafElement, UiLeafTarget,
    UiNodeSnapshot, UiOp, UiTarget,
};

pub const ACTION_PREVIEW: &str = "preview-message-open";
pub const PANEL_ID: &str = "previewMessage";
const PENDING_TIMEOUT_MS: u64 = 5_000;
const MAX_NOTICE_BYTES: usize = 1_500;
const MAX_TOAST_BYTES: usize = 220;

/// Targets the verified `composer-area` anchor via `element_id` or `automation_id`.
pub fn preview_message_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
        "composer-area".to_owned(),
    ))]
}

/// Builds the composer Preview button using the host-allowlisted `Eye` icon.
pub fn preview_button_element() -> UiElement {
    UiElement::Leaf(UiLeafElement::IconButton(UiIconButtonSpec {
        action_id: ACTION_PREVIEW.to_owned(),
        icon_name: "Eye".to_owned(),
        tooltip: Some("Preview message".to_owned()),
        target_id: None,
        payload_json: None,
        color: None,
        active: false,
    }))
}

fn format_notice_body(rendered: &RenderedPreview) -> String {
    let header = format!(
        "Preview ({} chars, {} words, {} lines):\n",
        rendered.char_count, rendered.word_count, rendered.line_count
    );
    let max_body = MAX_NOTICE_BYTES.saturating_sub(header.len());
    format!("{header}{}", truncate_utf8(&rendered.preview, max_body))
}

fn format_toast_body(rendered: &RenderedPreview) -> String {
    let single_line = rendered.preview.replace('\n', " ");
    let prefix = "Preview: ";
    let max_body = MAX_TOAST_BYTES.saturating_sub(prefix.len() + 3);
    if single_line.len() <= max_body {
        format!("{prefix}{single_line}")
    } else {
        format!("{prefix}{}...", truncate_utf8(&single_line, max_body))
    }
}

#[derive(Debug)]
struct PendingDraftRead {
    req_id: u64,
    started_at_ms: u64,
    channel_id: Option<String>,
}

#[phencord_sdk::plugin_v2(
    id = "previewMessage",
    name = "PreviewMessage",
    description = "Lets you preview your message before sending it.",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, Notifications, UiSurface, Time],
    needs_v2 = [UiTapLayout, ComposerRead, SettingsPanelSnapshot],
    hooks = [UiLayout, UiAction, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct PreviewMessage {
    enabled: bool,
    pending: Option<PendingDraftRead>,
    last_preview: Option<RenderedPreview>,
}

impl PreviewMessage {
    /// Returns the most recently rendered preview snapshot, if any.
    pub fn last_preview(&self) -> Option<&RenderedPreview> {
        self.last_preview.as_ref()
    }

    fn request_preview(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        let now_ms = cx.time().now_ms().unwrap_or(0);
        if let Some(p) = &self.pending {
            if now_ms.saturating_sub(p.started_at_ms) < PENDING_TIMEOUT_MS {
                return;
            }
        }
        let channel_id = cx.messages().active_channel_id().ok().flatten();
        match cx.composer().request_composer_text() {
            Ok(req_id) => {
                self.pending = Some(PendingDraftRead {
                    req_id,
                    started_at_ms: now_ms,
                    channel_id,
                });
            }
            Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Could not read composer draft", ToastKind::Failure);
            }
        }
    }
}

impl Plugin for PreviewMessage {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        PreviewMessage::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for PreviewMessage {
    fn manifest_v2() -> PluginManifestV2 {
        PreviewMessage::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.pending = None;
        self.last_preview = None;
        cx.ui_tap().set_ui_targets(&preview_message_targets())?;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.pending = None;
        self.last_preview = None;
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
    }

    fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || node.matched_target_idx != 0 {
            return Vec::new();
        }
        vec![UiOp::PushElement(preview_button_element())]
    }

    fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
        if !self.enabled || action.action_id != ACTION_PREVIEW {
            return;
        }
        self.request_preview(cx);
    }

    fn on_composer_text(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        text: Option<&str>,
    ) {
        if !self.enabled {
            return;
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        if pending.req_id != req_id {
            self.pending = Some(pending);
            return;
        }

        let Some(rendered) = text.and_then(render_message_preview) else {
            self.last_preview = None;
            let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
            let _ = cx.system().show_typed_toast(
                "Nothing to preview — your draft is empty.",
                ToastKind::Info,
            );
            return;
        };

        if let Ok(json) = serde_json::to_string(&rendered) {
            let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &json);
        }
        if let Some(channel_id) = pending
            .channel_id
            .or_else(|| cx.messages().active_channel_id().ok().flatten())
        {
            let _ = cx
                .messages()
                .emit_local_notice(&channel_id, &format_notice_body(&rendered));
        }
        let _ = cx
            .system()
            .show_typed_toast(&format_toast_body(&rendered), ToastKind::Info);
        self.last_preview = Some(rendered);
        let _ = cx.ui().request_refresh();
    }
}

#[cfg(test)]
mod tests;
