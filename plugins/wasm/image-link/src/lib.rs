//! WASM `@0.2.0` port of `ImageLink` (`imageLink`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod transform;

use phencord_sdk::{
    Cx, CxV2, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, Verdict,
};
use serde_json::Value;
pub use transform::{
    preserve_image_links, preserve_image_links_if_sole, DISCORD_MAX_CHARS, MARKER_SUFFIX,
    MAX_INCOMING_CONTENT_BYTES,
};

const MAX_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;

#[phencord_sdk::plugin_v2(
    id = "imageLink",
    name = "ImageLink",
    description = "Never hide image links in messages, even if it's the only content",
    authors = ["aerosstube"],
    tags = ["Media", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, EditMessage, IncomingMessage],
    hooks = [OutgoingMessage, EditMessage, IncomingMessage],
)]
#[derive(Debug, Default)]
pub struct ImageLink {
    enabled: bool,
}

impl ImageLink {
    fn rewrite_json_message(
        &self,
        payload_json: &str,
        sole_only: bool,
        max_chars: Option<usize>,
        max_bytes: Option<usize>,
    ) -> Verdict {
        if !self.enabled || payload_json.len() > MAX_PAYLOAD_BYTES || !payload_json.contains("://")
        {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(content) = msg.get("content").and_then(Value::as_str) else {
            return Verdict::Pass;
        };
        let updated = if sole_only {
            preserve_image_links_if_sole(content, max_chars, max_bytes)
        } else {
            preserve_image_links(content, max_chars, max_bytes)
        };
        let Some(updated) = updated else {
            return Verdict::Pass;
        };
        let Some(obj) = msg.as_object_mut() else {
            return Verdict::Pass;
        };
        obj.insert("content".to_owned(), Value::String(updated));
        serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
    }
}

impl Plugin for ImageLink {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ImageLink::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ImageLink {
    fn manifest_v2() -> PluginManifestV2 {
        ImageLink::manifest_v2()
    }

    fn enable_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        Ok(())
    }

    fn disable_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
    }

    fn on_outgoing_message_v2(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        self.rewrite_json_message(payload_json, true, Some(DISCORD_MAX_CHARS), None)
    }

    fn on_edit_message_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, content: &str) -> Verdict {
        if !self.enabled || content.len() > MAX_PAYLOAD_BYTES {
            return Verdict::Pass;
        }
        preserve_image_links_if_sole(content, Some(DISCORD_MAX_CHARS), None)
            .map_or(Verdict::Pass, Verdict::Modified)
    }

    fn on_incoming_message_v2(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        self.rewrite_json_message(payload_json, false, None, Some(MAX_INCOMING_CONTENT_BYTES))
    }
}

#[cfg(test)]
mod tests;
