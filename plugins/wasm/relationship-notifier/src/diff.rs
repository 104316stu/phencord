//! Settings schema, snapshot types, and diff engine for `RelationshipNotifier`.

use std::collections::{
   BTreeMap,
   HashSet,
};

use phencord_sdk::{
   Settings,
   StoreQuery,
};
use serde::{
   Deserialize,
   Serialize,
};

use crate::names::is_unnamed;

pub(crate) const MAX_PERSISTED_ENTRIES: usize = 2048;
pub(crate) const MAX_RELATIONSHIP_NAME_CHARS: usize = 128;
const MAX_ICON_BYTES: usize = 64;
pub(crate) const MAX_SEPARATE_NOTIFICATIONS: usize = 5;

/// All 6 configurable toggles for `RelationshipNotifier`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct RelationshipNotifierSettings {
   #[setting(
      key = "notices",
      label = "Notices",
      description = "Also show a notice at the top of your screen when removed (use this if you don't want to miss any notifications).",
      default = false
   )]
   pub notices:                bool,
   #[setting(
      key = "offlineRemovals",
      label = "Offline Removals",
      description = "Notify you when starting discord if you were removed while offline.",
      default = true
   )]
   pub offline_removals:       bool,
   #[setting(
      key = "friends",
      label = "Friends",
      description = "Notify when a friend removes you",
      default = true
   )]
   pub friends:                bool,
   #[setting(
      key = "friendRequestCancels",
      label = "Friend Request Cancels",
      description = "Notify when a friend request is cancelled",
      default = true
   )]
   pub friend_request_cancels: bool,
   #[setting(
      key = "servers",
      label = "Servers",
      description = "Notify when removed from a server",
      default = true
   )]
   pub servers:                bool,
   #[setting(
      key = "groups",
      label = "Groups",
      description = "Notify when removed from a group chat",
      default = true
   )]
   pub groups:                 bool,
}

impl Default for RelationshipNotifierSettings {
   fn default() -> Self {
      Self {
         notices:                false,
         offline_removals:       true,
         friends:                true,
         friend_request_cancels: true,
         servers:                true,
         groups:                 true,
      }
   }
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
   s.chars().take(max_chars).collect()
}

fn cap_btree_len<V>(map: &mut BTreeMap<String, V>, max_entries: usize) {
   while map.len() > max_entries {
      if map.pop_first().is_none() {
         break;
      }
   }
}

/// Persisted snapshot of known friends, pending friend requests, servers, and
/// group DMs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationshipSnapshot {
   pub friends:           BTreeMap<String, String>,
   pub incoming_requests: BTreeMap<String, String>,
   pub outgoing_requests: BTreeMap<String, String>,
   pub guilds:            BTreeMap<String, String>,
   pub groups:            BTreeMap<String, String>,
   /// Hashes of the pictures, by the id of any of the above.
   #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
   pub icons:             BTreeMap<String, String>,
}

impl RelationshipSnapshot {
   /// People in the relationship `kind` of Discord.
   pub(crate) fn people(&mut self, kind: Option<u64>) -> Option<&mut BTreeMap<String, String>> {
      Some(match kind? {
         1 => &mut self.friends,
         3 => &mut self.incoming_requests,
         4 => &mut self.outgoing_requests,
         _ => return None,
      })
   }

   pub(crate) fn has(&self, id: &str) -> bool {
      [
         &self.friends,
         &self.incoming_requests,
         &self.outgoing_requests,
         &self.guilds,
         &self.groups,
      ]
      .iter()
      .any(|map| map.contains_key(id))
   }

