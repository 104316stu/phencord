//! Bounded affinity tracking, ranking, and formatting for
//! `implicitRelationships`.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   BTreeSet,
   VecDeque,
};

#[path = "model_view.rs"] mod view;
pub use view::extract_user_id_from_node;

use crate::parse::{
   ChannelPayload,
   GuildPayload,
   MessagePayload,
   ReadyPayload,
   RelationshipPayload,
   RelationshipRemovePayload,
   UserPayload,
   is_valid_snowflake,
   user_display_name,
};

pub const MAX_TRACKED_USERS: usize = 1024;
pub const MAX_RELATIONSHIPS: usize = 2048;
pub const MAX_DM_CHANNELS: usize = 512;
pub const MAX_SHARED_GUILDS_PER_USER: usize = 64;
const MAX_COUNTER: u32 = 10_000;
/// What fits into the two lines of a toast with the count of the others.
const MAX_REPORT_CHARS: usize = 50;

const WEIGHT_DM_CHANNEL: u32 = 50;
const WEIGHT_GROUP_DM: u32 = 20;
const WEIGHT_SHARED_GUILD: u32 = 10;
const WEIGHT_DM_MESSAGE: u32 = 15;
const WEIGHT_GUILD_MESSAGE: u32 = 3;
const WEIGHT_MENTION: u32 = 12;

const REL_FRIEND: u8 = 1;
const REL_BLOCKED: u8 = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AffinitySignals {
   pub dm_channels:    u32,
   pub group_dms:      u32,
   pub shared_guilds:  BTreeSet<String>,
   pub dm_messages:    u32,
   pub guild_messages: u32,
   pub mentions:       u32,
}

impl AffinitySignals {
   pub fn score(&self) -> u32 {
      self
         .dm_channels
         .saturating_mul(WEIGHT_DM_CHANNEL)
         .saturating_add(self.group_dms.saturating_mul(WEIGHT_GROUP_DM))
         .saturating_add(
            u32::try_from(self.shared_guilds.len())
               .unwrap_or(u32::MAX)
               .saturating_mul(WEIGHT_SHARED_GUILD),
         )
         .saturating_add(self.dm_messages.saturating_mul(WEIGHT_DM_MESSAGE))
         .saturating_add(self.guild_messages.saturating_mul(WEIGHT_GUILD_MESSAGE))
         .saturating_add(self.mentions.saturating_mul(WEIGHT_MENTION))
   }

   /// Whether there is more to it than a server both are in.
   fn in_touch(&self) -> bool {
      [
         self.dm_channels,
         self.group_dms,
         self.dm_messages,
         self.guild_messages,
         self.mentions,
      ]
      .iter()
      .any(|&count| count > 0)
   }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImplicitContact {
   pub user_id:      String,
   pub display_name: String,
   pub score:        u32,
}

#[derive(Debug, Default)]
pub struct AffinityTracker {
   self_user_id:  Option<String>,
   user_names:    BTreeMap<String, String>,
   name_order:    VecDeque<String>,
   relationships: BTreeMap<String, u8>,
   rel_order:     VecDeque<String>,
   dm_channels:   BTreeMap<String, Vec<String>>,
   dm_order:      VecDeque<String>,
   signals:       BTreeMap<String, AffinitySignals>,
   signal_order:  VecDeque<String>,
}

impl AffinityTracker {
   pub fn clear(&mut self) {
      self.self_user_id = None;
      self.user_names.clear();
      self.name_order.clear();
      self.relationships.clear();
      self.rel_order.clear();
      self.dm_channels.clear();
      self.dm_order.clear();
      self.signals.clear();
      self.signal_order.clear();
   }

   pub fn set_self_user_id(&mut self, id: Option<&str>) {
      if let Some(valid) = id.filter(|s| is_valid_snowflake(s)) {
         self.self_user_id = Some(valid.to_owned());
      }
   }

   pub fn tracked_signal_count(&self) -> usize {
      self.signals.len()
   }

   pub fn relationship_count(&self) -> usize {
      self.relationships.len()
   }

   pub fn score_for(&self, user_id: &str) -> Option<u32> {
      if self.is_excluded(user_id) {
         return None;
      }
      let signals = self.signals.get(user_id)?;
      signals.in_touch().then(|| signals.score())
   }

   fn is_excluded(&self, user_id: &str) -> bool {
      if self.self_user_id.as_deref() == Some(user_id) {
         return true;
      }
      matches!(
         self.relationships.get(user_id).copied(),
         Some(REL_FRIEND | REL_BLOCKED)
      )
   }

   fn remember_user(&mut self, u: &UserPayload) -> Option<String> {
      let id = u.id.as_deref().filter(|s| is_valid_snowflake(s))?;
      if u.bot == Some(true) {
         return None;
      }
      if !self.is_excluded(id) || self.signals.contains_key(id) {
         if let Some(name) = user_display_name(u) {
            self.store_user_name(id, name);
         }
      }
      Some(id.to_owned())
   }

