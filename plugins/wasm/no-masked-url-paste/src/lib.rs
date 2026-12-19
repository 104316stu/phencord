//! `noMaskedUrlPaste` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

#[cfg(test)]
mod tests;

use phencord_sdk::{
    ClientUiPolicyPatch, Cx, CxV2, NoSettings, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2,
};

/// Prevents pasting a URL while text is selected from creating a masked markdown link.
#[phencord_sdk::plugin_v2(
    id = "noMaskedUrlPaste",
    name = "NoMaskedUrlPaste",
    description = "Pasting a link while having text selected will not paste as masked URL",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    needs_v2 = [ClientUiPolicy],
)]
#[derive(Default)]
pub struct NoMaskedUrlPastePlugin {
    active: bool,
}

impl NoMaskedUrlPastePlugin {
    /// Returns whether this plugin instance is currently active.
    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl Plugin for NoMaskedUrlPastePlugin {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        NoMaskedUrlPastePlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for NoMaskedUrlPastePlugin {
    fn manifest_v2() -> PluginManifestV2 {
        NoMaskedUrlPastePlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.system()
            .set_client_ui_policy(&ClientUiPolicyPatch::NoMaskedUrlPaste(true))?;
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::NoMaskedUrlPaste(false));
    }
}