   /// Names from `prev` for all that came without one.
   pub(crate) fn keep_names_of(&mut self, prev: &Self) {
      let people = [
         &prev.friends,
         &prev.incoming_requests,
         &prev.outgoing_requests,
      ];
      for (map, known) in [
         (&mut self.friends, &people[..]),
         (&mut self.incoming_requests, &people[..]),
         (&mut self.outgoing_requests, &people[..]),
         (&mut self.guilds, &[&prev.guilds]),
      ] {
         for (id, name) in map.iter_mut().filter(|(id, name)| is_unnamed(id, name)) {
            if let Some(known) = known.iter().find_map(|map| map.get(id)) {
               name.clone_from(known);
            }
            if let Some(icon) = prev.icons.get(id) {
               self.icons.entry(id.clone()).or_insert_with(|| icon.clone());
            }
         }
      }
   }

   /// Takes what Discord knows about the subject of `query`. Returns whether
   /// that was new.
   pub(crate) fn set_name(&mut self, query: &StoreQuery, name: &str, icon: Option<&str>) -> bool {
      let (id, maps) = match query {
         StoreQuery::User(id) => {
            (id, vec![
               &mut self.friends,
               &mut self.incoming_requests,
               &mut self.outgoing_requests,
            ])
         },
         StoreQuery::Guild(id) => (id, vec![&mut self.guilds]),
         _ => return false,
      };
      let name = truncate_chars(name, MAX_RELATIONSHIP_NAME_CHARS);
      let mut is_here = false;
      let mut is_new = false;
      for known in maps.into_iter().filter_map(|map| map.get_mut(id)) {
         is_here = true;
         if *known != name {
            known.clone_from(&name);
            is_new = true;
         }
      }
      if is_here && self.icons.get(id).map(String::as_str) != icon {
         match icon {
            Some(icon) => self.icons.insert(id.clone(), icon.to_owned()),
            None => self.icons.remove(id),
         };
         is_new = true;
      }
      is_new
   }

   pub(crate) fn enforce_caps(&mut self) {
      self.icons.retain(|_, icon| icon.len() <= MAX_ICON_BYTES);
      for map in [
         &mut self.friends,
         &mut self.incoming_requests,
         &mut self.outgoing_requests,
         &mut self.guilds,
         &mut self.groups,
      ] {
         cap_btree_len(map, MAX_PERSISTED_ENTRIES);
         for name in map.values_mut() {
            if name.chars().count() > MAX_RELATIONSHIP_NAME_CHARS {
               *name = truncate_chars(name, MAX_RELATIONSHIP_NAME_CHARS);
            }
         }
      }
   }

   /// Forgets whom or what `id` stands for. Returns whether it was known.
   pub(crate) fn remove(&mut self, id: &str) -> bool {
      let mut was_known = false;
      for map in [
         &mut self.friends,
         &mut self.incoming_requests,
         &mut self.outgoing_requests,
         &mut self.guilds,
         &mut self.groups,
      ] {
         was_known |= map.remove(id).is_some();
      }
      self.icons.remove(id);
      was_known
   }

   /// What is known of `id`.
   pub(crate) fn only(&self, id: &str) -> Self {
      let of = |map: &BTreeMap<String, String>| {
         map.get_key_value(id)
            .map(|(id, value)| (id.clone(), value.clone()))
            .into_iter()
            .collect()
      };
      Self {
         friends:           of(&self.friends),
         incoming_requests: of(&self.incoming_requests),
         outgoing_requests: of(&self.outgoing_requests),
         guilds:            of(&self.guilds),
         groups:            of(&self.groups),
         icons:             of(&self.icons),
      }
   }

   /// Adds all of `more`.
   pub(crate) fn extend(&mut self, more: Self) {
      for (map, more) in [
         (&mut self.friends, more.friends),
         (&mut self.incoming_requests, more.incoming_requests),
         (&mut self.outgoing_requests, more.outgoing_requests),
         (&mut self.guilds, more.guilds),
         (&mut self.groups, more.groups),
      ] {
         map.extend(more);
         cap_btree_len(map, MAX_PERSISTED_ENTRIES);
      }
      self.icons.extend(more.icons);
   }

