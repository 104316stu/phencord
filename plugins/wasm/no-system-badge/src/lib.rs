//! `noSystemBadge.discordDesktop` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
};

/// Disables the taskbar and system tray unread count badge.
#[phencord_sdk::plugin_v2(
    id = "noSystemBadge.discordDesktop",
    name = "NoSystemBadge",
    description = "Disables the taskbar and system tray unread count badge.",
    authors = ["aerosstube"],
    tags = ["Notifications", "Appearance"],
    needs_v2 = [SystemBadge],
)]
#[derive(Default)]
pub struct NoSystemBadgePlugin {
    active: bool,
}

impl NoSystemBadgePlugin {
    pub fn should_suppress_system_badge(&self) -> bool {
        self.active
    }

    /// Computes the effective taskbar/system tray unread badge count.
    pub fn effective_system_badge_count(&self, raw_unread: u32) -> u32 {
        if self.active {
            0
        } else {
            raw_unread
        }
    }
}

impl Plugin for NoSystemBadgePlugin {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        NoSystemBadgePlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for NoSystemBadgePlugin {
    fn manifest_v2() -> PluginManifestV2 {
        NoSystemBadgePlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.system().set_system_badge_suppressed(true)?;
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        let _ = cx.system().set_system_badge_suppressed(false);
    }
}

#[cfg(test)]
mod tests;
