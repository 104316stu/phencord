//! WASM port of `RelationshipNotifier` (`relationshipNotifier`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod diff;
mod gateway;
mod held;
mod names;
mod store;
mod store_codec;

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashMap,
   HashSet,
};

pub use diff::{
   RelationshipNotifierSettings,
   RelationshipRemovalEvent,
   RelationshipRemovalKind,
   RelationshipSnapshot,
   diff_relationship_snapshots,
   removal_notifications,
};
use gateway::{
   ChannelDeletePayload,
   ChannelPayload,
   GuildDeletePayload,
   GuildPayload,
   ReadyPayload,
   RelationshipPayload,
   RelationshipRemovePayload,
};
use held::{
   Gone,
   Held,
};
use names::{
   Reader,
   direct_message,
   group_display_name,
   guild_display_name,
   guild_icon,
   ready_snapshot,
   relationship_name,
   unnamed,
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
   StoreQuery,
   StoreSnapshotEntry,
   UiPanelItem,
};
use serde_json::json;
use store::{
   STORE_MAX_ACCOUNTS as MAX_ACCOUNTS,
   StoreBookkeeping,
   load_snapshots,
   persist_snapshots,
};

/// Above what happened, as in Vencord.
const POPUP_TITLE: &str = "Relationship Notifier";
const MAX_MANUAL_REMOVALS: usize = 4096;
/// Phencord shows this item as a popup, and keeps quiet about what the user
/// left while it is wanted.
pub const POPUP_ITEM_ID: &str = "relationshipNotifier:popup";