   /// Forgets the pictures of all that is gone.
   pub(crate) fn drop_loose_icons(&mut self) {
      let mut icons = std::mem::take(&mut self.icons);
      icons.retain(|id, _| self.has(id));
      self.icons = icons;
   }

   pub(crate) fn total_entries(&self) -> usize {
      self.friends.len()
         + self.incoming_requests.len()
         + self.outgoing_requests.len()
         + self.guilds.len()
         + self.groups.len()
   }

   pub(crate) fn snapshot_with_kept(&self, keep: usize) -> Self {
      let lens = [
         self.guilds.len(),
         self.groups.len(),
         self.friends.len(),
         self.incoming_requests.len(),
         self.outgoing_requests.len(),
      ];
      let total_drop = self.total_entries().saturating_sub(keep);
      let drops = compute_drop_counts(lens, total_drop);
      let mut kept = Self {
         guilds:            skip_first_n(&self.guilds, drops[0]),
         groups:            skip_first_n(&self.groups, drops[1]),
         friends:           skip_first_n(&self.friends, drops[2]),
         incoming_requests: skip_first_n(&self.incoming_requests, drops[3]),
         outgoing_requests: skip_first_n(&self.outgoing_requests, drops[4]),
         icons:             self.icons.clone(),
      };
      kept.drop_loose_icons();
      kept
   }
}

fn compute_drop_counts(mut lens: [usize; 5], mut drop: usize) -> [usize; 5] {
   let mut drops = [0usize; 5];
   while drop > 0 {
      let Some(&max_len) = lens.iter().max() else {
         break;
      };
      if max_len == 0 {
         break;
      }
      let second_len = lens
         .iter()
         .copied()
         .filter(|&l| l < max_len)
         .max()
         .unwrap_or(0);
      let tied = lens.iter().filter(|&&l| l == max_len).count();
      let per_map = if max_len > second_len {
         (max_len - second_len).min((drop / tied).max(1))
      } else {
         (drop / tied).max(1)
      };
      let mut progressed = false;
      for i in 0..5 {
         if drop == 0 {
            break;
         }
         if lens[i] == max_len {
            let take = per_map.min(lens[i]).min(drop);
            lens[i] -= take;
            drops[i] += take;
            drop -= take;
            progressed = progressed || take > 0;
         }
      }
      if !progressed {
         break;
      }
   }
   drops
}

