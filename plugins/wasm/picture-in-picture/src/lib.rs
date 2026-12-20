//! `pictureInPicture` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue,
    Settings,
};

/// `POLICY_PICTURE_IN_PICTURE` bit matching `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_PICTURE_IN_PICTURE: u32 = 1 << 2;

/// Declarative settings matching the `pictureInPicture` catalog entry 1-to-1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct PictureInPictureSettings {
    #[setting(
        key = "loop",
        label = "Loop",
        description = "Whether to make the PiP video loop or not",
        default = true
    )]
    pub loop_video: bool,
}

/// Builds non-destructive CSS reflecting the PiP loop preference.
pub fn build_css(loop_video: bool) -> &'static str {
    if loop_video {
        "/* Phencord: PictureInPicture */\n:root { --phencord-pip-loop: 1; }\n"
    } else {
        "/* Phencord: PictureInPicture */\n:root { --phencord-pip-loop: 0; }\n"
    }
}

/// Unlocks Discord Phoenix's native floating chat video PiP card.
#[phencord_sdk::plugin_v2(
    id = "pictureInPicture",
    name = "PictureInPicture",
    description = "Adds picture in picture to videos (next to the Download button)",
    authors = ["aerosstube"],
    tags = ["Media", "Utility"],
    default_enabled = false,
    requires_restart = true,
    needs = [DynamicTheme],
    needs_v2 = [ClientPolicy],
)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PictureInPicturePlugin {
    active: bool,
    loop_video: bool,
}

impl PictureInPicturePlugin {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn loop_video(&self) -> bool {
        self.loop_video
    }
}

impl Plugin for PictureInPicturePlugin {
    type Settings = PictureInPictureSettings;

    fn manifest() -> PluginManifest {
        PictureInPicturePlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for PictureInPicturePlugin {
    fn manifest_v2() -> PluginManifestV2 {
        PictureInPicturePlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let loop_video = cx.settings().loop_video;
        cx.policy()
            .set_client_ui_policy(POLICY_PICTURE_IN_PICTURE, None, None)?;
        if let Err(err) = cx.ui().set_css(build_css(loop_video)) {
            let _ = cx.policy().set_client_ui_policy(0, None, None);
            return Err(err.into());
        }
        self.loop_video = loop_video;
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        let _ = cx.policy().set_client_ui_policy(0, None, None);
        let _ = cx.ui().clear_css();
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        value: &SettingValue,
    ) {
        if !self.active || key != "loop" {
            return;
        }
        let next = match value {
            SettingValue::Bool(v) => *v,
            _ => {
                cx.reload_settings();
                cx.settings().loop_video
            }
        };
        if cx.ui().set_css(build_css(next)).is_ok() {
            self.loop_video = next;
        }
    }
}

#[cfg(test)]
mod tests;