#[phencord_sdk::plugin_v2(
    id = "relationshipNotifier",
    name = "RelationshipNotifier",
    description = "Notifies you when a friend, group chat, or server removes you.",
    authors = ["aerosstube"],
    tags = ["Friends", "Notifications"],
    default_enabled = false,
    requires_restart = false,
    needs = [LocalStore, Notifications, Gateway, UiSurface],
    needs_v2 = [DiscordStoreRead, Timers],
    gateway_events = [
        "READY",
        "RELATIONSHIP_ADD",
        "RELATIONSHIP_REMOVE",
        "GUILD_CREATE",
        "GUILD_UPDATE",
        "GUILD_DELETE",
        "CHANNEL_CREATE",
        "CHANNEL_DELETE",
    ],
    hooks = [GatewayEvent, AsyncCallbacks, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct RelationshipNotifier {
   enabled:          bool,
   snapshots:        BTreeMap<String, RelationshipSnapshot>,
   store_book:       StoreBookkeeping,
   manually_removed: BTreeMap<String, HashSet<String>>,
   /// Direct message channels by person, for each account.
   dms:              BTreeMap<String, BTreeMap<String, String>>,
   /// Came without a name just now.
   to_read:          Vec<StoreQuery>,
   reader:           Reader,
   held:             Held,
}

impl RelationshipNotifier {
   /// Marks an entity ID as removed by `account` so the next sync suppresses
   /// notification.
   pub fn mark_manual_removal(&mut self, account: &str, id: &str) {
      if !self.manually_removed.contains_key(account) && self.manually_removed.len() >= MAX_ACCOUNTS
      {
         if let Some(evict) = self
            .manually_removed
            .keys()
            .find(|k| k.as_str() != account)
            .cloned()
         {
            self.manually_removed.remove(&evict);
            self.dms.remove(&evict);
         }
      }
      let set = self.manually_removed.entry(account.to_owned()).or_default();
      if !set.contains(id) && set.len() >= MAX_MANUAL_REMOVALS {
         if let Some(evict) = set.iter().next().cloned() {
            set.remove(&evict);
         }
      }
      set.insert(id.to_owned());
   }

   fn resolve_account(
      cx: &mut Cx<'_, RelationshipNotifierSettings>,
      event: &GatewayEvent,
   ) -> String {
      event
         .current_user_id
         .as_deref()
         .map(str::trim)
         .filter(|id| !id.is_empty())
         .map(str::to_owned)
         .or_else(|| {
            cx.gateway()
               .current_user_id()
               .ok()
               .flatten()
               .map(|id| id.trim().to_owned())
               .filter(|id| !id.is_empty())
         })
         .unwrap_or_else(|| "0".to_owned())
   }

   fn put_snapshot(&mut self, account: String, snapshot: RelationshipSnapshot) {
      self.snapshots.insert(account.clone(), snapshot);
      while self.snapshots.len() > MAX_ACCOUNTS {
         let Some(evict) = self.snapshots.keys().find(|id| **id != account).cloned() else {
            break;
         };
         self.snapshots.remove(&evict);
         self.manually_removed.remove(&evict);
         self.dms.remove(&evict);
      }
   }

   fn emit_removals(
      &self,
      cx: &mut Cx<'_, RelationshipNotifierSettings>,
      account: &str,
      events: &[RelationshipRemovalEvent],
   ) {
      let dms = self.dms.get(account);
      let (separate, summary) = removal_notifications(events);
      for event in separate {
         let about = match event.kind {
            RelationshipRemovalKind::ServerRemoved => "guild",
            RelationshipRemovalKind::GroupRemoved => "group",
            _ => "user",
         };
         let popup = json!({
            "title": POPUP_TITLE,
            "body": event.body,
            "about": about,
            "id": event.id,
            "name": event.name,
            "icon": event.icon,
            "notice": cx.settings().notices,
            "dm": dms.and_then(|dms| dms.get(&event.id)),
         });
         let item = UiPanelItem {
            id:        POPUP_ITEM_ID.to_owned(),
            title:     popup.to_string(),
            subtitle:  None,
            action_id: None,
         };
         if cx.ui().upsert_panel_item(&item).is_err() {
            let _ = cx.ui().show_toast(POPUP_TITLE, &event.body);
         }
      }
      if let Some(summary) = summary {
         let _ = cx.ui().show_toast(POPUP_TITLE, &summary);
      }
   }

   /// Replaces the snapshot for `account`, emits removal notifications, and
   /// persists shards.
   pub fn sync_snapshot(
      &mut self,
      cx: &mut Cx<'_, RelationshipNotifierSettings>,
      account: &str,
      mut current: RelationshipSnapshot,
      offline: bool,
   ) -> Vec<RelationshipRemovalEvent> {
      if let Some(prev) = self.snapshots.get(account) {
         current.keep_names_of(prev);
      }
      current.enforce_caps();
      current.drop_loose_icons();
      let settings = *cx.settings();
      let manual = self.manually_removed.remove(account).unwrap_or_default();
      let events = match self.snapshots.get(account) {
         Some(prev) => diff_relationship_snapshots(prev, &current, &manual, offline, settings),
         None => Vec::new(),
      };
      let changed = self.snapshots.get(account) != Some(&current);
      self.put_snapshot(account.to_owned(), current);
      if changed {
         self.store_book.dirty_accounts.insert(account.to_owned());
      }
      if changed || self.store_book.dirty_accounts.contains(account) {
         let mut store = cx.store();
         persist_snapshots(&mut store, &self.snapshots, account, &mut self.store_book);
      }
      if offline {
         self.held.add(account, &events);
      } else {
         self.emit_removals(cx, account, &events);
      }
      events
   }

   /// Lets `mutate` change what is known of `id`. The rest is not looked at, as
   /// it may be a lot for a short event.
   fn apply_incremental(
      &mut self,
      cx: &mut Cx<'_, RelationshipNotifierSettings>,
      event: &GatewayEvent,
      id: String,
      mutate: impl FnOnce(&mut RelationshipSnapshot) -> bool,
   ) {
      let account = Self::resolve_account(cx, event);
      let Some(snapshot) = self.snapshots.get_mut(&account) else {
         return;
      };
      let prev = snapshot.only(&id);
      let mut current = prev.clone();
      if !mutate(&mut current) {
         return;
      }
      let queries = unnamed(&current);
      current.keep_names_of(&prev);
      let changed = prev != current;
      if current.has(&id) {
         self.held.forget(&account, &id);
      }
      if changed {
         snapshot.remove(&id);
         current.enforce_caps();
         snapshot.extend(current.clone());
      }
      let settings = *cx.settings();
      let manual = self.manually_removed.remove(&account).unwrap_or_default();
      let events = diff_relationship_snapshots(&prev, &current, &manual, false, settings);
      if changed {
         self.store_book.dirty_accounts.insert(account.clone());
      }
      if changed || self.store_book.dirty_accounts.contains(&account) {
         let mut store = cx.store();
         persist_snapshots(&mut store, &self.snapshots, &account, &mut self.store_book);
      }
      self.emit_removals(cx, &account, &events);
      self.to_read.extend(queries);
   }

   fn save(&mut self, cx: &mut CxV2<'_, RelationshipNotifierSettings>) {
      let Some(account) = self.store_book.dirty_accounts.first().cloned() else {
         return;
      };
      let mut store = cx.store();
      persist_snapshots(&mut store, &self.snapshots, &account, &mut self.store_book);
   }

   /// Tells of all in `gone`, but for the servers that `is_still_here` finds:
   /// those are taken back into what is known.
   fn release(
      &mut self,
      cx: &mut CxV2<'_, RelationshipNotifierSettings>,
      gone: Vec<Gone>,
      is_still_here: impl Fn(&str) -> bool,
   ) {
      for Gone { account, event } in gone {
         if event.kind == RelationshipRemovalKind::ServerRemoved && is_still_here(&event.id) {
            if let Some(snapshot) = self.snapshots.get_mut(&account) {
               let name = event.name.unwrap_or_else(|| event.id.clone());
               snapshot.guilds.insert(event.id.clone(), name);
               if let Some(icon) = event.icon {
                  snapshot.icons.insert(event.id, icon);
               }
               self.store_book.dirty_accounts.insert(account);
            }
         } else {
            cx.with_v1(|v1| self.emit_removals(v1, &account, &[event]));
         }
      }
      self.save(cx);
   }
}

impl Plugin for RelationshipNotifier {
   type Settings = RelationshipNotifierSettings;

   fn manifest() -> PluginManifest {
      RelationshipNotifier::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      let mut store = cx.store();
      let (snapshots, store_book) = load_snapshots(&mut store);
      self.snapshots = snapshots;
      self.store_book = store_book;
      self.manually_removed.clear();
      self.enabled = true;
      let _ = cx.ui().remove_panel_item(POPUP_ITEM_ID);
      Ok(())
   }

   fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
      self.snapshots.clear();
      self.store_book.clear();
      self.manually_removed.clear();
      self.dms.clear();
      self.to_read.clear();
      self.held = Held::default();
   }

   fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            let account = Self::resolve_account(cx, event);
            let channels = ready.private_channels.iter().flatten();
            let dms = channels.filter_map(direct_message).collect();
            self.dms.insert(account.clone(), dms);
            let snap = ready_snapshot(ready);
            let queries = unnamed(&snap);
            self.sync_snapshot(cx, &account, snap, true);
            self.to_read.extend(queries);
         },
         "RELATIONSHIP_ADD" => {
            let Ok(rel) = serde_json::from_str::<RelationshipPayload>(&event.payload_json) else {
               return;
            };
            let Some(id) = rel.id.clone() else {
               return;
            };
            let name = relationship_name(&rel, &HashMap::new(), &id);
            let avatar = rel.user.as_ref().and_then(|user| user.avatar.clone());
            let kind = rel.kind;
            if kind == Some(2) {
               // Blocking is user-initiated: drop silently without a removal
               // toast.
               let account = Self::resolve_account(cx, event);
               self.mark_manual_removal(&account, &id);
               self.apply_incremental(cx, event, id.clone(), |cur| cur.remove(&id));
               return;
            }
            if !matches!(kind, Some(1 | 3 | 4)) {
               return;
            }
            self.apply_incremental(cx, event, id.clone(), |cur| {
               cur.friends.remove(&id);
               cur.incoming_requests.remove(&id);
               cur.outgoing_requests.remove(&id);
               let Some(people) = cur.people(kind) else {
                  return false;
               };
               people.insert(id.clone(), name);
               if let Some(avatar) = avatar {
                  cur.icons.insert(id, avatar);
               }
               true
            });
         },
         "RELATIONSHIP_REMOVE" => {
            let Ok(rel) = serde_json::from_str::<RelationshipRemovePayload>(&event.payload_json)
            else {
               return;
            };
            let Some(id) = rel.id else {
               return;
            };
            self.apply_incremental(cx, event, id.clone(), |cur| cur.remove(&id));
         },
         "GUILD_CREATE" | "GUILD_UPDATE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return;
            };
            let Some(id) = guild.id.clone() else {
               return;
            };
            let name = guild_display_name(&guild, &id);
            let icon = guild_icon(&guild).map(str::to_owned);
            let is_update = event.name == "GUILD_UPDATE";
            self.apply_incremental(cx, event, id.clone(), |cur| {
               if is_update && !cur.guilds.contains_key(&id) {
                  return false;
               }
               if names::is_unnamed(&id, &name) {
                  // Says nothing new about one that is known.
                  let is_new = !cur.guilds.contains_key(&id);
                  if is_new {
                     cur.guilds.insert(id, name);
                  }
                  return is_new;
               }
               cur.guilds.entry(id.clone()).or_default();
               cur.set_name(&StoreQuery::Guild(id), &name, icon.as_deref())
            });
         },
         "GUILD_DELETE" => {
            let Ok(guild) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json) else {
               return;
            };
            if guild.unavailable == Some(true) {
               return;
            }
            let Some(id) = guild.id else {
               return;
            };
            self.apply_incremental(cx, event, id.clone(), |cur| cur.remove(&id));
         },
         "CHANNEL_CREATE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            if let Some((person, channel)) = direct_message(&ch) {
               let account = Self::resolve_account(cx, event);
               self.dms.entry(account).or_default().insert(person, channel);
               return;
            }
            if ch.kind != Some(3) {
               return;
            }
            let Some(id) = ch.id.clone() else {
               return;
            };
            let name = group_display_name(&ch, &HashMap::new());
            self.apply_incremental(cx, event, id.clone(), |cur| {
               if cur.groups.get(&id).map(String::as_str) != Some(name.as_str()) {
                  if let Some(icon) = ch.icon {
                     cur.icons.insert(id.clone(), icon);
                  }
                  cur.groups.insert(id, name);
                  true
               } else {
                  false
               }
            });
         },
         "CHANNEL_DELETE" => {
            let Ok(ch) = serde_json::from_str::<ChannelDeletePayload>(&event.payload_json) else {
               return;
            };
            if ch.kind != Some(3) {
               return;
            }
            let Some(id) = ch.id else {
               return;
            };
            self.apply_incremental(cx, event, id.clone(), |cur| cur.remove(&id));
         },
         _ => {},
      }
   }
}

