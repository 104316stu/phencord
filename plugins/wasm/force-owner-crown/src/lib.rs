//! `ForceOwnerCrown` (`forceOwnerCrown`): Discord leaves the crown of the owner
//! out in large servers.
//!
//! Phencord has Discord draw its own crown. The plugin tells who owns which
//! server.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod parse;

use std::collections::BTreeMap;

use parse::{
   GuildDeletePayload,
   GuildOwnerPayload,
   MAX_GUILDS,
   ReadyPayload,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   HostError,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   UiPanelItem,
};
use serde_json::json;

/// Phencord reads the owners from this panel item.
pub const PANEL_ID: &str = "forceOwnerCrown:owners";
/// A panel item takes 2 KiB.
const MAX_SERVERS_PER_ITEM: usize = 40;

/// A server, `None` for its owner when it is gone.
type Owner = (String, Option<String>);

#[phencord_sdk::plugin_v2(
    id = "forceOwnerCrown",
    name = "ForceOwnerCrown",
    description = "Force the owner crown next to usernames even if the server is large.",
    authors = ["aerosstube"],
    tags = ["Roles", "Appearance", "Servers"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, UiSurface],
    needs_v2 = [],
    gateway_events = ["READY", "GUILD_CREATE", "GUILD_UPDATE", "GUILD_DELETE"],
    hooks = [GatewayEvent],
)]
#[derive(Debug, Default)]
pub struct ForceOwnerCrown {
   owners: BTreeMap<String, String>,
}

impl ForceOwnerCrown {
   pub fn owner_of(&self, server: &str) -> Option<&str> {
      self.owners.get(server).map(String::as_str)
   }

   /// Takes the owner of a server. Returns what is new about it.
   fn learn(&mut self, server: &GuildOwnerPayload) -> Option<Owner> {
      let id = server.id.as_deref().filter(|id| !id.is_empty())?;
      let owner = server.resolved_owner_id()?;
      if self.owner_of(id) == Some(owner)
         || self.owners.len() >= MAX_GUILDS && !self.owners.contains_key(id)
      {
         return None;
      }
      self.owners.insert(id.to_owned(), owner.to_owned());
      Some((id.to_owned(), Some(owner.to_owned())))
   }

   /// Tells Phencord `owners`, after it forgot all others with `reset`.
   fn tell(
      cx: &mut CxV2<'_, NoSettings>,
      mut reset: bool,
      owners: &[Owner],
   ) -> Result<(), HostError> {
      let mut parts = owners.chunks(MAX_SERVERS_PER_ITEM);
      loop {
         let part = parts.next().unwrap_or_default();
         cx.ui().upsert_panel_item(&UiPanelItem {
            id:        PANEL_ID.to_owned(),
            title:     json!({ "reset": reset, "servers": part }).to_string(),
            subtitle:  None,
            action_id: None,
         })?;
         reset = false;
         if parts.len() == 0 {
            return Ok(());
         }
      }
   }
}

impl Plugin for ForceOwnerCrown {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      ForceOwnerCrown::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ForceOwnerCrown {
   fn manifest_v2() -> PluginManifestV2 {
      ForceOwnerCrown::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.owners.clear();
      Self::tell(cx, true, &[])?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.owners.clear();
      let _ = cx.ui().remove_panel_item(PANEL_ID);
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      let payload = event.payload_json.as_str();
      let is_new_session = event.name == "READY";
      let news: Vec<Owner> = match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(payload) else {
               return;
            };
            self.owners.clear();
            ready
               .guilds
               .iter()
               .filter_map(|server| self.learn(server))
               .collect()
         },
         "GUILD_CREATE" | "GUILD_UPDATE" => {
            let Ok(server) = serde_json::from_str::<GuildOwnerPayload>(payload) else {
               return;
            };
            self.learn(&server).into_iter().collect()
         },
         "GUILD_DELETE" => {
            let Ok(gone) = serde_json::from_str::<GuildDeletePayload>(payload) else {
               return;
            };
            // It comes back when it is only unavailable.
            gone
               .id
               .filter(|_| gone.unavailable != Some(true))
               .filter(|id| self.owners.remove(id).is_some())
               .map(|id| (id, None))
               .into_iter()
               .collect()
         },
         _ => return,
      };
      if (is_new_session || !news.is_empty()) && Self::tell(cx, is_new_session, &news).is_err() {
         cx.log().warn("[forceOwnerCrown] the owners were not taken");
      }
   }
}

#[cfg(test)] mod tests;
