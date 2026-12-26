//! `mutedServersActivityBadge` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
};

/// `POLICY_MUTED_SERVERS_BADGE` bit matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_MUTED_SERVERS_BADGE: u32 = 1 << 21;

/// Keeps the server activity badge visible on muted guilds via Discord
/// Phoenix's `guild_activity_badge` and `is_guild_muted` detours.
#[phencord_sdk::plugin_v2(
    id = "mutedServersActivityBadge",
    name = "MutedServersActivityBadge",
    description = "Shows the small activity icon, such as for voice chats, on muted servers too",
    authors = ["aerosstube"],
    tags = ["Servers", "Appearance", "Activity", "Voice"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct MutedServersActivityBadgePlugin {
   enabled: bool,
}

impl MutedServersActivityBadgePlugin {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }
}

impl Plugin for MutedServersActivityBadgePlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      MutedServersActivityBadgePlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for MutedServersActivityBadgePlugin {
   fn manifest_v2() -> PluginManifestV2 {
      MutedServersActivityBadgePlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.policy()
         .set_client_ui_policy(POLICY_MUTED_SERVERS_BADGE, None, None)?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }
}

#[cfg(test)] mod tests;
