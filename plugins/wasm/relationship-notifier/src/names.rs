//! Names and pictures for people, servers and groups. `READY` leaves both out
//! for what Discord has saved, so those are read from Discord afterwards: once
//! somebody is gone, Discord does not know them any more.

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashMap,
};

use phencord_sdk::{
   CxV2,
   HostError,
   StoreQuery,
   StoreSnapshotEntry,
};
use serde::Deserialize;

use crate::{
   diff::{
      RelationshipNotifierSettings,
      RelationshipSnapshot,
   },
   gateway::{
      ChannelPayload,
      GuildPayload,
      ReadyPayload,
      RelationshipPayload,
      UserPayload,
   },
};

/// Discord fills its store after `READY`.
const READ_AFTER_MS: u64 = 5_000;
const MAX_ATTEMPTS: u8 = 4;
/// Takes one request of the store.
const BATCH: usize = 16;

pub(crate) fn user_display_name(u: &UserPayload) -> Option<&str> {
   u.global_name
      .as_deref()
      .filter(|s| !s.trim().is_empty())
      .or(u.username.as_deref())
}

/// Falls back to the id, which [`is_unnamed`] then finds.
pub(crate) fn relationship_name(
   rel: &RelationshipPayload,
   users: &HashMap<String, String>,
   fallback_id: &str,
) -> String {
   let lookup_id = rel.user_id.as_deref().unwrap_or(fallback_id);
   rel.user
      .as_ref()
      .and_then(user_display_name)
      .or_else(|| users.get(lookup_id).map(String::as_str))
      .or(rel.nickname.as_deref())
      .filter(|s| !s.trim().is_empty())
      .unwrap_or(fallback_id)
      .to_owned()
}

/// Falls back to the id as well.
pub(crate) fn guild_display_name(guild: &GuildPayload, fallback_id: &str) -> String {
   guild
      .properties
      .as_ref()
      .and_then(|p| p.name.as_deref())
      .or(guild.name.as_deref())
      .filter(|s| !s.trim().is_empty())
      .unwrap_or(fallback_id)
      .to_owned()
}

pub(crate) fn guild_icon(guild: &GuildPayload) -> Option<&str> {
   guild
      .properties
      .as_ref()
      .and_then(|p| p.icon.as_deref())
      .or(guild.icon.as_deref())
}

pub(crate) fn group_display_name(ch: &ChannelPayload, users: &HashMap<String, String>) -> String {
   if let Some(name) = ch.name.as_deref().filter(|s| !s.trim().is_empty()) {
      return name.to_owned();
   }
   let mut names: Vec<&str> = Vec::new();
   for recipient in ch.recipients.iter().flatten() {
      if let Some(name) = user_display_name(recipient) {
         names.push(name);
      }
   }
   for id in ch.recipient_ids.iter().flatten() {
      if let Some(name) = id.0.as_deref().and_then(|uid| users.get(uid)) {
         names.push(name.as_str());
      }
   }
   if names.is_empty() {
      "Group DM".to_owned()
   } else {
      names.join(", ")
   }
}

/// The direct message channel `ch` is, by the person at the other end.
pub(crate) fn direct_message(ch: &ChannelPayload) -> Option<(String, String)> {
   if ch.kind != Some(1) {
      return None;
   }
   let listed = ch
      .recipient_ids
      .iter()
      .flatten()
      .find_map(|id| id.0.clone());
   let person = listed.or_else(|| {
      ch.recipients
         .iter()
         .flatten()
         .find_map(|user| user.id.clone())
   });
   Some((person?, ch.id.clone()?))
}

/// Everyone and everything `ready` tells of.
pub(crate) fn ready_snapshot(ready: ReadyPayload) -> RelationshipSnapshot {
   let mut snap = RelationshipSnapshot::default();
   let mut users = HashMap::new();
   let mut avatars = HashMap::new();
   for user in ready.users.into_iter().flatten() {
      let name = user_display_name(&user).map(str::to_owned);
      let (Some(id), Some(name)) = (user.id, name) else {
         continue;
      };
      if let Some(avatar) = user.avatar {
         avatars.insert(id.clone(), avatar);
      }
      users.insert(id, name);
   }
   for rel in ready.relationships.into_iter().flatten() {
      let Some(id) = rel.id.clone() else {
         continue;
      };
      let name = relationship_name(&rel, &users, &id);
      let Some(map) = snap.people(rel.kind) else {
         continue;
      };
      map.insert(id.clone(), name);
      let avatar = rel.user.and_then(|user| user.avatar);
      if let Some(avatar) = avatar.or_else(|| avatars.remove(&id)) {
         snap.icons.insert(id, avatar);
      }
   }
   for guild in ready.guilds.into_iter().flatten() {
      let Some(id) = guild.id.clone() else {
         continue;
      };
      let name = guild_display_name(&guild, &id);
      if let Some(icon) = guild_icon(&guild) {
         snap.icons.insert(id.clone(), icon.to_owned());
      }
      snap.guilds.insert(id, name);
   }
   for ch in ready.private_channels.into_iter().flatten() {
      if ch.kind != Some(3) {
         continue;
      }
      let Some(id) = ch.id.clone() else {
         continue;
      };
      if let Some(icon) = &ch.icon {
         snap.icons.insert(id.clone(), icon.clone());
      }
      let name = group_display_name(&ch, &users);
      snap.groups.insert(id, name);
   }
   snap
}

