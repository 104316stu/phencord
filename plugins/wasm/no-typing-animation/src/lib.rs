//! `noTypingAnimation` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    ClientUiPolicyPatch, Cx, CxV2, NoSettings, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2,
};

pub const NO_TYPING_ANIMATION_CSS: &str = "/* Phencord: NoTypingAnimation */\n\
[class*=\"typingDots\"] *,\n\
[class*=\"pulsingEllipsis\"] *,\n\
[class*=\"ellipsis_\"] *,\n\
[class*=\"dots_\"] circle,\n\
[class*=\"spinnerItem\"] {\n\
  animation: none !important;\n\
  transition: none !important;\n\
  transform: none !important;\n\
}\n";

/// Disables the CPU-intensive typing dots animation.
#[phencord_sdk::plugin_v2(
    id = "noTypingAnimation",
    name = "NoTypingAnimation",
    description = "Disables the CPU-intensive typing dots animation",
    authors = ["aerosstube"],
    tags = ["Appearance"],
    needs = [DynamicTheme],
    needs_v2 = [ClientUiPolicy],
)]
#[derive(Default)]
pub struct NoTypingAnimationPlugin {
    active: bool,
}

impl NoTypingAnimationPlugin {
    pub fn is_typing_animation_disabled(&self) -> bool {
        self.active
    }

    pub fn dynamic_css(&self) -> &'static str {
        NO_TYPING_ANIMATION_CSS
    }
}

impl Plugin for NoTypingAnimationPlugin {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        NoTypingAnimationPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for NoTypingAnimationPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        NoTypingAnimationPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.system()
            .set_client_ui_policy(&ClientUiPolicyPatch::TypingAnimationDisabled(true))?;
        if let Err(err) = cx.ui().set_css(NO_TYPING_ANIMATION_CSS) {
            let _ = cx
                .system()
                .set_client_ui_policy(&ClientUiPolicyPatch::TypingAnimationDisabled(false));
            return Err(err.into());
        }
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::TypingAnimationDisabled(false));
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }
}

#[cfg(test)]
mod tests;
