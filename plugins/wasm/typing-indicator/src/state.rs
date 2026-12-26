//! Bounded FIFO typing cache and zero-alloc count helpers for
//! `typingIndicator`.

#![forbid(unsafe_code)]

use std::collections::HashSet;

pub use crate::types::{
   Typer,
   TypingIndicatorMode,
   TypingIndicatorSettings,
   rail_element,
   row_element,
};
use crate::{
   gateway::{
      ChannelPayload,
      GuildPayload,
      MessageCreatePayload,
      ReadyPayload,
      RelationshipPayload,
      TypingStartPayload,
      UserPayload,
      parse_u64_id,
   },
   types::FifoMap,
};

pub(crate) const TYPING_WINDOW_MS: u64 = 10_000;
const MAX_ACTIVE_CHANNELS: usize = 512;
const MAX_CHANNEL_MAP: usize = 2048;
const MAX_GUILD_VIEWS: usize = 256;
const MAX_ID_SET: usize = 1024;
const MAX_TYP_PER_CHANNEL: usize = 16;

fn bound_set_insert(set: &mut HashSet<u64>, val: u64, max: usize) {
   if !set.contains(&val) && set.len() < max {
      set.insert(val);
   }
}

#[derive(Debug, Default)]
pub(crate) struct IndicatorCache {
   active_typers:   FifoMap<u64, Vec<Typer>>,
   /// The channel of a row in the list, by the number of the row.
   rows:            FifoMap<u64, u64>,
   avatars:         FifoMap<u64, String>,
   me:              u64,
   channel_guild:   FifoMap<u64, u64>,
   muted_channels:  HashSet<u64>,
   muted_guilds:    HashSet<u64>,
   blocked_users:   HashSet<u64>,
   ignored_users:   HashSet<u64>,
   channel_views:   FifoMap<u64, u64>,
   guild_views:     FifoMap<u64, u64>,
   /// Guild whose channel list was last laid out (`0` before any channel list
   /// has been observed).
   visible_guild:   u64,
   current_channel: u64,
}

impl IndicatorCache {
   pub(crate) fn clear_all(&mut self) {
      self.active_typers.clear();
      self.rows.clear();
      self.avatars.clear();
      self.me = 0;
      self.channel_guild.clear();
      self.muted_channels.clear();
      self.muted_guilds.clear();
      self.blocked_users.clear();
      self.ignored_users.clear();
      self.channel_views.clear();
      self.guild_views.clear();
      self.visible_guild = 0;
      self.current_channel = 0;
   }

   pub(crate) fn current_channel(&self) -> u64 {
      self.current_channel
   }

   pub(crate) fn set_current_channel(&mut self, channel_id: u64) -> u64 {
      std::mem::replace(&mut self.current_channel, channel_id)
   }

   pub(crate) fn has_active_typers(&self, now_ms: u64) -> bool {
      self.active_typers.map.values().any(|list| {
         list
            .iter()
            .any(|t| now_ms.saturating_sub(t.since_ms) < TYPING_WINDOW_MS)
      })
   }

   pub(crate) fn has_typers_in(&self, channel: u64, now_ms: u64) -> bool {
      channel != 0
         && self.active_typers.get(&channel).is_some_and(|list| {
            list
               .iter()
               .any(|t| now_ms.saturating_sub(t.since_ms) < TYPING_WINDOW_MS)
         })
   }

   pub(crate) fn record_channel_view(&mut self, channel_id: u64, view_id: u64) {
      if channel_id != 0 && view_id != 0 {
         self
            .channel_views
            .insert(channel_id, view_id, MAX_CHANNEL_MAP);
      }
   }

   pub(crate) fn record_guild_view(&mut self, guild_id: u64, view_id: u64) {
      if guild_id != 0 && view_id != 0 {
         self.guild_views.insert(guild_id, view_id, MAX_GUILD_VIEWS);
      }
   }

   pub(crate) fn tracked_channel_view(&self, channel_id: u64) -> Option<u64> {
      self.channel_views.get(&channel_id).copied()
   }

   pub(crate) fn tracked_guild_view_for_channel(&self, channel_id: u64) -> Option<u64> {
      let gid = self.channel_guild.get(&channel_id)?;
      self.guild_views.get(gid).copied()
   }

