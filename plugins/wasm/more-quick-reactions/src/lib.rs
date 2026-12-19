//! `moreQuickReactions` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    ClientUiPolicyPatch, Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, SettingValue, Settings,
};

const MAX_QUICK_REACTION_COUNT: u32 = 42;

/// Typed settings matching native `moreQuickReactions`.
#[derive(Clone, Debug, PartialEq, Settings)]
pub struct MoreQuickReactionsSettings {
    #[setting(
        key = "reactionCount",
        label = "Reaction Count",
        description = "Number of reactions (0-42)",
        default = 5,
        min = 0,
        max = 42,
        step = 1
    )]
    pub reaction_count: u32,
}

/// Increases the number of reactions available in the Quick React hover menu.
#[phencord_sdk::plugin_v2(
    id = "moreQuickReactions",
    name = "MoreQuickReactions",
    description = "Increases the number of reactions available in the Quick React hover menu",
    authors = ["aerosstube"],
    tags = ["Emotes", "Reactions", "Customisation", "Shortcuts"],
    needs_v2 = [ClientUiPolicy],
)]
#[derive(Default)]
pub struct MoreQuickReactionsPlugin {
    active_count: Option<u32>,
}

impl MoreQuickReactionsPlugin {
    pub fn active_count(&self) -> Option<u32> {
        self.active_count
    }
}

impl Plugin for MoreQuickReactionsPlugin {
    type Settings = MoreQuickReactionsSettings;

    fn manifest() -> PluginManifest {
        MoreQuickReactionsPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for MoreQuickReactionsPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        MoreQuickReactionsPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let count = cx.settings().reaction_count.min(MAX_QUICK_REACTION_COUNT);
        cx.system()
            .set_client_ui_policy(&ClientUiPolicyPatch::QuickReactionCount(Some(count)))?;
        self.active_count = Some(count);
        Ok(())
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        let count = cx.settings().reaction_count.min(MAX_QUICK_REACTION_COUNT);
        if cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::QuickReactionCount(Some(count)))
            .is_ok()
        {
            self.active_count = Some(count);
        }
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active_count = None;
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::QuickReactionCount(None));
    }
}

#[cfg(test)]
mod tests;
