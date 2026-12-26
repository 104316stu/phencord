//! `sortFriendRequests` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod payload;

use std::collections::{
   HashMap,
   HashSet,
   VecDeque,
};

use payload::{
   MAX_NON_PENDING_RELATIONSHIPS,
   RELATIONSHIP_TYPE_PENDING_INCOMING,
   ReadyPayload,
   RelationshipPayload,
   RelationshipRemovePayload,
   StoreRelationshipPayload,
   extract_request_row_user_id,
};
pub use payload::{
   MAX_RELATIONSHIPS,
   format_since_chip,
   is_valid_snowflake,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   HostError,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   StoreQuery,
   StoreSnapshotEntry,
   UiColor,
   UiElement,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
};

/// `POLICY_SORT_FRIEND_REQUESTS` bit matching
/// `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_SORT_FRIEND_REQUESTS: u32 = 1 << 9;
pub const FRIEND_SORT_ASC: u8 = 1;
pub const FRIEND_SORT_DESC: u8 = 2;
pub const REQUEST_ROW_PREFIX: &str = "fsb-request-row-";

/// A row on the Friends page, its number is the person. Friends have the same
/// one, but no date in the cache.
pub const FRIEND_ROW: &str = "friend";

/// Where the buttons to accept and ignore stand in it, after the names. How
/// many elements follow is not the same for every row.
const BUTTONS_INDEX: u32 = 4;

const MAX_CACHED_RELATIONSHIPS: usize = MAX_RELATIONSHIPS;
const MAX_QUERIED_MISSING: usize = 512;
const MAX_IN_FLIGHT_STORE_REQS: usize = 4;

fn request_row_targets() -> Vec<UiTarget> {
   vec![
      UiTarget::Leaf(UiLeafTarget::Id(FRIEND_ROW.to_owned())),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         REQUEST_ROW_PREFIX.to_owned(),
      )),
   ]
}

fn node_user_id(node: &UiNodeSnapshot) -> Option<String> {
   if node.id_name.as_deref() == Some(FRIEND_ROW) {
      return node
         .id_number
         .map(|id| id.to_string())
         .filter(|id| is_valid_snowflake(id));
   }
   node
      .id_name
      .as_deref()
      .and_then(|s| extract_request_row_user_id(s, REQUEST_ROW_PREFIX))
      .or_else(|| {
         node
            .automation_id
            .as_deref()
            .and_then(|s| extract_request_row_user_id(s, REQUEST_ROW_PREFIX))
      })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct SortFriendRequestsSettings {
   #[setting(
      key = "showDates",
      label = "Show Dates",
      description = "Show the day each incoming friend request arrived",
      default = true,
      requires_restart = false
   )]
   pub show_dates: bool,
}

/// From 2.0.102043 on Discord sorts them itself, the dates are what the plugin
/// adds.
impl Default for SortFriendRequestsSettings {
   fn default() -> Self {
      Self { show_dates: true }
   }
}

