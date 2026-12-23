//! `showHiddenChannels` ABI v2 WASM Component plugin for Phencord.
//!
//! The plugin only passes its filter on. The host keeps the hidden channels in
//! the list, see `phencord_host::plugin_bus::hidden_channels`.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
};

/// `showHiddenChannels` policy bits matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_SHOW_HIDDEN_CHANNELS: u32 = 1 << 26;
pub const POLICY_SHOW_HIDDEN_VOICE: u32 = 1 << 27;
pub const POLICY_SHOW_HIDDEN_VOICE_IN_USE: u32 = 1 << 28;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ShowHiddenChannelsSettings {
   #[setting(
        key = "channelFilter",
        label = "Channel Filter",
        description = "Which hidden channels to show. Other hidden channels only show their name and topic if Discord didn't hide them, but in voice channels you can still see who's connected.",
        default = "0",
        options = [
            ("All hidden channels", "0"),
            ("Only voice and stage channels", "1"),
            ("Only voice and stage channels with users connected", "2")
        ],
        requires_restart = false
    )]
   pub channel_filter: String,
}

impl Default for ShowHiddenChannelsSettings {
   fn default() -> Self {
      Self {
         channel_filter: "0".to_owned(),
      }
   }
}

/// The client UI policy bits for a `channelFilter` value.
pub fn policy_bits(channel_filter: &str) -> u32 {
   match channel_filter {
      "1" => POLICY_SHOW_HIDDEN_VOICE,
      "2" => POLICY_SHOW_HIDDEN_VOICE_IN_USE,
      _ => POLICY_SHOW_HIDDEN_CHANNELS,
   }
}

#[phencord_sdk::plugin_v2(
    id = "showHiddenChannels",
    name = "ShowHiddenChannels",
    description = "Shows hidden channels. Discord heavily limited this functionality. More info in the plugin settings.",
    authors = ["aerosstube"],
    tags = ["Servers", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct ShowHiddenChannels {
   enabled: bool,
}

impl Plugin for ShowHiddenChannels {
   type Settings = ShowHiddenChannelsSettings;

   fn manifest() -> PluginManifest {
      ShowHiddenChannels::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ShowHiddenChannels {
   fn manifest_v2() -> PluginManifestV2 {
      ShowHiddenChannels::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      let bits = policy_bits(&cx.settings().channel_filter);
      cx.policy().set_client_ui_policy(bits, None, None)?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      value: &SettingValue,
   ) {
      if !self.enabled || key != "channelFilter" {
         return;
      }
      let bits = match value {
         SettingValue::String(v) => policy_bits(v),
         _ => {
            cx.reload_settings();
            policy_bits(&cx.settings().channel_filter)
         },
      };
      let _ = cx.policy().set_client_ui_policy(bits, None, None);
   }
}

#[cfg(test)] mod tests;