   fn store_user_name(&mut self, id: &str, name: String) {
      if !self.user_names.contains_key(id) {
         while self.name_order.len() >= MAX_TRACKED_USERS {
            self.evict_one_user_name();
         }
         self.name_order.push_back(id.to_owned());
      }
      self.user_names.insert(id.to_owned(), name);
   }

   fn remove_user_name(&mut self, id: &str) {
      if self.user_names.remove(id).is_some() {
         if let Some(pos) = self.name_order.iter().position(|existing| existing == id) {
            self.name_order.remove(pos);
         }
      }
   }

   fn lowest_priority_pos(&self, order: &VecDeque<String>) -> Option<usize> {
      let mut best_pos = None;
      let mut best_key = (true, true, u32::MAX);
      for (pos, uid) in order.iter().enumerate() {
         let key = self.signal_priority(uid);
         if best_pos.is_none() || key < best_key {
            best_pos = Some(pos);
            best_key = key;
         }
      }
      best_pos
   }

   fn evict_one_user_name(&mut self) {
      let pos = self
         .name_order
         .iter()
         .position(|uid| !self.signals.contains_key(uid))
         .or_else(|| self.lowest_priority_pos(&self.name_order));
      if let Some(idx) = pos {
         if let Some(oldest) = self.name_order.remove(idx) {
            self.user_names.remove(&oldest);
         }
      }
   }

   fn signal_priority(&self, uid: &str) -> (bool, bool, u32) {
      match self.signals.get(uid) {
         Some(sig) => {
            (
               !self.is_excluded(uid) && sig.in_touch(),
               sig.dm_channels > 0 || sig.group_dms > 0 || sig.dm_messages > 0,
               sig.score(),
            )
         },
         None => (false, false, 0),
      }
   }

   fn evict_one_signal(&mut self) {
      if let Some(pos) = self.lowest_priority_pos(&self.signal_order) {
         if let Some(victim) = self.signal_order.remove(pos) {
            self.signals.remove(&victim);
            self.remove_user_name(&victim);
         }
      }
   }

   fn set_relationship(&mut self, id: String, kind: u8) {
      if !self.relationships.contains_key(&id) {
         while self.rel_order.len() >= MAX_RELATIONSHIPS {
            if let Some(oldest) = self.rel_order.pop_front() {
               self.relationships.remove(&oldest);
            }
         }
         self.rel_order.push_back(id.clone());
      }
      self.relationships.insert(id, kind);
   }

   fn remove_relationship(&mut self, id: &str) {
      if self.relationships.remove(id).is_some() {
         if let Some(pos) = self.rel_order.iter().position(|existing| existing == id) {
            self.rel_order.remove(pos);
         }
      }
   }

   fn signals_mut(&mut self, user_id: &str) -> Option<&mut AffinitySignals> {
      if !is_valid_snowflake(user_id) || self.self_user_id.as_deref() == Some(user_id) {
         return None;
      }
      if !self.signals.contains_key(user_id) {
         if self.is_excluded(user_id) {
            return None;
         }
         while self.signal_order.len() >= MAX_TRACKED_USERS {
            self.evict_one_signal();
         }
         self.signal_order.push_back(user_id.to_owned());
      }
      Some(self.signals.entry(user_id.to_owned()).or_default())
   }

   pub(crate) fn apply_ready(&mut self, ready: &ReadyPayload, host_self_id: Option<&str>) {
      self.clear();
      let self_id = ready
         .user
         .as_ref()
         .and_then(|u| u.id.as_deref())
         .or(host_self_id);
      self.set_self_user_id(self_id);

      for rel in &ready.relationships {
         self.apply_relationship_add(rel);
      }
      for u in &ready.users {
         let _ = self.remember_user(u);
      }
      for ch in &ready.private_channels {
         self.apply_channel_create(ch);
      }
      for guild in &ready.guilds {
         self.apply_guild_create(guild);
      }
   }

   pub(crate) fn apply_relationship_add(&mut self, rel: &RelationshipPayload) {
      let Some(id) = rel
         .user_id
         .as_deref()
         .or(rel.id.as_deref())
         .filter(|s| is_valid_snowflake(s))
      else {
         return;
      };
      let Some(kind) = rel.kind else {
         return;
      };
      self.set_relationship(id.to_owned(), kind);
      if let Some(ref u) = rel.user {
         let _ = self.remember_user(u);
      }
   }

   pub(crate) fn apply_relationship_remove(&mut self, rel: &RelationshipRemovePayload) {
      let Some(id) = rel
         .user_id
         .as_deref()
         .or(rel.id.as_deref())
         .filter(|s| is_valid_snowflake(s))
      else {
         return;
      };
      self.remove_relationship(id);
   }

