//! `noServerEmojis` ABI v2 WASM Component plugin for Phencord.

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

/// `noServerEmojis` policy bits matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_NO_SERVER_EMOJIS: u32 = 1 << 23;
pub const POLICY_NO_SERVER_EMOJIS_CURRENT: u32 = 1 << 24;

/// Declarative settings matching the `noServerEmojis` catalog entry 1-to-1.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct NoServerEmojisSettings {
   #[setting(
      key = "shownEmojis",
      label = "Shown Emojis",
      description = "Which emoji the suggestions show while you type. The choice with the current server does not work right yet.",
      default = "onlyUnicode",
      options = [
         ("Standard emoji only", "onlyUnicode"),
         (
            "Standard emoji and those of the current server",
            "currentServer"
         ),
         (
            "All emoji, as Discord does it",
            "all"
         ),
      ],
      requires_restart = false
   )]
   pub shown_emojis: String,
}

impl Default for NoServerEmojisSettings {
   fn default() -> Self {
      Self {
         shown_emojis: "onlyUnicode".to_owned(),
      }
   }
}

fn sanitize_shown_emojis(value: &str) -> &'static str {
   match value {
      "currentServer" => "currentServer",
      "all" => "all",
      _ => "onlyUnicode",
   }
}

/// Computes the Wave 4 client UI policy bitmask for `shownEmojis`.
pub fn policy_bits(settings: &NoServerEmojisSettings) -> u32 {
   match settings.shown_emojis.as_str() {
      "currentServer" => POLICY_NO_SERVER_EMOJIS_CURRENT,
      "all" => 0,
      _ => POLICY_NO_SERVER_EMOJIS,
   }
}

/// Filters server emojis out of Discord Phoenix's emoji autocomplete via the
/// `emoji_sort_truncate` and `emoji_drop_slice` detours.
#[phencord_sdk::plugin_v2(
    id = "noServerEmojis",
    name = "NoServerEmojis",
    description = "Leaves only standard emoji in the suggestions shown while you type",
    authors = ["aerosstube"],
    tags = ["Emotes", "Servers"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct NoServerEmojisPlugin {
   enabled:  bool,
   settings: NoServerEmojisSettings,
}

impl NoServerEmojisPlugin {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }

   pub fn current_settings(&self) -> &NoServerEmojisSettings {
      &self.settings
   }
}

impl Plugin for NoServerEmojisPlugin {
   type Settings = NoServerEmojisSettings;

   fn manifest() -> PluginManifest {
      NoServerEmojisPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for NoServerEmojisPlugin {
   fn manifest_v2() -> PluginManifestV2 {
      NoServerEmojisPlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      let settings = NoServerEmojisSettings {
         shown_emojis: sanitize_shown_emojis(&cx.settings().shown_emojis).to_owned(),
      };
      cx.policy()
         .set_client_ui_policy(policy_bits(&settings), None, None)?;
      self.settings = settings;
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
      if !self.enabled || key != "shownEmojis" {
         return;
      }
      let next = NoServerEmojisSettings {
         shown_emojis: match value {
            SettingValue::String(v) => sanitize_shown_emojis(v).to_owned(),
            _ => {
               cx.reload_settings();
               sanitize_shown_emojis(&cx.settings().shown_emojis).to_owned()
            },
         },
      };
      if cx
         .policy()
         .set_client_ui_policy(policy_bits(&next), None, None)
         .is_ok()
      {
         self.settings = next;
      }
   }
}

#[cfg(test)] mod tests;
