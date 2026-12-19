//! WASM port of `CustomCommands` (`customCommands`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod tags;

use std::collections::BTreeMap;

use phencord_sdk::{Cx, Plugin, PluginError, PluginManifest, SettingValue, Verdict};
use serde_json::Value;
pub use tags::{expand_custom_command, CustomCommandsSettings, MAX_CUSTOM_CMD_OUTPUT_BYTES};
use tags::{merge_tags, parse_tags_from_str};

const STORE_TAGS_KEY: &str = "tags";
const DYNAMIC_CSS: &str =
    ".vc-custom-commands-tag-list { display: flex; flex-direction: column; gap: 8px; }\n\
     .vc-custom-commands-row { display: flex; align-items: center; gap: 8px; }\n";

#[phencord_sdk::plugin(
    id = "customCommands",
    name = "CustomCommands",
    description = "Allows you to create custom slash commands / tags",
    authors = ["aerosstube"],
    tags = ["Commands", "Customisation", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, EditMessage, DynamicTheme, LocalStore],
)]
#[derive(Debug, Default)]
pub struct CustomCommands {
    enabled: bool,
    stored_tags: BTreeMap<String, String>,
    effective_tags: BTreeMap<String, String>,
}

impl Plugin for CustomCommands {
    type Settings = CustomCommandsSettings;

    fn manifest() -> PluginManifest {
        CustomCommands::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        let mut stored = BTreeMap::new();
        if let Ok(Some(raw)) = cx.store().get(STORE_TAGS_KEY) {
            parse_tags_from_str(&raw, &mut stored);
        }
        self.effective_tags = merge_tags(&stored, cx.settings());
        self.stored_tags = stored;
        self.enabled = true;
        let _ = cx.ui().set_css(DYNAMIC_CSS);
        Ok(())
    }

    fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        self.stored_tags.clear();
        self.effective_tags.clear();
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn on_setting_changed(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        if matches!(key, "tagsList" | "tagComponent") {
            self.effective_tags = merge_tags(&self.stored_tags, cx.settings());
        }
    }

    fn on_outgoing_message(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled
            || (!payload_json.contains('/')
                && !payload_json.contains('!')
                && !payload_json.contains("\\u002f")
                && !payload_json.contains("\\u002F")
                && !payload_json.contains("\\u0021"))
        {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(raw) = msg.get("content").and_then(Value::as_str) else {
            return Verdict::Pass;
        };
        let trimmed = raw.trim_start();
        if !trimmed.starts_with('/') && !trimmed.starts_with('!') {
            return Verdict::Pass;
        }
        let Some(updated) = expand_custom_command(raw, &self.effective_tags) else {
            return Verdict::Pass;
        };
        if updated == raw {
            return Verdict::Pass;
        }
        let Some(obj) = msg.as_object_mut() else {
            return Verdict::Pass;
        };
        obj.insert("content".to_owned(), Value::String(updated));
        serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
    }

    fn on_edit_message(&mut self, _cx: &mut Cx<'_, Self::Settings>, content: &str) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let trimmed = content.trim_start();
        if !trimmed.starts_with('/') && !trimmed.starts_with('!') {
            return Verdict::Pass;
        }
        let Some(expanded) = expand_custom_command(content, &self.effective_tags) else {
            return Verdict::Pass;
        };
        if expanded != content {
            Verdict::Modified(expanded)
        } else {
            Verdict::Pass
        }
    }
}

#[cfg(test)]
mod tests;