   pub(crate) fn note_visible_channel_guild(&mut self, channel_id: u64) {
      if let Some(&gid) = self.channel_guild.get(&channel_id) {
         self.visible_guild = gid;
      }
   }

   /// Whether a typing change in `channel_id` still needs a full window refresh
   /// when its channel view was not notified: true if no channel list has been
   /// laid out yet or if `channel_id` belongs to the currently open guild.
   pub(crate) fn channel_needs_refresh(&self, channel_id: u64) -> bool {
      self.visible_guild == 0
         || self
            .channel_guild
            .get(&channel_id)
            .is_none_or(|&gid| gid == self.visible_guild)
   }

   /// Notes which channel a row shows. Returns `Some(previous)` when the
   /// mapping changed.
   pub(crate) fn learn_row(&mut self, row: u64, channel: u64) -> Option<Option<u64>> {
      let prev = self.rows.get(&row).copied();
      if prev == Some(channel) {
         return None;
      }
      self.rows.insert(row, channel, MAX_CHANNEL_MAP);
      Some(prev)
   }

   pub(crate) fn channel_of_row(&self, row: u64) -> Option<u64> {
      self.rows.get(&row).copied()
   }

   /// Who types in this channel and may be shown.
   pub(crate) fn visible_typers(
      &self,
      channel: u64,
      now_ms: u64,
      settings: &TypingIndicatorSettings,
   ) -> Vec<&Typer> {
      let muted = self.muted_channels.contains(&channel)
         || self
            .channel_guild
            .get(&channel)
            .is_some_and(|guild| self.muted_guilds.contains(guild));
      if (muted && !settings.include_muted_channels)
         || (self.current_channel == channel && !settings.include_current_channel)
      {
         return Vec::new();
      }
      self
         .active_typers
         .get(&channel)
         .into_iter()
         .flatten()
         .filter(|t| {
            now_ms.saturating_sub(t.since_ms) < TYPING_WINDOW_MS
               && (settings.include_blocked_users || !self.blocked_users.contains(&t.user))
               && (settings.include_ignored_users || !self.ignored_users.contains(&t.user))
         })
         .collect()
   }

   pub(crate) fn is_typing_in_guild(
      &self,
      guild: u64,
      now_ms: u64,
      settings: &TypingIndicatorSettings,
   ) -> bool {
      self.active_typers.map.keys().any(|channel| {
         self.channel_guild.get(channel) == Some(&guild)
            && !self.visible_typers(*channel, now_ms, settings).is_empty()
      })
   }

   /// Forgets everybody whose time is over. Returns how long the next one has,
   /// if somebody is left.
   pub(crate) fn expire(&mut self, now_ms: u64) -> Option<u64> {
      let mut next = None::<u64>;
      let over: Vec<u64> = self
         .active_typers
         .map
         .iter_mut()
         .filter_map(|(channel, typers)| {
            typers.retain(|t| now_ms.saturating_sub(t.since_ms) < TYPING_WINDOW_MS);
            for t in typers.iter() {
               let left = TYPING_WINDOW_MS - now_ms.saturating_sub(t.since_ms);
               next = Some(next.map_or(left, |n| n.min(left)));
            }
            typers.is_empty().then_some(*channel)
         })
         .collect();
      for channel in over {
         self.active_typers.remove(&channel);
      }
      next
   }

   fn ingest_user(&mut self, user: &UserPayload) {
      if let (Some(id), Some(avatar)) = (parse_u64_id(user.id.as_deref()), &user.avatar) {
         self.avatars.insert(id, avatar.clone(), MAX_ID_SET);
      }
   }

   pub(crate) fn ingest_ready(&mut self, ready: &ReadyPayload) {
      let me = ready.user.as_ref().and_then(|u| u.id.as_deref());
      self.me = parse_u64_id(me).unwrap_or(0);
      for user in ready.users.iter().flatten() {
         self.ingest_user(user);
      }
      if let Some(guilds) = &ready.guilds {
         for g in guilds {
            self.ingest_guild(g);
         }
      }
      if let Some(rels) = &ready.relationships {
         self.blocked_users.clear();
         self.ignored_users.clear();
         for r in rels {
            self.ingest_relationship(r);
         }
      }
      if let Some(entries) = ready
         .user_guild_settings
         .as_ref()
         .and_then(|s| s.entries.as_ref())
      {
         for entry in entries {
            if entry.muted == Some(true) {
               if let Some(gid) = parse_u64_id(entry.guild_id.as_deref()) {
                  bound_set_insert(&mut self.muted_guilds, gid, MAX_ID_SET);
               }
            }
            if let Some(overrides) = &entry.channel_overrides {
               for ov in overrides {
                  if ov.muted == Some(true) {
                     if let Some(cid) = parse_u64_id(ov.channel_id.as_deref()) {
                        bound_set_insert(&mut self.muted_channels, cid, MAX_ID_SET);
                     }
                  }
               }
            }
         }
      }
   }