   pub(crate) fn apply_channel_create(&mut self, ch: &ChannelPayload) {
      let kind = ch.kind.unwrap_or(0);
      if kind != 1 && kind != 3 {
         return;
      }
      let Some(ch_id) = ch.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
         return;
      };
      if self.dm_channels.contains_key(ch_id) {
         return;
      }

      let mut recipients = Vec::new();
      for u in &ch.recipients {
         if let Some(uid) = self.remember_user(u) {
            if !recipients.contains(&uid) {
               recipients.push(uid);
            }
         }
      }
      for uid in &ch.recipient_ids {
         if is_valid_snowflake(uid) && !recipients.contains(uid) {
            recipients.push(uid.clone());
         }
      }

      while self.dm_order.len() >= MAX_DM_CHANNELS {
         if let Some(oldest) = self.dm_order.pop_front() {
            self.dm_channels.remove(&oldest);
         }
      }
      self.dm_order.push_back(ch_id.to_owned());

      for uid in &recipients {
         if let Some(sig) = self.signals_mut(uid) {
            if kind == 1 {
               sig.dm_channels = sig.dm_channels.saturating_add(1).min(MAX_COUNTER);
            } else {
               sig.group_dms = sig.group_dms.saturating_add(1).min(MAX_COUNTER);
            }
         }
      }
      self.dm_channels.insert(ch_id.to_owned(), recipients);
   }

   fn note_guild_user(&mut self, guild_id: &str, u: &UserPayload) {
      if u.bot == Some(true) {
         return;
      }
      let Some(uid) = u.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
         return;
      };
      let Some(sig) = self.signals.get_mut(uid) else {
         return;
      };
      if sig.shared_guilds.len() < MAX_SHARED_GUILDS_PER_USER {
         sig.shared_guilds.insert(guild_id.to_owned());
      }
      if let Some(name) = user_display_name(u) {
         self.store_user_name(uid, name);
      }
   }

   pub(crate) fn apply_guild_create(&mut self, guild: &GuildPayload) {
      if guild.unavailable == Some(true) {
         return;
      }
      let Some(guild_id) = guild.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
         return;
      };
      for member in &guild.members {
         if let Some(ref u) = member.user {
            self.note_guild_user(guild_id, u);
         }
      }
      for presence in &guild.presences {
         if let Some(ref u) = presence.user {
            self.note_guild_user(guild_id, u);
         }
      }
   }

   pub(crate) fn apply_message_create(&mut self, msg: &MessagePayload) {
      let is_dm = msg.guild_id.is_none();
      let author_id = msg.author.as_ref().and_then(|u| self.remember_user(u));
      let author_is_self =
         author_id.is_some() && author_id.as_deref() == self.self_user_id.as_deref();

      if let Some(ref uid) = author_id {
         if let Some(ref gid) = msg.guild_id {
            if is_valid_snowflake(gid) {
               if let Some(sig) = self.signals_mut(uid) {
                  if sig.shared_guilds.len() < MAX_SHARED_GUILDS_PER_USER {
                     sig.shared_guilds.insert(gid.clone());
                  }
                  sig.guild_messages = sig.guild_messages.saturating_add(1).min(MAX_COUNTER);
               }
            }
         } else if let Some(sig) = self.signals_mut(uid) {
            sig.dm_messages = sig.dm_messages.saturating_add(1).min(MAX_COUNTER);
         }
      }

      // Sending a DM message boosts affinity toward known DM recipients.
      if is_dm && author_is_self {
         if let Some(ref cid) = msg.channel_id {
            if let Some(recipients) = self.dm_channels.get(cid).cloned() {
               for uid in recipients {
                  if let Some(sig) = self.signals_mut(&uid) {
                     sig.dm_messages = sig.dm_messages.saturating_add(1).min(MAX_COUNTER);
                  }
               }
            }
         }
      }

      let mut mentioned_self = false;
      for m in &msg.mentions {
         if m.bot == Some(true) {
            continue;
         }
         let Some(mid) = m.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            continue;
         };
         if self.self_user_id.as_deref() == Some(mid) {
            mentioned_self = true;
         } else if author_is_self {
            if let Some(sig) = self.signals_mut(mid) {
               sig.mentions = sig.mentions.saturating_add(1).min(MAX_COUNTER);
               if let Some(name) = user_display_name(m) {
                  self.store_user_name(mid, name);
               }
            }
         }
      }
      if mentioned_self {
         if let Some(ref uid) = author_id {
            if let Some(sig) = self.signals_mut(uid) {
               sig.mentions = sig.mentions.saturating_add(1).min(MAX_COUNTER);
            }
         }
      }
   }
}