pub(crate) fn is_unnamed(id: &str, name: &str) -> bool {
   id == name
}

/// Queries for all that has an id for a name.
pub(crate) fn unnamed(snap: &RelationshipSnapshot) -> Vec<StoreQuery> {
   let of = |map: &BTreeMap<String, String>, query: fn(String) -> StoreQuery| {
      map.iter()
         .filter(|(id, name)| is_unnamed(id, name))
         .map(|(id, _)| query(id.clone()))
         .collect::<Vec<_>>()
   };
   [
      of(&snap.guilds, StoreQuery::Guild),
      of(&snap.friends, StoreQuery::User),
      of(&snap.incoming_requests, StoreQuery::User),
      of(&snap.outgoing_requests, StoreQuery::User),
   ]
   .concat()
}

/// The parts of a store snapshot with a name and a picture.
#[derive(Debug, Default, Deserialize)]
struct Known {
   #[serde(default)]
   name:        Option<String>,
   #[serde(default)]
   global_name: Option<String>,
   #[serde(default)]
   username:    Option<String>,
   #[serde(default)]
   icon:        Option<String>,
   #[serde(default)]
   avatar:      Option<String>,
}

/// Reads names from Discord, a batch at a time.
#[derive(Debug, Default)]
pub(crate) struct Reader {
   pub(crate) timer: Option<u64>,
   attempts:         u8,
   waiting:          Vec<StoreQuery>,
   pub(crate) asked: Option<(u64, Vec<StoreQuery>)>,
   missing:          usize,
}

impl Reader {
   /// Asks for `queries` once Discord has filled its store.
   pub(crate) fn plan(
      &mut self,
      cx: &mut CxV2<'_, RelationshipNotifierSettings>,
      queries: Vec<StoreQuery>,
   ) {
      if queries.is_empty() {
         return;
      }
      let seen: BTreeSet<String> = self.waiting.iter().map(key).collect();
      let more = queries
         .into_iter()
         .filter(|query| !seen.contains(&key(query)));
      self.waiting.extend(more);
      self.attempts = 0;
      self.wait(cx);
   }

   fn wait(&mut self, cx: &mut CxV2<'_, RelationshipNotifierSettings>) {
      if self.waiting.is_empty() || self.timer.is_some() || self.asked.is_some() {
         return;
      }
      self.timer = cx.system().set_timer(READ_AFTER_MS, false).ok();
   }

   pub(crate) fn on_timer(
      &mut self,
      cx: &mut CxV2<'_, RelationshipNotifierSettings>,
      timer_id: u64,
   ) {
      if self.timer == Some(timer_id) {
         self.timer = None;
         self.missing = 0;
         self.attempts += 1;
         self.ask(cx);
      }
   }

   fn ask(&mut self, cx: &mut CxV2<'_, RelationshipNotifierSettings>) {
      // The ones that were not there are at the front.
      let batch_at = self.waiting.len().saturating_sub(BATCH).max(self.missing);
      let batch = self.waiting.split_off(batch_at.min(self.waiting.len()));
      if batch.is_empty() {
         self.try_later(cx);
         return;
      }
      match cx.rest().store_read(&batch) {
         Ok(request) => self.asked = Some((request, batch)),
         Err(_) => {
            self.waiting.extend(batch);
            self.try_later(cx);
         },
      }
   }

   fn try_later(&mut self, cx: &mut CxV2<'_, RelationshipNotifierSettings>) {
      if self.attempts < MAX_ATTEMPTS {
         self.wait(cx);
      } else {
         self.waiting.clear();
      }
   }

   /// Takes the names of an answer into `snapshots`. Returns whether that was
   /// the last one for now.
   pub(crate) fn on_response(
      &mut self,
      cx: &mut CxV2<'_, RelationshipNotifierSettings>,
      request: u64,
      response: Result<&[StoreSnapshotEntry], HostError>,
      snapshots: &mut BTreeMap<String, RelationshipSnapshot>,
      changed: &mut BTreeSet<String>,
   ) -> bool {
      let Some((_, batch)) = self.asked.take_if(|(asked, _)| *asked == request) else {
         return false;
      };
      let mut unknown = Vec::new();
      for (index, query) in batch.into_iter().enumerate() {
         let known = response
            .unwrap_or_default()
            .iter()
            .find(|entry| usize::from(entry.query_index) == index && entry.found)
            .and_then(|entry| serde_json::from_str::<Known>(entry.snapshot_json.as_deref()?).ok());
         let is_named = known.is_some_and(|known| {
            let name = [known.name, known.global_name, known.username]
               .into_iter()
               .flatten()
               .find(|name| !name.trim().is_empty());
            let icon = known.icon.or(known.avatar);
            name.is_some_and(|name| {
               for (account, snap) in snapshots.iter_mut() {
                  if snap.set_name(&query, &name, icon.as_deref()) {
                     changed.insert(account.clone());
                  }
               }
               true
            })
         });
         if !is_named {
            unknown.push(query);
         }
      }
      self.missing += unknown.len();
      self.waiting.splice(0..0, unknown);
      self.ask(cx);
      self.asked.is_none()
   }

   pub(crate) fn stop(&mut self, cx: &mut CxV2<'_, RelationshipNotifierSettings>) {
      if let Some(timer) = self.timer.take() {
         let _ = cx.system().cancel_timer(timer);
      }
      *self = Self::default();
   }
}

fn key(query: &StoreQuery) -> String {
   format!("{query:?}")
}
