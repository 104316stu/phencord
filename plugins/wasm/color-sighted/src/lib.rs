//! WASM `@0.2.0` port of `ColorSighted` (`colorSighted`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
};

/// Wave 3 client UI policy bit for `ColorSighted` (`1 << 6`).
pub const POLICY_COLOR_SIGHTED: u32 = 1 << 6;

/// High-contrast semantic status color overrides restoring classic solid dots.
pub const COLOR_SIGHTED_CSS: &str = ":root {\n\
    --status-positive: #23a55a;\n\
    --status-positive-background: #23a55a;\n\
    --status-warning: #f0b232;\n\
    --status-warning-background: #f0b232;\n\
    --status-danger: #f23f43;\n\
    --status-danger-background: #f23f43;\n\
    --status-offline: #80848e;\n\
    --status-speaking: #23a55a;\n\
    --phencord-status-mask: none;\n\
}\n\
[data-status-mask] {\n\
    mask-image: none;\n\
    border-radius: 9999px;\n\
}\n";

#[phencord_sdk::plugin_v2(
    id = "colorSighted",
    name = "ColorSighted",
    description = "Removes the colorblind-friendly icons from statuses, just like 2015-2017 Discord",
    authors = ["aerosstube"],
    tags = ["Appearance", "Accessibility"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme],
    needs_v2 = [ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct ColorSighted {
    enabled: bool,
}

impl ColorSighted {
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
}

impl Plugin for ColorSighted {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ColorSighted::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ColorSighted {
    fn manifest_v2() -> PluginManifestV2 {
        ColorSighted::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.policy()
            .set_client_ui_policy(POLICY_COLOR_SIGHTED, None, None)?;
        if let Err(err) = cx.ui().set_css(COLOR_SIGHTED_CSS) {
            let _ = cx.policy().set_client_ui_policy(0, None, None);
            return Err(err.into());
        }
        self.enabled = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let _ = cx.ui().clear_css();
        let _ = cx.policy().set_client_ui_policy(0, None, None);
    }
}

#[cfg(test)]
mod tests;
