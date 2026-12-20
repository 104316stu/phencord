//! WASM `@0.2.0` port of `ImageFilename` (`imageFilename`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod decode;

pub use cache::{
    format_media_label, sanitize_filename, sanitize_url, MediaEntry, MAX_CACHED_MESSAGES,
    MAX_LABEL_BYTES, MAX_MEDIA_PER_MSG, MAX_MESSAGES_PER_BATCH, MAX_REST_BODY_BYTES,
    MAX_TOOLTIP_BYTES,
};
use cache::{node_attachment_id, node_message_id, MediaCache};
use decode::{MessagePayload, MessagesBatch};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    RestInterceptClass, RestInterceptEvent, Settings, UiColor, UiElement, UiLeafElement,
    UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget, UiTextSpec, Verdict,
};

const TARGET_EMBED_ARTICLE: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct ImageFilenameSettings {
    #[setting(
        key = "showFullUrl",
        label = "Show Full Url",
        description = "Show the full URL of the image instead of just the file name. Always enabled for GIFs because they usually have no meaningful file name",
        default = false
    )]
    pub show_full_url: bool,
}

/// Verified `2.0.101686`-compatible targets for image and GIF media nodes.
pub fn image_filename_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::Id("{}-img".to_owned())),
        UiTarget::Leaf(UiLeafTarget::Id("{}-tile".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "embed-article-".to_owned(),
        )),
    ]
}

fn select_entry(
    entries: &[MediaEntry],
    attachment_id: Option<u64>,
    prefer_embed: bool,
) -> Option<&MediaEntry> {
    if let Some(id) = attachment_id {
        if let Some(found) = entries.iter().find(|e| e.id == Some(id)) {
            return Some(found);
        }
    }
    if prefer_embed {
        if let Some(found) = entries.iter().find(|e| e.is_embed) {
            return Some(found);
        }
    }
    entries.first()
}

#[phencord_sdk::plugin_v2(
    id = "imageFilename",
    name = "ImageFilename",
    description = "Display the file name of images & GIFs as a tooltip when hovering over them",
    authors = ["aerosstube"],
    tags = ["Media", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway],
    needs_v2 = [UiTapLayout, DiscordRestIntercept],
    gateway_events = ["MESSAGE_CREATE", "MESSAGE_UPDATE"],
    hooks = [GatewayEvent, UiLayout, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ImageFilename {
    enabled: bool,
    cache: MediaCache,
}

impl ImageFilename {
    pub fn cached_count(&self) -> usize {
        self.cache.len()
    }

    pub fn cached_media(&self, msg_id: u64) -> Option<&[MediaEntry]> {
        self.cache.get(msg_id)
    }

    pub fn apply_enable(
        &mut self,
        cx: &mut CxV2<'_, ImageFilenameSettings>,
    ) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui_tap().set_ui_targets(&image_filename_targets())?;
        cx.rest()
            .subscribe_rest_responses(&[RestInterceptClass::ChannelMessages])?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, ImageFilenameSettings>) {
        self.enabled = false;
        self.cache.clear();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.rest().subscribe_rest_responses(&[]);
    }
}

impl Plugin for ImageFilename {
    type Settings = ImageFilenameSettings;

    fn manifest() -> PluginManifest {
        ImageFilename::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ImageFilename {
    fn manifest_v2() -> PluginManifestV2 {
        ImageFilename::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        let is_update = match event.name.as_str() {
            "MESSAGE_CREATE" => false,
            "MESSAGE_UPDATE" => true,
            _ => return,
        };
        let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) else {
            return;
        };
        if self.cache.ingest_message(&msg, is_update) {
            let _ = cx.ui().request_refresh();
        }
    }

    fn on_rest_intercept(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if !self.enabled
            || ev.class != RestInterceptClass::ChannelMessages
            || !(200..300).contains(&ev.status_code)
            || ev.body_json.len() > MAX_REST_BODY_BYTES
        {
            return Verdict::Pass;
        }
        let Ok(batch) = serde_json::from_str::<MessagesBatch>(&ev.body_json) else {
            return Verdict::Pass;
        };
        let mut updated = false;
        for msg in &batch.0 {
            updated |= self.cache.ingest_message(msg, false);
        }
        if updated {
            let _ = cx.ui().request_refresh();
        }
        Verdict::Pass
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || node.matched_target_idx > TARGET_EMBED_ARTICLE {
            return Vec::new();
        }
        let Some(msg_id) = node_message_id(node) else {
            return Vec::new();
        };
        let Some(entries) = self.cache.get(msg_id) else {
            return Vec::new();
        };
        let prefer_embed = node.matched_target_idx == TARGET_EMBED_ARTICLE;
        let Some(entry) = select_entry(entries, node_attachment_id(node), prefer_embed) else {
            return Vec::new();
        };
        let (text, tooltip) = format_media_label(entry, cx.settings().show_full_url);
        // Live `ui_bridge.rs` currently renders `text` inline and drops `tooltip`;
        // keep `tooltip` populated for future hover-tooltip host support.
        vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
            UiTextSpec {
                text,
                color: Some(UiColor::SemanticToken("muted".to_owned())),
                font_size_px: Some(11.0),
                bold: false,
                tooltip: Some(tooltip),
            },
        )))]
    }
}

#[cfg(test)]
mod tests;
