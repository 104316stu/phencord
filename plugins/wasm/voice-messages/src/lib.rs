//! `voiceMessages` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue,
    Settings,
};

/// `POLICY_VOICE_MESSAGES` bit matching `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_VOICE_MESSAGES: u32 = 1 << 3;

/// Declarative settings matching the `voiceMessages` catalog entry 1-to-1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct VoiceMessagesSettings {
    #[setting(
        key = "noiseSuppression",
        label = "Noise Suppression",
        description = "Noise Suppression",
        default = true
    )]
    pub noise_suppression: bool,
    #[setting(
        key = "echoCancellation",
        label = "Echo Cancellation",
        description = "Echo Cancellation",
        default = true
    )]
    pub echo_cancellation: bool,
}

impl Default for VoiceMessagesSettings {
    fn default() -> Self {
        Self {
            noise_suppression: true,
            echo_cancellation: true,
        }
    }
}

/// Builds non-destructive CSS exposing the configured recording constraints.
pub fn build_css(settings: VoiceMessagesSettings) -> String {
    let ns = u8::from(settings.noise_suppression);
    let ec = u8::from(settings.echo_cancellation);
    format!(
        "/* Phencord: VoiceMessages */\n\
         :root {{\n\
           --phencord-voice-noise-suppression: {ns};\n\
           --phencord-voice-echo-cancellation: {ec};\n\
         }}\n"
    )
}

/// Unlocks Discord Phoenix's native `RecordingBar` / `record-voice-message` flow.
#[phencord_sdk::plugin_v2(
    id = "voiceMessages",
    name = "VoiceMessages",
    description = "Allows you to send voice messages like on mobile. To do so, right click the upload button and click Send Voice Message",
    authors = ["aerosstube"],
    tags = ["Voice"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme],
    needs_v2 = [ClientPolicy],
)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VoiceMessagesPlugin {
    active: bool,
    settings: VoiceMessagesSettings,
}

impl VoiceMessagesPlugin {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn current_settings(&self) -> VoiceMessagesSettings {
        self.settings
    }
}

impl Plugin for VoiceMessagesPlugin {
    type Settings = VoiceMessagesSettings;

    fn manifest() -> PluginManifest {
        VoiceMessagesPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for VoiceMessagesPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        VoiceMessagesPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let settings = *cx.settings();
        cx.policy()
            .set_client_ui_policy(POLICY_VOICE_MESSAGES, None, None)?;
        if let Err(err) = cx.ui().set_css(&build_css(settings)) {
            let _ = cx.policy().set_client_ui_policy(0, None, None);
            return Err(err.into());
        }
        self.settings = settings;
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
        if !self.active {
            return;
        }
        let mut next = self.settings;
        match key {
            "noiseSuppression" => {
                next.noise_suppression = match value {
                    SettingValue::Bool(v) => *v,
                    _ => {
                        cx.reload_settings();
                        cx.settings().noise_suppression
                    }
                };
            }
            "echoCancellation" => {
                next.echo_cancellation = match value {
                    SettingValue::Bool(v) => *v,
                    _ => {
                        cx.reload_settings();
                        cx.settings().echo_cancellation
                    }
                };
            }
            _ => return,
        }
        if cx.ui().set_css(&build_css(next)).is_ok() {
            self.settings = next;
        }
    }
}

#[cfg(test)]
mod tests;
