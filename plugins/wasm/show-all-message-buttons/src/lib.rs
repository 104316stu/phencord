//! `showAllMessageButtons` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

#[cfg(test)]
mod tests;

use phencord_sdk::{
    ClientUiPolicyPatch, Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, ShowAllButtonsConfig,
};

/// Live hover-bar state matching native `ui_rendering_b::buttons_and_connections`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HoverBarState {
    pub enabled: bool,
    pub no_reactions: bool,
}

/// Settings schema for `showAllMessageButtons`.
#[derive(Clone, Debug, Default, PartialEq, Eq, phencord_sdk::Settings)]
pub struct ShowAllMessageButtonsSettings {
    #[setting(
        key = "noReactions",
        label = "Hide Quick Reactions",
        description = "Hide the quick reaction buttons in the expanded message actions bar",
        default = false,
    )]
    pub no_reactions: bool,
}

/// Always shows all message action buttons regardless of whether Shift is held.
#[phencord_sdk::plugin_v2(
    id = "showAllMessageButtons",
    name = "ShowAllMessageButtons",
    description = "Always show all message buttons no matter if you are holding the shift key or not.",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    needs_v2 = [ClientUiPolicy],
)]
#[derive(Default)]
pub struct ShowAllMessageButtonsPlugin {
    state: HoverBarState,
}

impl ShowAllMessageButtonsPlugin {
    /// Returns the plugin's current hover-bar state (`enabled` and `no_reactions`).
    pub fn show_all_buttons_config(&self) -> HoverBarState {
        self.state
    }

    fn policy_patch(no_reactions: bool) -> ClientUiPolicyPatch {
        ClientUiPolicyPatch::ShowAllMessageButtons(Some(ShowAllButtonsConfig {
            no_delete_safety: false,
            hide_reactions: no_reactions,
        }))
    }
}

impl Plugin for ShowAllMessageButtonsPlugin {
    type Settings = ShowAllMessageButtonsSettings;

    fn manifest() -> PluginManifest {
        ShowAllMessageButtonsPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ShowAllMessageButtonsPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        ShowAllMessageButtonsPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let no_reactions = cx.settings().no_reactions;
        cx.system()
            .set_client_ui_policy(&Self::policy_patch(no_reactions))?;
        self.state = HoverBarState {
            enabled: true,
            no_reactions,
        };
        Ok(())
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        value: &SettingValue,
    ) {
        if key != "noReactions" {
            return;
        }
        let no_reactions = match value {
            SettingValue::Bool(v) => *v,
            _ => cx.settings().no_reactions,
        };
        self.state = HoverBarState {
            enabled: true,
            no_reactions,
        };
        let _ = cx
            .system()
            .set_client_ui_policy(&Self::policy_patch(no_reactions));
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.state = HoverBarState::default();
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::ShowAllMessageButtons(None));
    }
}
