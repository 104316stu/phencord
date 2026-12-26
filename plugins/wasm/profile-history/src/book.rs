//! What is known about friends, and what changed.
use std::collections::BTreeMap;

use serde::{
   Deserialize,
   Serialize,
};

pub const PER_CHUNK: usize = 100;
/// New events kept on top of the built-in ones (storage allows 512 KB).
pub const MAX_CHUNKS: usize = 10;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
   pub u: Option<String>,
   pub g: Option<String>,
   pub a: Option<String>,
   /// `None` until a profile was opened.
   #[serde(default, skip_serializing_if = "Option::is_none")]
   pub b: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
   pub at: u64,
   pub u:  String,
   pub n:  String,
   pub k:  String,
   #[serde(default, skip_serializing_if = "Option::is_none")]
   pub b:  Option<String>,
   #[serde(default, skip_serializing_if = "Option::is_none")]
   pub a:  Option<String>,
   /// Why a friendship ended: "deleted", "deletedLater" (found out afterwards)
   /// or "manual". `None` until it is checked.
   #[serde(default, skip_serializing_if = "Option::is_none")]
   pub r:  Option<String>,
   /// It happened while Discord was closed.
   #[serde(default, skip_serializing_if = "is_false")]
   pub o:  bool,
   /// You blocked them.
   #[serde(default, skip_serializing_if = "is_false")]
   pub x:  bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(b: &bool) -> bool {
   !b
}

/// The names Discord gives to deleted accounts.
pub fn is_deleted_name(name: &str) -> bool {
   let name = name.to_ascii_lowercase();
   name.starts_with("deleted_user_") || name.starts_with("deleted user ")
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Seed {
   pub me:     String,
   pub users:  BTreeMap<String, Profile>,
   pub events: Vec<Event>,
}

/// Fields of a Discord user; a field that is absent did not change.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct User {
   pub id:          String,
   #[serde(default, deserialize_with = "present")]
   pub username:    Option<Option<String>>,
   #[serde(default, deserialize_with = "present")]
   pub global_name: Option<Option<String>>,
   #[serde(default, deserialize_with = "present")]
   pub avatar:      Option<Option<String>>,
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
   Option::<String>::deserialize(d).map(Some)
}

#[derive(Debug, Default)]
pub struct Book {
   pub users:  BTreeMap<String, Profile>,
   pub events: Vec<Event>,
   /// Events before this index are built in and never saved again.
   pub seeded: usize,
   /// How many events after the built-in ones are in storage.
   pub saved:  usize,
   /// Slot of the oldest saved chunk.
   pub head:   usize,
}

impl Book {
   fn name(&self, id: &str) -> String {
      let p = self.users.get(id);
      p.and_then(|p| p.g.clone().or_else(|| p.u.clone()))
         .unwrap_or_else(|| id.to_owned())
   }

   fn push(&mut self, at: u64, id: &str, kind: &str, b: Option<String>, a: Option<String>) {
      let n = self.name(id);
      self.events.push(Event {
         at,
         u: id.to_owned(),
         n,
         k: kind.to_owned(),
         b,
         a,
         r: None,
         o: false,
         x: false,
      });
   }

   /// Records what changed about a friend. Returns whether anything did.
   pub fn observe(&mut self, user: &User, at: u64) -> bool {
      let Some(old) = self.users.get(&user.id).cloned() else {
         return false;
      };
      let mut new = old.clone();
      let mut changes = Vec::new();
      for (kind, slot, value) in [
         ("username", &mut new.u, &user.username),
         ("displayName", &mut new.g, &user.global_name),
         ("avatar", &mut new.a, &user.avatar),
      ] {
         if let Some(value) = value {
            if slot != value {
               changes.push((kind, std::mem::replace(slot, value.clone()), value.clone()));
            }
         }
      }
      if changes.is_empty() {
         return false;
      }
      self.users.insert(user.id.clone(), new);
      for (kind, b, a) in changes {
         self.push(at, &user.id, kind, b, a);
      }
      true
   }

   pub fn observe_bio(&mut self, id: &str, bio: &str, at: u64) -> bool {
      let Some(p) = self.users.get_mut(id) else {
         return false;
      };
      let old = p.b.replace(bio.to_owned());
      match old {
         Some(old) if old == bio => false,
         Some(old) => {
            self.push(at, id, "bio", Some(old), Some(bio.to_owned()));
            true
         },
         None => true,
      }
   }

   pub fn add_friend(&mut self, user: &User, at: u64) {
      if self.users.contains_key(&user.id) {
         return;
      }
      self.users.insert(user.id.clone(), Profile {
         u: user.username.clone().flatten(),
         g: user.global_name.clone().flatten(),
         a: user.avatar.clone().flatten(),
         b: None,
      });
      let name = user.username.clone().flatten();
      self.push(at, &user.id, "friendAdded", None, name);
   }

   pub fn remove_friend(&mut self, id: &str, at: u64) -> bool {
      if !self.users.contains_key(id) {
         return false;
      }
      let name = self.users.get(id).and_then(|p| p.u.clone());
      let deleted = name.as_deref().is_some_and(is_deleted_name) || is_deleted_name(&self.name(id));
      self.push(at, id, "unfriended", None, name);
      if deleted {
         self.explain(id, at, "deleted");
      }
      self.users.remove(id);
      true
   }