impl PluginV2 for RelationshipNotifier {
   fn manifest_v2() -> PluginManifestV2 {
      RelationshipNotifier::manifest_v2()
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.reader.stop(cx);
      self.held.stop(cx);
      cx.with_v1(|v1| self.disable(v1));
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      cx.with_v1(|v1| self.on_gateway_event(v1, event));
      let queries = std::mem::take(&mut self.to_read);
      self.reader.plan(cx, queries);
      if !self.held.wait(cx) {
         let gone = self.held.take();
         self.release(cx, gone, |_| false);
      }
   }

   fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _now_ms: u64) {
      self.reader.on_timer(cx, timer_id);
      if self.held.is_due(cx, timer_id) {
         let gone = self.held.take();
         self.release(cx, gone, |_| false);
      }
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      if let Some(servers) = self.held.answered(req_id) {
         let entries = res.unwrap_or_default();
         let gone = self.held.take();
         self.release(cx, gone, |id| {
            servers.iter().enumerate().any(|(index, server)| {
               server == id
                  && entries
                     .iter()
                     .any(|entry| usize::from(entry.query_index) == index && entry.found)
            })
         });
         return;
      }
      let mut changed = BTreeSet::new();
      let is_last = self
         .reader
         .on_response(cx, req_id, res, &mut self.snapshots, &mut changed);
      self.store_book.dirty_accounts.append(&mut changed);
      if is_last {
         self.save(cx);
      }
   }
}

#[cfg(test)] mod tests;
#[cfg(test)] mod tests_held;
#[cfg(test)] mod tests_names;
#[cfg(test)] mod tests_store;
