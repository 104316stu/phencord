//! WASM `@0.2.0` port of `GifProviderSwitcher` (`gifProviderSwitcher`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod json_content;
mod rewrite;

use json_content::rewrite_json_content;
use phencord_sdk::{
    Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue,
    Settings, Verdict,
};
pub use rewrite::{
    rewrite_gif_links_in_text, rewrite_gif_search_url, GifProvider, DISCORD_MAX_CONTENT_CHARS,
};
use serde::Serialize;

pub const STORE_KEY_PROVIDER: &str = "provider";
pub const PANEL_ID: &str = "gifProviderSwitcher";

/// Catalog settings for `GifProviderSwitcher` (1-to-1 with `plugins/catalog/entries_b.rs`).
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct GifProviderSwitcherSettings {
    #[setting(
        key = "provider",
        label = "Provider",
        description = "The provider to use. You can also change this directly in the GIF picker",
        default = "tenor",
        options = [
            ("Tenor", "tenor"),
            ("Giphy", "giphy"),
            ("Klipy", "klipy"),
        ],
        requires_restart = false
    )]
    pub provider: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProviderPanelSnapshot {
    provider: &'static str,
    active: bool,
}

fn provider_css(provider: GifProvider) -> String {
    format!(
        ":root {{ --phencord-gif-provider: \"{}\"; }}\n",
        provider.as_str()
    )
}

#[phencord_sdk::plugin_v2(
    id = "gifProviderSwitcher",
    name = "GifProviderSwitcher",
    description = "Allows you to use Tenor or Giphy GIF search instead of Klipy",
    authors = ["aerosstube"],
    tags = ["Media", "Chat", "Emotes"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, IncomingMessage, DynamicTheme, LocalStore],
    needs_v2 = [SettingsPanelSnapshot],
    hooks = [OutgoingMessage, IncomingMessage],
)]
#[derive(Debug, Default)]
pub struct GifProviderSwitcher {
    enabled: bool,
    provider: Option<GifProvider>,
}

impl GifProviderSwitcher {
    pub fn active_provider(&self) -> GifProvider {
        self.provider.unwrap_or(GifProvider::Tenor)
    }

    fn apply_provider(&mut self, cx: &mut CxV2<'_, GifProviderSwitcherSettings>, provider: GifProvider) {
        self.provider = Some(provider);
        let _ = cx.store().set(STORE_KEY_PROVIDER, provider.as_str());
        let _ = cx.ui().set_css(&provider_css(provider));
        if let Ok(json) = serde_json::to_string(&ProviderPanelSnapshot {
            provider: provider.as_str(),
            active: self.enabled,
        }) {
            let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &json);
        }
    }

    fn rewrite_message(&self, payload_json: &str) -> Verdict {
        if !self.enabled || !payload_json.contains("://") {
            return Verdict::Pass;
        }
        let target = self.active_provider();
        match rewrite_json_content(payload_json, |text| rewrite_gif_links_in_text(text, target)) {
            Some(updated) => Verdict::Modified(updated),
            None => Verdict::Pass,
        }
    }
}

impl Plugin for GifProviderSwitcher {
    type Settings = GifProviderSwitcherSettings;

    fn manifest() -> PluginManifest {
        GifProviderSwitcher::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for GifProviderSwitcher {
    fn manifest_v2() -> PluginManifestV2 {
        GifProviderSwitcher::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        let provider = GifProvider::parse(&cx.settings().provider);
        self.apply_provider(cx, provider);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let _ = cx.ui().clear_css();
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled || key != STORE_KEY_PROVIDER {
            return;
        }
        let provider = GifProvider::parse(&cx.settings().provider);
        self.apply_provider(cx, provider);
    }

    fn on_outgoing_message_v2(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        self.rewrite_message(payload_json)
    }

    fn on_incoming_message_v2(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        self.rewrite_message(payload_json)
    }
}

#[cfg(test)]
mod tests;
