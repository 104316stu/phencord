//! `stickerPaste` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod helpers;

use phencord_sdk::{
    Cx, CxV2, NoSettings, PickerSendEvent, PickerVerdict, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2, Verdict,
};
use serde_json::Value;

pub use helpers::format_sticker_marker;
use helpers::rewrite_sticker_markers;

/// Inserts picked stickers into the composer instead of sending immediately.
#[phencord_sdk::plugin_v2(
    id = "stickerPaste",
    name = "StickerPaste",
    description = "Makes picking a sticker in the sticker picker insert it into the chatbox instead of instantly sending",
    authors = ["aerosstube"],
    tags = ["Emotes", "Chat"],
    needs = [OutgoingMessage],
    needs_v2 = [PickerSend],
    hooks = [PickerSend, OutgoingMessage],
)]
#[derive(Default)]
pub struct StickerPastePlugin {
    active: bool,
}

impl StickerPastePlugin {
    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl Plugin for StickerPastePlugin {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        StickerPastePlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_outgoing_message(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !payload_json.contains("sticker") {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(raw) = msg.get("content").and_then(Value::as_str) else {
            return Verdict::Pass;
        };
        let Some((new_content, extracted_ids)) = rewrite_sticker_markers(raw) else {
            return Verdict::Pass;
        };
        let Some(obj) = msg.as_object_mut() else {
            return Verdict::Pass;
        };
        obj.insert("content".to_owned(), Value::String(new_content));
        let sticker_arr = obj
            .entry("sticker_ids".to_owned())
            .or_insert_with(|| Value::Array(Vec::new()));
        if !sticker_arr.is_array() {
            *sticker_arr = Value::Array(Vec::new());
        }
        if let Some(arr) = sticker_arr.as_array_mut() {
            for id in extracted_ids {
                if arr.len() < 3 && !arr.iter().any(|v| v.as_str() == Some(id.as_str())) {
                    arr.push(Value::String(id));
                }
            }
        }
        serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
    }
}

impl PluginV2 for StickerPastePlugin {
    fn manifest_v2() -> PluginManifestV2 {
        StickerPastePlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.composer().set_picker_send_policy(false, true)?;
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        let _ = cx.composer().set_picker_send_policy(false, false);
    }

    fn on_picker_send(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        ev: &PickerSendEvent,
    ) -> PickerVerdict {
        match ev {
            PickerSendEvent::StickerId(id) => {
                format_sticker_marker(id).map_or(PickerVerdict::Pass, PickerVerdict::InsertIntoComposer)
            }
            PickerSendEvent::GifUrl(_) => PickerVerdict::Pass,
        }
    }
}

#[cfg(test)]
mod tests;
