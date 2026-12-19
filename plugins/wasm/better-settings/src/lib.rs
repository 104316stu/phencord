//! `betterSettings` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    ClientUiPolicyPatch, Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, SettingValue, Settings,
};

/// Typed settings matching native `betterSettings`.
#[derive(Clone, Debug, PartialEq, Settings)]
pub struct BetterSettingsConfig {
    #[setting(
        key = "disableFade",
        label = "Disable Fade",
        description = "Disable floating overlay and modal crossfade animations",
        default = true
    )]
    pub disable_fade: bool,
}

/// Disables floating overlay and modal fade animations when opening settings and popouts.
#[phencord_sdk::plugin_v2(
    id = "betterSettings",
    name = "BetterSettings",
    description = "Disables floating overlay and modal fade animations when opening settings and popouts",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    needs_v2 = [ClientUiPolicy],
)]
#[derive(Default)]
pub struct BetterSettingsPlugin {
    fade_disabled: bool,
}

impl BetterSettingsPlugin {
    pub fn is_fade_disabled(&self) -> bool {
        self.fade_disabled
    }
}

impl Plugin for BetterSettingsPlugin {
    type Settings = BetterSettingsConfig;

    fn manifest() -> PluginManifest {
        BetterSettingsPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for BetterSettingsPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        BetterSettingsPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let disabled = cx.settings().disable_fade;
        cx.system()
            .set_client_ui_policy(&ClientUiPolicyPatch::MotionFadeDisabled(disabled))?;
        self.fade_disabled = disabled;
        Ok(())
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        let disabled = cx.settings().disable_fade;
        if cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::MotionFadeDisabled(disabled))
            .is_ok()
        {
            self.fade_disabled = disabled;
        }
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.fade_disabled = false;
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::MotionFadeDisabled(false));
    }
}

#[cfg(test)]
mod tests;
