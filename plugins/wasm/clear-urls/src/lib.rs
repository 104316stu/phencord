//! WASM port of `ClearURLs` (`clearURLs`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod rules;
mod url_text;

use phencord_sdk::{Cx, NoSettings, Plugin, PluginError, PluginManifest, Verdict};
pub use rules::clean_url;
use url_text::{mutate_json_content, rewrite_urls_in_text};

#[phencord_sdk::plugin(
    id = "clearURLs",
    name = "ClearURLs",
    description = "Automatically removes tracking elements from URLs you send",
    authors = ["aerosstube"],
    tags = ["Privacy", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, EditMessage],
)]
#[derive(Debug, Default)]
pub struct ClearUrls {
    enabled: bool,
}

impl Plugin for ClearUrls {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ClearUrls::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
    }

    fn on_outgoing_message(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled || !payload_json.contains("://") {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<serde_json::Value>(payload_json) else {
            return Verdict::Pass;
        };
        if mutate_json_content(&mut msg, |text| rewrite_urls_in_text(text, clean_url)) {
            serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
        } else {
            Verdict::Pass
        }
    }

    fn on_edit_message(&mut self, _cx: &mut Cx<'_, Self::Settings>, content: &str) -> Verdict {
        if !self.enabled || !content.contains("://") {
            return Verdict::Pass;
        }
        match rewrite_urls_in_text(content, clean_url) {
            Some(updated) => Verdict::Modified(updated),
            None => Verdict::Pass,
        }
    }
}

#[cfg(test)]
mod tests;
