//! Panel items by which `forceOwnerCrown` and `showHiddenThings` tell Phencord
//! about servers. Like those of `own_ui_bridge`, they are never shown and need
//! no change of the frozen WIT.

#![forbid(unsafe_code)]

use phencord_sdk::types::{
   HostError,
   UiPanelItem,
};
use serde::Deserialize;

use crate::{
   plugin_bus::server_hints,
   wasm_v2_io::deferred::{
      IO_DIRTY_BUS_RESYNC,
      IO_DIRTY_UI_REFRESH,
      IO_DIRTY_UI_SYNC,
      mark_io_dirty,
   },
};

const CROWN_PLUGIN_ID: &str = "forceOwnerCrown";
const OWNERS_PANEL_ID: &str = "forceOwnerCrown:owners";
const HIDDEN_PLUGIN_ID: &str = "showHiddenThings";
const PAUSED_PANEL_ID: &str = "showHiddenThings:paused";

/// Servers, each with its owner or with the time in milliseconds since 1970
/// until which its invites are paused.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Servers<T> {
   /// Forgets all servers told before.
   reset:   bool,
   servers: Vec<(String, Option<T>)>,
}

fn id(raw: &str) -> Result<u64, HostError> {
   raw.parse::<u64>()
      .ok()
      .filter(|&id| id != 0)
      .ok_or(HostError::InvalidArgument)
}

/// Takes the item if it is for Phencord itself.
pub(super) fn handle_upsert(plugin_id: &str, item: &UiPanelItem) -> Option<Result<(), HostError>> {
   match (plugin_id, item.id.as_str()) {
      (CROWN_PLUGIN_ID, OWNERS_PANEL_ID) => Some(set_owners(&item.title)),
      (HIDDEN_PLUGIN_ID, PAUSED_PANEL_ID) => Some(set_paused(&item.title)),
      (_, id) if is_own(id) => Some(Err(HostError::PermissionDenied)),
      _ => None,
   }
}

/// Returns whether the item is one of these.
pub(super) fn handle_remove(plugin_id: &str, id: &str) -> bool {
   match (plugin_id, id) {
      (CROWN_PLUGIN_ID, OWNERS_PANEL_ID) | (HIDDEN_PLUGIN_ID, PAUSED_PANEL_ID) => {
         revoke_plugin(plugin_id);
      },
      _ => {},
   }
   is_own(id)
}

pub(super) fn is_own(id: &str) -> bool {
   matches!(id, OWNERS_PANEL_ID | PAUSED_PANEL_ID)
}

pub(super) fn revoke_plugin(plugin_id: &str) {
   let was_on = match plugin_id {
      CROWN_PLUGIN_ID => server_hints::forget_owners(),
      HIDDEN_PLUGIN_ID => server_hints::forget_paused(),
      _ => false,
   };
   if was_on {
      mark_io_dirty(IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
}

fn set_owners(payload: &str) -> Result<(), HostError> {
   let told: Servers<String> =
      serde_json::from_str(payload).map_err(|_| HostError::InvalidArgument)?;
   let owners = told
      .servers
      .into_iter()
      .map(|(server, owner)| Ok((id(&server)?, owner.as_deref().map(id).transpose()?)))
      .collect::<Result<Vec<_>, HostError>>()?;
   if server_hints::set_owners(told.reset, owners) {
      // The open server is seen by its list of channels.
      mark_io_dirty(IO_DIRTY_BUS_RESYNC | IO_DIRTY_UI_SYNC | IO_DIRTY_UI_REFRESH);
   }
   Ok(())
}

fn set_paused(payload: &str) -> Result<(), HostError> {
   let told: Servers<u64> =
      serde_json::from_str(payload).map_err(|_| HostError::InvalidArgument)?;
   let paused = told
      .servers
      .into_iter()
      .map(|(server, until)| Ok((id(&server)?, until)))
      .collect::<Result<Vec<_>, HostError>>()?;
   if server_hints::set_paused(told.reset, paused) {
      mark_io_dirty(IO_DIRTY_BUS_RESYNC);
   }
   Ok(())
}

#[cfg(test)]
mod tests {
   use std::sync::PoisonError;

   use serde_json::json;

   use super::*;

   fn item(id: &str, title: &serde_json::Value) -> UiPanelItem {
      UiPanelItem {
         id:        id.to_owned(),
         title:     title.to_string(),
         subtitle:  None,
         action_id: None,
      }
   }

   #[test]
   fn takes_only_what_its_plugins_send() {
      let _lock = server_hints::TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let owners = json!({ "reset": true, "servers": [["1", "7"], ["2", null]] });
      let owners = item(OWNERS_PANEL_ID, &owners);
      assert_eq!(handle_upsert(CROWN_PLUGIN_ID, &owners), Some(Ok(())));
      assert!(server_hints::shows_crowns());
      assert_eq!(
         handle_upsert("other", &owners),
         Some(Err(HostError::PermissionDenied))
      );
      let odd = item(
         OWNERS_PANEL_ID,
         &json!({ "reset": true, "servers": [["x", "7"]] }),
      );
      assert_eq!(
         handle_upsert(CROWN_PLUGIN_ID, &odd),
         Some(Err(HostError::InvalidArgument))
      );
      assert!(handle_remove("other", OWNERS_PANEL_ID));
      assert!(server_hints::shows_crowns(), "not by another plugin");
      assert!(handle_remove(CROWN_PLUGIN_ID, OWNERS_PANEL_ID));
      assert!(!server_hints::shows_crowns());

      let paused = json!({ "reset": true, "servers": [["1", null], ["2", 5]] });
      let paused = item(PAUSED_PANEL_ID, &paused);
      assert_eq!(handle_upsert(HIDDEN_PLUGIN_ID, &paused), Some(Ok(())));
      revoke_plugin(HIDDEN_PLUGIN_ID);
      assert!(!server_hints::forget_paused());
      assert_eq!(
         handle_upsert("other", &item("other:item", &json!({}))),
         None
      );
   }
}
