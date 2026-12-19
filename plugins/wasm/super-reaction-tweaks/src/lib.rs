//! `superReactionTweaks` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    ClientUiPolicyPatch, Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, SettingValue, Settings, SuperReactionConfig,
};

const MAX_PLAYING_LIMIT: u32 = 100;

/// Typed settings matching native `superReactionTweaks`.
#[derive(Clone, Debug, PartialEq, Settings)]
pub struct SuperReactionTweaksSettings {
    #[setting(
        key = "superReactByDefault",
        label = "Super React By Default",
        description = "Reaction picker will default to Super Reactions",
        default = true
    )]
    pub super_react_by_default: bool,
    #[setting(
        key = "unlimitedSuperReactionPlaying",
        label = "Unlimited Super Reaction Playing",
        description = "Remove the limit on Super Reactions playing at once",
        default = false
    )]
    pub unlimited_super_reaction_playing: bool,
    #[setting(
        key = "superReactionPlayingLimit",
        label = "Super Reaction Playing Limit",
        description = "Max Super Reactions to play at once. 0 to disable playing Super Reactions",
        default = 20,
        min = 0,
        max = 100,
        step = 1
    )]
    pub super_reaction_playing_limit: u32,
}

/// Computes the count value returned to Discord's `start_burst` (`<= 4` allows, `> 4` blocks).
pub fn effective_burst_playing_count(
    actual_playing: usize,
    cfg: Option<&SuperReactionConfig>,
) -> usize {
    let Some(cfg) = cfg else {
        return actual_playing;
    };
    if cfg.unlimited_super_reaction_playing {
        return 0;
    }
    if cfg.super_reaction_playing_limit == 0
        || actual_playing >= cfg.super_reaction_playing_limit as usize
    {
        usize::MAX
    } else {
        0
    }
}

fn to_policy_config(settings: &SuperReactionTweaksSettings) -> SuperReactionConfig {
    SuperReactionConfig {
        disable_super_reaction_by_default: !settings.super_react_by_default,
        unlimited_super_reaction_playing: settings.unlimited_super_reaction_playing,
        super_reaction_playing_limit: settings.super_reaction_playing_limit.min(MAX_PLAYING_LIMIT),
    }
}

/// Customizes the limit of Super Reactions playing at once and default picker mode.
#[phencord_sdk::plugin_v2(
    id = "superReactionTweaks",
    name = "SuperReactionTweaks",
    description = "Customize the limit of Super Reactions playing at once, and super react by default",
    authors = ["aerosstube"],
    tags = ["Reactions", "Emotes"],
    needs_v2 = [ClientUiPolicy],
)]
#[derive(Default)]
pub struct SuperReactionTweaksPlugin {
    active_policy: Option<SuperReactionConfig>,
}

impl SuperReactionTweaksPlugin {
    pub fn active_policy(&self) -> Option<&SuperReactionConfig> {
        self.active_policy.as_ref()
    }
}

impl Plugin for SuperReactionTweaksPlugin {
    type Settings = SuperReactionTweaksSettings;

    fn manifest() -> PluginManifest {
        SuperReactionTweaksPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for SuperReactionTweaksPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        SuperReactionTweaksPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let cfg = to_policy_config(cx.settings());
        cx.system()
            .set_client_ui_policy(&ClientUiPolicyPatch::SuperReactionPolicy(Some(cfg.clone())))?;
        self.active_policy = Some(cfg);
        Ok(())
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        let cfg = to_policy_config(cx.settings());
        if cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::SuperReactionPolicy(Some(cfg.clone())))
            .is_ok()
        {
            self.active_policy = Some(cfg);
        }
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active_policy = None;
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::SuperReactionPolicy(None));
    }
}

#[cfg(test)]
mod tests;
