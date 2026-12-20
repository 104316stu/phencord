//! WASM `@0.2.0` port of `DontRoundMyTimestamps` (`dontRoundMyTimestamps`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
pub mod relative;

use cache::{MessagePayload, ReadyPayload, TimestampCache};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, UiTarget, UiTextOp, UiTextSnapshot,
};
pub use relative::{
    decode_snowflake_ms, decode_snowflake_u64_ms, extract_timestamp_entity_id,
    floor_relative_delta, floor_relative_text, format_relative_floored, RelativeDuration,
    RelativeUnit, DISCORD_EPOCH_MS,
};

const DYNAMIC_CSS: &str = "\
:root { --phencord-dont-round-timestamps: 1; }\n\
time[data-phencord-floored=\"true\"] { font-variant-numeric: tabular-nums; }\n";

/// Text scopes registered with `UiTapText`.
/// Empty on ABI v0.2 because `UiTextOp` only supports color updates; avoids per-frame
/// no-op Pulley64 fan-out until `UiTextOp::SetText` / native floor hook lands.
pub fn timestamp_text_scopes() -> Vec<UiTarget> {
    Vec::new()
}

#[phencord_sdk::plugin_v2(
    id = "dontRoundMyTimestamps",
    name = "DontRoundMyTimestamps",
    description = "Always rounds relative timestamps down, so 7.6y becomes 7y instead of 8y",
    authors = ["aerosstube"],
    tags = ["Appearance", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, DynamicTheme],
    needs_v2 = [UiTapText],
    gateway_events = ["READY", "MESSAGE_CREATE", "MESSAGE_UPDATE"],
    hooks = [GatewayEvent, UiText],
)]
#[derive(Debug, Default)]
pub struct DontRoundMyTimestamps {
    enabled: bool,
    cache: TimestampCache,
    last_floored: Option<String>,
}

impl DontRoundMyTimestamps {
    pub fn cached_len(&self) -> usize {
        self.cache.len()
    }

    pub fn last_floored_text(&self) -> Option<&str> {
        self.last_floored.as_deref()
    }

    pub fn resolve_entity_ms(&self, entity_id: u64) -> Option<u64> {
        self.cache.resolve_ms(entity_id)
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui().set_css(DYNAMIC_CSS)?;
        cx.ui_tap().set_ui_text_scopes(&timestamp_text_scopes())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        self.enabled = false;
        self.cache.clear();
        self.last_floored = None;
        let _ = cx.ui_tap().set_ui_text_scopes(&[]);
        let _ = cx.ui().clear_css();
    }
}

impl Plugin for DontRoundMyTimestamps {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        DontRoundMyTimestamps::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for DontRoundMyTimestamps {
    fn manifest_v2() -> PluginManifestV2 {
        DontRoundMyTimestamps::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
                    self.cache.ingest_ready(&ready);
                }
            }
            "MESSAGE_CREATE" | "MESSAGE_UPDATE" => {
                if let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) {
                    self.cache.ingest_message(&msg);
                }
            }
            _ => {}
        }
    }

    fn on_ui_text(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        snap: &UiTextSnapshot,
    ) -> Vec<UiTextOp> {
        if !self.enabled {
            return Vec::new();
        }
        let Some(entity_id) = extract_timestamp_entity_id(&snap.id_path) else {
            return Vec::new();
        };
        let Some(target_ms) = self.cache.resolve_ms(entity_id) else {
            return Vec::new();
        };
        let Ok(now_ms) = cx.time().unix_ms() else {
            return Vec::new();
        };
        // ABI v2 `UiTextOp` only supports color updates; record the floored string without tinting.
        if let Some(floored) = floor_relative_text(&snap.text, target_ms, now_ms) {
            self.last_floored = Some(floored);
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests;
