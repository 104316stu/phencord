//! What `mentionAvatars` knows about people and roles. Messages bring most of
//! it, Discord's store is asked for the rest, once for everything.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use phencord_sdk::{
   BoundedCache,
   HostError,
   StoreQuery,
   StoreSnapshotEntry,
   mentions::Mention,
};

use crate::payload::{
   MemberEvent,
   WireMember,
   WireRole,
   WireUser,
};

const MAX_PEOPLE: usize = 4_096;
const MAX_ROLES: usize = 2_048;
const MAX_ASKED: usize = 8_192;
/// As much as the host takes at once.
const MAX_QUERIES: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picture {
   /// The name of a picture the host can show.
   Named(String),
   Emoji(String),
}

#[derive(Debug)]
struct Person {
   names:   [Option<String>; 2],
   picture: Picture,
}

#[derive(Debug)]
struct Role {
   name:    String,
   picture: Picture,
}

#[derive(Debug)]
pub struct Known {
   people:  BoundedCache<Person>,
   /// The names of people on a server, none for those without one of their own.
   nicks:   BoundedCache<Option<String>>,
   /// Those with an icon.
   roles:   BoundedCache<Role>,
   asked:   BTreeSet<String>,
   pending: BTreeMap<u64, Vec<StoreQuery>>,
}

impl Default for Known {
   fn default() -> Self {
      Self {
         people:  BoundedCache::new(MAX_PEOPLE),
         nicks:   BoundedCache::new(MAX_PEOPLE),
         roles:   BoundedCache::new(MAX_ROLES),
         asked:   BTreeSet::new(),
         pending: BTreeMap::new(),
      }
   }
}

fn member(guild: &str, id: &str) -> String {
   format!("{guild}/{id}")
}

impl Known {
   pub fn meet(&mut self, user: WireUser) {
      let Some(id) = user.id else {
         return;
      };
      let picture = match user.avatar {
         Some(hash) => format!("avatar:{id}/{hash}"),
         None => format!("avatar:{id}"),
      };
      self.people.insert(id, Person {
         names:   [user.global_name, user.username],
         picture: Picture::Named(picture),
      });
   }

   pub fn meet_role(&mut self, role: WireRole) {
      let Some(id) = role.id else {
         return;
      };
      let icon = role.icon.map(|hash| format!("role-icon:{id}/{hash}"));
      let emoji = role.unicode_emoji.map(Picture::Emoji);
      match icon.map(Picture::Named).or(emoji) {
         Some(picture) => {
            let name = role.name.unwrap_or_default();
            self.roles.insert(id, Role { name, picture });
         },
         None => {
            self.roles.remove(&id);
         },
      }
   }

   /// Somebody may have a new name on a server. True if that name matters.
   pub fn rename(&mut self, event: MemberEvent) -> bool {
      let who = event.user.id.map(|id| member(&event.guild_id, &id));
      let nick = who.and_then(|who| self.nicks.get_mut(&who));
      nick.is_some_and(|nick| std::mem::replace(nick, event.nick) != *nick)
   }

   fn is_called(&self, guild: Option<&str>, mention: &Mention, name: &str) -> bool {
      match mention {
         Mention::User(id) => {
            let person = self.people.get(id).map(|person| person.names.iter());
            let nick = guild.and_then(|guild| self.nicks.get(&member(guild, id)));
            let mut names = person.into_iter().flatten().chain(nick).flatten();
            names.any(|known| known == name)
         },
         Mention::Role(id) => self.roles.get(id).is_some_and(|role| role.name == name),
         Mention::Everyone => matches!(name, "everyone" | "here"),
      }
   }

   /// The only one with this name among `mentions`.
   pub fn by_name<'m>(
      &self,
      guild: Option<&str>,
      mentions: &'m [Mention],
      name: &str,
   ) -> Option<&'m Mention> {
      let mut called = mentions
         .iter()
         .filter(|mention| self.is_called(guild, mention, name));
      let first = called.next()?;
      called.all(|mention| mention == first).then_some(first)
   }

   /// Whether somebody is called `name`, or may have a name here that nobody
   /// has told yet.
   pub fn may_be(&self, guild: Option<&str>, mention: &Mention, name: &str) -> bool {
      let all_told = match (guild, mention) {
         (Some(guild), Mention::User(id)) => {
            self.people.contains_key(id) && self.nicks.contains_key(&member(guild, id))
         },
         _ => false,
      };
      !all_told || self.is_called(guild, mention, name)
   }

   pub fn picture(&self, mention: &Mention) -> Option<&Picture> {
      match mention {
         Mention::User(id) => self.people.get(id).map(|person| &person.picture),
         Mention::Role(id) => self.roles.get(id).map(|role| &role.picture),
         Mention::Everyone => None,
      }
   }

   /// Asks the store for what it was not asked before.
   pub fn ask(
      &mut self,
      queries: impl IntoIterator<Item = StoreQuery>,
      read: impl FnOnce(&[StoreQuery]) -> Result<u64, HostError>,
   ) {
      let mut names = Vec::new();
      let mut open = Vec::new();
      for query in queries {
         let name = format!("{query:?}");
         let new = !self.asked.contains(&name) && !names.contains(&name);
         if new && open.len() < MAX_QUERIES && self.asked.len() + open.len() < MAX_ASKED {
            names.push(name);
            open.push(query);
         }
      }
      if open.is_empty() {
         return;
      }
      if let Ok(request) = read(&open) {
         self.asked.extend(names);
         self.pending.insert(request, open);
      }
   }

   /// Takes the answer of the store. True if it was asked for.
   pub fn answer(&mut self, request: u64, entries: &[StoreSnapshotEntry]) -> bool {
      let Some(queries) = self.pending.remove(&request) else {
         return false;
      };
      for entry in entries {
         let query = queries.get(usize::from(entry.query_index));
         let (Some(query), Some(json)) = (query, entry.snapshot_json.as_deref()) else {
            continue;
         };
         match query {
            StoreQuery::User(id) => {
               if let Ok(user) = serde_json::from_str::<WireUser>(json) {
                  let id = Some(id.clone());
                  self.meet(WireUser { id, ..user });
               }
            },
            StoreQuery::Member(guild, id) => {
               if let Ok(known) = serde_json::from_str::<WireMember>(json) {
                  self.nicks.insert(member(guild, id), known.nick);
               }
            },
            _ => {
               let roles = serde_json::from_str::<Vec<WireRole>>(json);
               for role in roles.into_iter().flatten() {
                  self.meet_role(role);
               }
            },
         }
      }
      true
   }
}