fn skip_first_n(map: &BTreeMap<String, String>, drop: usize) -> BTreeMap<String, String> {
   if drop >= map.len() {
      return BTreeMap::new();
   }
   map.iter()
      .skip(drop)
      .map(|(k, v)| (k.clone(), v.clone()))
      .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationshipRemovalKind {
   FriendRemoved,
   FriendRequestCancelled,
   /// One that the user sent.
   SentRequestDeclined,
   ServerRemoved,
   GroupRemoved,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationshipRemovalEvent {
   pub kind:    RelationshipRemovalKind,
   pub id:      String,
   /// `None` if Discord never told.
   pub name:    Option<String>,
   /// Hash of the picture.
   pub icon:    Option<String>,
   pub offline: bool,
   pub title:   String,
   pub body:    String,
}

/// Title and text for a removal, worded as in Vencord.
fn wording(
   kind: RelationshipRemovalKind,
   name: Option<&str>,
   offline: bool,
) -> (&'static str, String) {
   use RelationshipRemovalKind as Kind;
   match kind {
      Kind::FriendRemoved => {
         ("Friend Removed", match (name, offline) {
            (Some(name), false) => format!("{name} removed you as a friend."),
            (Some(name), true) => format!("You are no longer friends with {name}."),
            (None, false) => "Someone removed you as a friend.".to_owned(),
            (None, true) => "You have one friend less than before.".to_owned(),
         })
      },
      Kind::FriendRequestCancelled => {
         ("Friend Request Cancelled", match (name, offline) {
            (Some(name), false) => format!("A friend request from {name} has been removed."),
            (Some(name), true) => format!("Friend request from {name} has been revoked."),
            (None, _) => "A friend request has been removed.".to_owned(),
         })
      },
      Kind::SentRequestDeclined => {
         let name = name.map(|name| format!(" to {name}")).unwrap_or_default();
         (
            "Friend Request Declined",
            format!("Your friend request{name} is no longer pending."),
         )
      },
      Kind::ServerRemoved => {
         ("Removed From Server", match (name, offline) {
            (Some(name), false) => format!("You were removed from the server {name}."),
            (Some(name), true) => format!("You are no longer in the server {name}."),
            (None, false) => "You were removed from a server.".to_owned(),
            (None, true) => "You are no longer in one of your servers.".to_owned(),
         })
      },
      Kind::GroupRemoved => {
         ("Removed From Group", match (name, offline) {
            (Some(name), false) => format!("You were removed from the group {name}."),
            (Some(name), true) => format!("You are no longer in the group {name}."),
            (None, false) => "You were removed from a group.".to_owned(),
            (None, true) => "You are no longer in one of your groups.".to_owned(),
         })
      },
   }
}

/// Computes diff notifications between `prev` and `current` snapshots.
pub fn diff_relationship_snapshots(
   prev: &RelationshipSnapshot,
   current: &RelationshipSnapshot,
   manually_removed: &HashSet<String>,
   offline: bool,
   settings: RelationshipNotifierSettings,
) -> Vec<RelationshipRemovalEvent> {
   use RelationshipRemovalKind as Kind;
   if offline && !settings.offline_removals {
      return Vec::new();
   }
   let is_pending_or_friend = |id: &String| {
      current.incoming_requests.contains_key(id)
         || current.outgoing_requests.contains_key(id)
         || current.friends.contains_key(id)
   };
   let requests = settings.friend_request_cancels;
   let mut events = Vec::new();
   let mut add = |wanted: bool,
                  kind: Kind,
                  before: &BTreeMap<String, String>,
                  is_left: &dyn Fn(&String) -> bool| {
      let gone = before
         .iter()
         .filter(|(id, _)| wanted && !is_left(id) && !manually_removed.contains(*id));
      events.extend(gone.map(|(id, name)| {
         let name = (!is_unnamed(id, name)).then(|| name.clone());
         let (title, body) = wording(kind, name.as_deref(), offline);
         RelationshipRemovalEvent {
            kind,
            id: id.clone(),
            name,
            icon: prev.icons.get(id).cloned(),
            offline,
            title: title.to_owned(),
            body,
         }
      }));
   };
   add(
      settings.friends,
      Kind::FriendRemoved,
      &prev.friends,
      &|id| current.friends.contains_key(id),
   );
   add(
      requests,
      Kind::FriendRequestCancelled,
      &prev.incoming_requests,
      &is_pending_or_friend,
   );
   add(
      requests,
      Kind::SentRequestDeclined,
      &prev.outgoing_requests,
      &is_pending_or_friend,
   );
   add(settings.servers, Kind::ServerRemoved, &prev.guilds, &|id| {
      current.guilds.contains_key(id)
   });
   add(settings.groups, Kind::GroupRemoved, &prev.groups, &|id| {
      current.groups.contains_key(id)
   });
   events
}

/// The removals that get a popup of their own, and a summary of the others.
pub fn removal_notifications(
   events: &[RelationshipRemovalEvent],
) -> (&[RelationshipRemovalEvent], Option<String>) {
   if events.len() <= MAX_SEPARATE_NOTIFICATIONS {
      return (events, None);
   }
   let (separate, rest) = events.split_at(MAX_SEPARATE_NOTIFICATIONS - 1);
   let names: Vec<&str> = rest.iter().filter_map(|ev| ev.name.as_deref()).collect();
   let summary = if names.is_empty() {
      format!("{} more removals.", rest.len())
   } else {
      format!("{} more removals: {}", rest.len(), names.join(", "))
   };
   (separate, Some(truncate_chars(&summary, 300)))
}
