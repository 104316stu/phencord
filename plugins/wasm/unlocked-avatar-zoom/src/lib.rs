//! `unlockedAvatarZoom` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue,
    Settings,
};

/// `POLICY_UNLOCKED_AVATAR_ZOOM` bit matching `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_UNLOCKED_AVATAR_ZOOM: u32 = 1 << 5;
pub const MIN_ZOOM_X100: u32 = 100;
pub const MAX_ZOOM_X100: u32 = 1600;
pub const DEFAULT_ZOOM_MULTIPLIER: f64 = 4.0;

/// Declarative settings matching the `unlockedAvatarZoom` catalog entry 1-to-1.
#[derive(Clone, Copy, Debug, PartialEq, Settings)]
pub struct UnlockedAvatarZoomSettings {
    #[setting(
        key = "zoomMultiplier",
        label = "Zoom Multiplier",
        description = "Zoom multiplier",
        default = 4.0,
        min = 1.0,
        max = 16.0,
        step = 0.5,
        unit = "x"
    )]
    pub zoom_multiplier: f64,
}

impl Default for UnlockedAvatarZoomSettings {
    fn default() -> Self {
        Self {
            zoom_multiplier: DEFAULT_ZOOM_MULTIPLIER,
        }
    }
}

/// Converts a zoom multiplier into a clamped integer `zoom_x100` in `100..=1600`.
pub fn zoom_multiplier_to_x100(zoom: f64) -> u32 {
    if !zoom.is_finite() {
        return if zoom.is_sign_positive() && zoom.is_infinite() {
            MAX_ZOOM_X100
        } else {
            MIN_ZOOM_X100
        };
    }
    let scaled = (zoom * 100.0).round();
    if scaled <= MIN_ZOOM_X100 as f64 {
        MIN_ZOOM_X100
    } else if scaled >= MAX_ZOOM_X100 as f64 {
        MAX_ZOOM_X100
    } else {
        scaled as u32
    }
}

/// Raises the avatar crop tool's maximum zoom via `POLICY_UNLOCKED_AVATAR_ZOOM`.
#[phencord_sdk::plugin_v2(
    id = "unlockedAvatarZoom",
    name = "UnlockedAvatarZoom",
    description = "Allows you to zoom in further in the image crop tool when changing your avatar",
    authors = ["aerosstube"],
    tags = ["Media", "Utility"],
    default_enabled = false,
    requires_restart = true,
    needs = [],
    needs_v2 = [ClientPolicy],
)]
#[derive(Clone, Copy, Debug, Default)]
pub struct UnlockedAvatarZoomPlugin {
    active: bool,
    zoom_x100: u32,
}

impl UnlockedAvatarZoomPlugin {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn current_zoom_x100(&self) -> u32 {
        self.zoom_x100
    }
}

impl Plugin for UnlockedAvatarZoomPlugin {
    type Settings = UnlockedAvatarZoomSettings;

    fn manifest() -> PluginManifest {
        UnlockedAvatarZoomPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for UnlockedAvatarZoomPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        UnlockedAvatarZoomPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let zoom_x100 = zoom_multiplier_to_x100(cx.settings().zoom_multiplier);
        cx.policy()
            .set_client_ui_policy(POLICY_UNLOCKED_AVATAR_ZOOM, Some(zoom_x100), None)?;
        self.zoom_x100 = zoom_x100;
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        self.zoom_x100 = MIN_ZOOM_X100;
        let _ = cx.policy().set_client_ui_policy(0, None, None);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        value: &SettingValue,
    ) {
        if !self.active || key != "zoomMultiplier" {
            return;
        }
        let raw = match value {
            SettingValue::Number(v) => *v,
            _ => {
                cx.reload_settings();
                cx.settings().zoom_multiplier
            }
        };
        let zoom_x100 = zoom_multiplier_to_x100(raw);
        if cx
            .policy()
            .set_client_ui_policy(POLICY_UNLOCKED_AVATAR_ZOOM, Some(zoom_x100), None)
            .is_ok()
        {
            self.zoom_x100 = zoom_x100;
        }
    }
}

#[cfg(test)]
mod tests;
