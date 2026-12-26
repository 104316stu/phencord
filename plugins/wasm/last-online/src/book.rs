//! Who is online, and when everybody else last was.
use std::collections::{
   BTreeMap,
   BTreeSet,
};

use serde::{
   Deserialize,
   Deserializer,
};

/// Friends and people with a direct message are kept before all others.
pub const MAX_PEOPLE: usize = 1000;
const MAX_ONLINE: usize = 4 * MAX_PEOPLE;

fn id<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
   #[derive(Deserialize)]
   #[serde(untagged)]
   enum Id {
      Number(u64),
      Text(String),
      Other(serde::de::IgnoredAny),
   }
   Ok(match Option::<Id>::deserialize(d)? {
      Some(Id::Number(n)) => n,
      Some(Id::Text(s)) => s.parse().unwrap_or(0),
      _ => 0,
   })
}

#[derive(Deserialize)]
pub struct Id(#[serde(deserialize_with = "id")] pub u64);
#[derive(Default, Deserialize)]
pub struct User {
   #[serde(default, deserialize_with = "id")]
   pub id: u64,
}
#[derive(Deserialize)]
pub struct Ready {
   #[serde(default)]
   pub user:             User,
   #[serde(default)]
   pub relationships:    Vec<Relationship>,
   #[serde(default)]
   pub private_channels: Vec<Channel>,
}
#[derive(Deserialize)]
pub struct Relationship {
   #[serde(default, deserialize_with = "id")]
   pub id:   u64,
   #[serde(rename = "type", default)]
   pub kind: Option<u8>,
}
#[derive(Deserialize)]
pub struct Channel {
   #[serde(default, deserialize_with = "id")]
   pub id:            u64,
   #[serde(rename = "type", default)]
   pub kind:          Option<u8>,
   #[serde(default)]
   pub recipient_ids: Vec<Id>,
   #[serde(default)]
   pub recipients:    Vec<User>,
}
#[derive(Deserialize)]
pub struct Presence {
   #[serde(default)]
   pub user:    Option<User>,
   /// In place of `user` in `READY_SUPPLEMENTAL`.
   #[serde(default, deserialize_with = "id")]
   pub user_id: u64,
   #[serde(default)]
   pub status:  Option<String>,
}
impl Presence {
   pub fn person(&self) -> u64 {
      self.user.as_ref().map_or(self.user_id, |u| u.id)
   }
   fn is_online(&self) -> bool {
      self
         .status
         .as_deref()
         .is_some_and(|s| s != "offline" && s != "invisible")
   }
}
#[derive(Default, Deserialize)]
pub struct Merged {
   #[serde(default)]
   pub friends: Vec<Presence>,
   #[serde(default)]
   pub guilds:  Vec<Vec<Presence>>,
}
#[derive(Deserialize)]
pub struct Supplemental {
   #[serde(default)]
   pub merged_presences: Option<Merged>,
}

#[derive(Debug, Default)]
pub struct Book {
   me:        u64,
   /// Seconds since 1970 at which somebody was last seen online.
   last:      BTreeMap<u64, u64>,
   online:    BTreeSet<u64>,
   known:     BTreeSet<u64>,
   /// People by the channel of their direct messages.
   dms:       BTreeMap<u64, u64>,
   /// Whether Discord has told who is online.
   pub told:  bool,
   pub dirty: bool,
   /// When Discord last told something, in seconds.
   pub heard: u64,
}

impl Book {
   /// Those saved without a time were online when `alive` was saved.
   pub fn load(saved: &str, alive: u64) -> Self {
      let last = saved
         .lines()
         .filter_map(|line| {
            let (person, at) = line.split_once(' ')?;
            let at = at.parse().ok()?;
            Some((person.parse().ok()?, if at == 0 { alive } else { at }))
         })
         .filter(|&(_, at)| at != 0)
         .take(MAX_PEOPLE)
         .collect();
      Self {
         last,
         ..Self::default()
      }
   }

   pub fn save(&self) -> String {
      use std::fmt::Write;
      let mut out = String::with_capacity(self.last.len() * 32);
      for (person, at) in &self.last {
         let at = if self.online.contains(person) { 0 } else { *at };
         let _ = writeln!(out, "{person} {at}");
      }
      out
   }

   pub fn anyone_online(&self) -> bool {
      !self.online.is_empty()
   }

   pub fn ready(&mut self, ready: &Ready) {
      self.me = ready.user.id;
      self.known = ready
         .relationships
         .iter()
         .filter(|r| r.kind == Some(1))
         .map(|r| r.id)
         .collect();
      self.dms.clear();
      for channel in &ready.private_channels {
         self.channel(channel);
      }
   }

   pub fn channel(&mut self, channel: &Channel) {
      if channel.kind != Some(1) {
         return;
      }
      let person = channel
         .recipient_ids
         .first()
         .map(|id| id.0)
         .or_else(|| channel.recipients.first().map(|u| u.id));
      if let Some(person) = person.filter(|&p| p != 0) {
         self.dms.insert(channel.id, person);
         self.known.insert(person);
      }
   }

   pub fn friend(&mut self, new: &Relationship) {
      if new.kind == Some(1) {
         self.known.insert(new.id);
      }
   }

   /// Everybody who is online now. The others were until the connection before
   /// this one was last heard.
   pub fn supplemental(&mut self, presences: &Merged, now: u64) {
      let before = std::mem::take(&mut self.online);
      let until = if self.heard == 0 { now } else { self.heard };
      for presence in presences
         .friends
         .iter()
         .chain(presences.guilds.iter().flatten())
      {
         if presence.is_online() {
            self.came(presence.person(), now);
         }
      }
      for person in before {
         if !self.online.contains(&person) {
            self.last.insert(person, until);
         }
      }
      self.told = true;
      self.dirty = true;
      self.make_room();
   }

   /// Whether somebody with a row of their own came or went.
   pub fn presence(&mut self, presence: &Presence, now: u64) -> bool {
      let person = presence.person();
      if presence.status.is_none() {
         return false;
      }
      let changed = if presence.is_online() {
         self.came(person, now)
      } else if self.online.remove(&person) {
         self.last.insert(person, now);
         true
      } else {
         // Also told when somebody offline changes their picture.
         false
      };
      if changed {
         self.dirty = true;
         self.make_room();
      }
      changed && self.known.contains(&person)
   }

   fn came(&mut self, person: u64, now: u64) -> bool {
      if person == 0
         || person == self.me
         || self.online.len() >= MAX_ONLINE && !self.known.contains(&person)
      {
         return false;
      }
      // Strangers are only noted once they go.
      if self.known.contains(&person) || self.last.contains_key(&person) {
         self.last.insert(person, now);
      }
      self.online.insert(person)
   }

   fn make_room(&mut self) {
      let extra = self.last.len().saturating_sub(MAX_PEOPLE);
      let rank =
         |(&p, &at): (&u64, &u64)| (self.known.contains(&p), self.online.contains(&p), at, p);
      let gone: Vec<u64> = match extra {
         0 => return,
         1 => {
            self
               .last
               .iter()
               .map(rank)
               .min()
               .into_iter()
               .map(|r| r.3)
               .collect()
         },
         _ => {
            let mut all: Vec<_> = self.last.iter().map(rank).collect();
            all.sort_unstable();
            all.into_iter().take(extra).map(|r| r.3).collect()
         },
      };
      for person in gone {
         self.last.remove(&person);
      }
   }

   pub fn at_the_other_end(&self, channel: u64) -> Option<u64> {
      self.dms.get(&channel).copied()
   }

   /// When `person` was last online, unless they are now.
   pub fn last_online(&self, person: u64) -> Option<u64> {
      if !self.told || self.online.contains(&person) {
         return None;
      }
      self.last.get(&person).copied()
   }
}

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// What to show for somebody gone for `secs`, and for how many seconds more.
pub fn ago(secs: u64) -> (String, u64) {
   let (unit, name) = match secs {
      0..MINUTE => return ("Online just now".to_owned(), MINUTE - secs),
      MINUTE..HOUR => (MINUTE, "m"),
      HOUR..DAY => (HOUR, "h"),
      _ => (DAY, "d"),
   };
   (
      format!("Online {}{name} ago", secs / unit),
      unit - secs % unit,
   )
}