   /// Blocking someone also ends the friendship, sometimes in a message before.
   pub fn block(&mut self, id: &str, at: u64) -> bool {
      if !self.remove_friend(id, at)
         && !self.events[self.seeded..]
            .iter()
            .any(|e| e.u == id && e.k == "unfriended" && at.saturating_sub(e.at) < 5_000)
      {
         return false;
      }
      self.change(
         |e| e.u == id && e.k == "unfriended",
         |e| {
            e.k = "youRemoved".to_owned();
            e.r = None;
            e.x = true;
         },
      )
   }

   /// Changes the newest saved event that `find` accepts.
   fn change(&mut self, find: impl Fn(&Event) -> bool, edit: impl FnOnce(&mut Event)) -> bool {
      let Some(i) = self.events[self.seeded..].iter().rposition(find) else {
         return false;
      };
      edit(&mut self.events[self.seeded + i]);
      self.saved = self.saved.min(i);
      true
   }

   pub fn explain(&mut self, id: &str, at: u64, reason: &str) -> bool {
      self.change(
         |e| e.u == id && e.at == at && e.k == "unfriended",
         |e| e.r = Some(reason.to_owned()),
      )
   }

   /// The newest goodbye without a reason, except those in `skip`.
   pub fn unexplained(&self, skip: &[(String, u64)]) -> Option<(String, u64)> {
      self.events[self.seeded..]
         .iter()
         .rev()
         .filter(|e| e.k == "unfriended" && e.r.is_none())
         .map(|e| (e.u.clone(), e.at))
         .find(|e| !skip.contains(e))
   }

   /// `user` without what they are known to have changed after `since`.
   fn without_old(&self, user: &User, since: u64) -> User {
      let mut user = user.clone();
      for (kind, value) in [
         ("username", &mut user.username),
         ("displayName", &mut user.global_name),
         ("avatar", &mut user.avatar),
      ] {
         if self
            .events
            .iter()
            .any(|e| e.at >= since && e.u == user.id && e.k == kind && Some(&e.b) == value.as_ref())
         {
            *value = None;
         }
      }
      user
   }

   /// Applies the friend list of a new connection: changes made while Discord
   /// was closed.
   ///
   /// Phencord tells a restarted plugin again what Discord said on connecting,
   /// which may be older than what is known. `since` is when this connection
   /// was first heard of, if it is not a new one.
   pub fn sync(&mut self, friends: &[User], at: u64, since: Option<u64>) -> bool {
      // An empty list after there were friends is a bad payload, not 100
      // goodbyes.
      if friends.is_empty() && !self.users.is_empty() {
         return false;
      }
      let before = self.events.len();
      let gone: Vec<String> = self
         .users
         .keys()
         .filter(|id| !friends.iter().any(|f| f.id == **id))
         .cloned()
         .collect();
      for id in gone {
         self.remove_friend(&id, at);
         self.change(|e| e.u == id && e.k == "unfriended", |e| e.o = true);
      }
      for f in friends {
         if self.users.contains_key(&f.id) {
            match since {
               Some(since) => self.observe(&self.without_old(f, since), at),
               None => self.observe(f, at),
            };
         } else {
            self.add_friend(f, at);
         }
      }
      self.events.len() != before
   }

   /// Takes the saved chunks `(slot, events)`. The slots form a ring, whose
   /// oldest chunk is overwritten once all are full.
   pub fn restore(&mut self, mut chunks: Vec<(usize, Vec<Event>)>) {
      chunks.retain(|(_, c)| !c.is_empty());
      if chunks.len() == MAX_CHUNKS {
         let newest = chunks
            .iter()
            .find(|(_, c)| c.len() < PER_CHUNK)
            .or_else(|| chunks.iter().max_by_key(|(_, c)| c.last().map(|e| e.at)))
            .map_or(0, |(slot, _)| *slot);
         self.head = (newest + 1) % MAX_CHUNKS;
      }
      let head = self.head;
      chunks.sort_by_key(|(slot, _)| (slot + MAX_CHUNKS - head) % MAX_CHUNKS);
      self.events.extend(chunks.into_iter().flat_map(|(_, c)| c));
      self.saved = self.events.len() - self.seeded;
   }

   /// Every chunk with events that are not saved yet: `(slot, json)`. Call
   /// [`Self::mark_saved`] once they are stored.
   pub fn unsaved_chunks(&mut self) -> Vec<(usize, String)> {
      while self.events.len() - self.seeded > MAX_CHUNKS * PER_CHUNK {
         self.events.drain(self.seeded..self.seeded + PER_CHUNK);
         self.saved = self.saved.saturating_sub(PER_CHUNK);
         self.head = (self.head + 1) % MAX_CHUNKS;
      }
      let new = &self.events[self.seeded..];
      if self.saved >= new.len() {
         return Vec::new();
      }
      new.chunks(PER_CHUNK)
         .enumerate()
         .skip(self.saved / PER_CHUNK)
         .filter_map(|(i, c)| Some(((self.head + i) % MAX_CHUNKS, serde_json::to_string(c).ok()?)))
         .collect()
   }

   pub fn mark_saved(&mut self) {
      self.saved = self.events.len() - self.seeded;
   }
}