   pub(crate) fn ingest_guild(&mut self, guild: &GuildPayload) {
      let Some(gid) = parse_u64_id(guild.id.as_deref()) else {
         return;
      };
      if let Some(channels) = &guild.channels {
         for ch in channels {
            self.record_channel(ch, Some(gid));
         }
      }
   }

   pub(crate) fn record_channel(&mut self, ch: &ChannelPayload, fallback_gid: Option<u64>) {
      if let (Some(cid), Some(gid)) = (
         parse_u64_id(ch.id.as_deref()),
         parse_u64_id(ch.guild_id.as_deref()).or(fallback_gid),
      ) {
         self.channel_guild.insert(cid, gid, MAX_CHANNEL_MAP);
      }
   }

   pub(crate) fn remove_channel(&mut self, cid: u64) {
      self.active_typers.remove(&cid);
      self.channel_views.remove(&cid);
      self.channel_guild.remove(&cid);
   }

   pub(crate) fn ingest_relationship(&mut self, rel: &RelationshipPayload) {
      let Some(uid) = parse_u64_id(rel.user_id.as_deref().or(rel.id.as_deref())) else {
         return;
      };
      if rel.kind == Some(2) {
         bound_set_insert(&mut self.blocked_users, uid, MAX_ID_SET);
      } else {
         self.blocked_users.remove(&uid);
      }
      if rel.user_ignored == Some(true) {
         bound_set_insert(&mut self.ignored_users, uid, MAX_ID_SET);
      } else {
         self.ignored_users.remove(&uid);
      }
   }

   pub(crate) fn remove_relationship(&mut self, rel: &RelationshipPayload) {
      if let Some(uid) = parse_u64_id(rel.user_id.as_deref().or(rel.id.as_deref())) {
         self.blocked_users.remove(&uid);
         self.ignored_users.remove(&uid);
      }
   }

   pub(crate) fn record_typing_start(
      &mut self,
      payload: &TypingStartPayload,
      now_ms: u64,
   ) -> Option<u64> {
      let cid = parse_u64_id(payload.channel_id.as_deref())?;
      let uid = parse_u64_id(payload.user_id.as_deref())?;
      if let Some(gid) = parse_u64_id(payload.guild_id.as_deref()) {
         self.channel_guild.insert(cid, gid, MAX_CHANNEL_MAP);
      }
      if uid == self.me {
         return None;
      }
      if let Some(user) = payload.member.as_ref().and_then(|m| m.user.as_ref()) {
         self.ingest_user(user);
      }
      let list = self
         .active_typers
         .entry_or_default(cid, MAX_ACTIVE_CHANNELS);
      list.retain(|t| now_ms.saturating_sub(t.since_ms) < TYPING_WINDOW_MS);
      if let Some(known) = list.iter_mut().find(|t| t.user == uid) {
         // Discord repeats this while somebody types, nothing new to draw.
         known.since_ms = now_ms;
         return None;
      }
      if list.len() < MAX_TYP_PER_CHANNEL {
         list.push(Typer {
            user:     uid,
            avatar:   self.avatars.get(&uid).cloned(),
            since_ms: now_ms,
         });
      }
      Some(cid)
   }

   pub(crate) fn clear_typer_on_message(&mut self, msg: &MessageCreatePayload) -> Option<u64> {
      let cid = parse_u64_id(msg.channel_id.as_deref())?;
      let uid = parse_u64_id(msg.author.as_ref().and_then(|a| a.id.as_deref()))?;
      let list = self.active_typers.get_mut(&cid)?;
      let before = list.len();
      list.retain(|t| t.user != uid);
      let changed = list.len() != before;
      if list.is_empty() {
         self.active_typers.remove(&cid);
      }
      changed.then_some(cid)
   }
}