/// Sorts incoming friend requests by receipt timestamp and optionally pushes
/// formatted date chips onto their rows.
#[phencord_sdk::plugin_v2(
    id = "sortFriendRequests",
    name = "SortFriendRequests",
    description = "Shows when each friend request arrived and keeps the newest on top",
    authors = ["aerosstube"],
    tags = ["Friends", "Organisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway],
    needs_v2 = [ClientPolicy, DiscordStoreRead, UiTapLayout],
    gateway_events = [
        "READY",
        "RELATIONSHIP_ADD",
        "RELATIONSHIP_UPDATE",
        "RELATIONSHIP_REMOVE",
    ],
    hooks = [GatewayEvent, UiLayout, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct SortFriendRequestsPlugin {
   active:             bool,
   show_dates:         bool,
   since_cache:        HashMap<String, String>,
   since_order:        VecDeque<String>,
   known_other:        HashSet<String>,
   known_other_order:  VecDeque<String>,
   queried_missing:    HashSet<String>,
   queried_order:      VecDeque<String>,
   pending_store_reqs: HashMap<u64, String>,
}

impl SortFriendRequestsPlugin {
   pub fn is_active(&self) -> bool {
      self.active
   }

   pub fn show_dates(&self) -> bool {
      self.show_dates
   }

   pub fn cached_date(&self, user_id: &str) -> Option<&str> {
      self.since_cache.get(user_id).map(String::as_str)
   }

   pub fn cached_count(&self) -> usize {
      self.since_cache.len()
   }

   fn cache_since(&mut self, uid: String, chip: String) {
      self.known_other.remove(&uid);
      self.queried_missing.remove(&uid);
      if !self.since_cache.contains_key(&uid) {
         while self.since_order.len() >= MAX_CACHED_RELATIONSHIPS {
            if let Some(old) = self.since_order.pop_front() {
               self.since_cache.remove(&old);
            }
         }
         self.since_order.push_back(uid.clone());
      }
      self.since_cache.insert(uid, chip);
   }

   fn mark_known_other(&mut self, uid: String) {
      self.since_cache.remove(&uid);
      if self.known_other.contains(&uid) {
         return;
      }
      while self.known_other_order.len() >= MAX_NON_PENDING_RELATIONSHIPS {
         if let Some(old) = self.known_other_order.pop_front() {
            self.known_other.remove(&old);
         }
      }
      self.known_other_order.push_back(uid.clone());
      self.known_other.insert(uid);
   }

   fn remove_cached(&mut self, uid: &str) {
      self.since_cache.remove(uid);
      self.known_other.remove(uid);
      self.queried_missing.remove(uid);
   }

   fn mark_queried(&mut self, uid: &str) {
      if self.queried_missing.contains(uid) {
         return;
      }
      while self.queried_order.len() >= MAX_QUERIED_MISSING {
         if let Some(old) = self.queried_order.pop_front() {
            self.queried_missing.remove(&old);
         }
      }
      let owned = uid.to_owned();
      self.queried_order.push_back(owned.clone());
      self.queried_missing.insert(owned);
   }

   fn cancel_pending_store_reqs(&mut self, cx: &mut CxV2<'_, SortFriendRequestsSettings>) {
      let ids: Vec<u64> = self.pending_store_reqs.drain().map(|(id, _)| id).collect();
      for id in ids {
         let _ = cx.rest().cancel_request(id);
      }
   }

   fn upsert_relationship(&mut self, rel: RelationshipPayload) -> bool {
      let Some(uid) = rel.user_id else {
         return false;
      };
      if rel.kind != Some(RELATIONSHIP_TYPE_PENDING_INCOMING) {
         let had = self.since_cache.contains_key(&uid);
         self.mark_known_other(uid);
         return had;
      }
      let Some(chip) = rel.since.as_deref().and_then(format_since_chip) else {
         return false;
      };
      self.cache_since(uid, chip);
      true
   }
}

impl Plugin for SortFriendRequestsPlugin {
   type Settings = SortFriendRequestsSettings;

   fn manifest() -> PluginManifest {
      SortFriendRequestsPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for SortFriendRequestsPlugin {
   fn manifest_v2() -> PluginManifestV2 {
      SortFriendRequestsPlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      let show_dates = cx.settings().show_dates;
      cx.policy().set_client_ui_policy(
         POLICY_SORT_FRIEND_REQUESTS,
         None,
         Some(FRIEND_SORT_DESC),
      )?;
      let targets = if show_dates {
         request_row_targets()
      } else {
         Vec::new()
      };
      if let Err(err) = cx.ui_tap().set_ui_targets(&targets) {
         let _ = cx.policy().set_client_ui_policy(0, None, None);
         return Err(err.into());
      }
      self.show_dates = show_dates;
      self.active = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.active = false;
      self.cancel_pending_store_reqs(cx);
      self.since_cache.clear();
      self.since_order.clear();
      self.known_other.clear();
      self.known_other_order.clear();
      self.queried_missing.clear();
      self.queried_order.clear();
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      value: &SettingValue,
   ) {
      if !self.active || key != "showDates" {
         return;
      }
      let next = match value {
         SettingValue::Bool(v) => *v,
         _ => {
            cx.reload_settings();
            cx.settings().show_dates
         },
      };
      let targets = if next {
         request_row_targets()
      } else {
         self.cancel_pending_store_reqs(cx);
         self.queried_missing.clear();
         self.queried_order.clear();
         Vec::new()
      };
      if cx.ui_tap().set_ui_targets(&targets).is_ok() {
         self.show_dates = next;
         if next {
            self.queried_missing.clear();
            self.queried_order.clear();
            let _ = cx.ui().request_refresh();
         }
      }
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.active {
         return;
      }
      match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            self.cancel_pending_store_reqs(cx);
            self.since_cache.clear();
            self.since_order.clear();
            self.known_other.clear();
            self.known_other_order.clear();
            self.queried_missing.clear();
            self.queried_order.clear();
            for rel in ready.relationships.pending {
               let _ = self.upsert_relationship(rel);
            }
            for uid in ready.relationships.other_ids {
               self.mark_known_other(uid);
            }
            if self.show_dates && !self.since_cache.is_empty() {
               let _ = cx.ui().request_refresh();
            }
         },
         "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
            let Ok(rel) = serde_json::from_str::<RelationshipPayload>(&event.payload_json) else {
               return;
            };
            if self.upsert_relationship(rel) && self.show_dates {
               let _ = cx.ui().request_refresh();
            }
         },
         "RELATIONSHIP_REMOVE" => {
            let Ok(rem) = serde_json::from_str::<RelationshipRemovePayload>(&event.payload_json)
            else {
               return;
            };
            if let Some(uid) = rem.user_id {
               let had = self.since_cache.contains_key(&uid);
               self.remove_cached(&uid);
               if had && self.show_dates {
                  let _ = cx.ui().request_refresh();
               }
            }
         },
         _ => {},
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.active || !self.show_dates {
         return Vec::new();
      }
      let Some(uid) = node_user_id(node) else {
         return Vec::new();
      };
      if let Some(chip) = self.since_cache.get(&uid) {
         return vec![UiOp::InsertElement(UiInsert {
            index:   node.child_count.min(BUTTONS_INDEX),
            element: UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
               text:         chip.clone(),
               color:        Some(UiColor::SemanticToken("text-muted".to_owned())),
               font_size_px: Some(12.0),
               bold:         false,
               tooltip:      Some(format!("Received {chip}")),
            })),
         })];
      }
      let in_flight = self
         .pending_store_reqs
         .values()
         .any(|pending| pending == &uid);
      if !self.queried_missing.contains(&uid)
         && !self.known_other.contains(&uid)
         && !in_flight
         && self.pending_store_reqs.len() < MAX_IN_FLIGHT_STORE_REQS
      {
         match cx
            .rest()
            .store_read(&[StoreQuery::Relationship(uid.clone())])
         {
            Ok(req_id) => {
               self.pending_store_reqs.insert(req_id, uid);
            },
            Err(HostError::LimitExceeded) => {},
            Err(_) => self.mark_queried(&uid),
         }
      }
      Vec::new()
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      let Some(expected_uid) = self.pending_store_reqs.remove(&req_id) else {
         return;
      };
      if !self.active {
         return;
      }
      let entries = match res {
         Ok(entries) => entries,
         Err(HostError::LimitExceeded) => return,
         Err(_) => {
            self.mark_queried(&expected_uid);
            return;
         },
      };
      let mut updated = false;
      for entry in entries {
         if !entry.found {
            continue;
         }
         let Some(raw) = entry.snapshot_json.as_deref() else {
            continue;
         };
         let Ok(snap) = serde_json::from_str::<StoreRelationshipPayload>(raw) else {
            continue;
         };
         if snap.kind != Some(RELATIONSHIP_TYPE_PENDING_INCOMING) {
            continue;
         }
         let uid = snap.user_id.unwrap_or_else(|| expected_uid.clone());
         if let Some(chip) = snap.since.as_deref().and_then(format_since_chip) {
            self.cache_since(uid, chip);
            updated = true;
         }
      }
      if !updated {
         self.mark_queried(&expected_uid);
      } else if self.show_dates {
         let _ = cx.ui().request_refresh();
      }
   }
}

#[cfg(test)] mod tests;
