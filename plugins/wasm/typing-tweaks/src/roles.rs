//! Bounded FIFO role/member display-name colour cache for `typingTweaks`.

#![forbid(unsafe_code)]

use std::{
   collections::{
      HashMap,
      VecDeque,
   },
   hash::Hash,
};

use crate::gateway::{
   GuildPayload,
   MemberPayload,
   ReadyPayload,
   RolePayload,
   UserPayload,
   parse_u64_id,
};

const MAX_MEMBER_CACHE: usize = 1024;
const MAX_GUILD_CACHE: usize = 256;
const MAX_ROLES_PER_GUILD: usize = 256;
const MAX_NAMES_PER_GUILD: usize = 256;
const MAX_NAME_BYTES: usize = 128;

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
   if text.len() <= max_bytes {
      return text;
   }
   let mut end = max_bytes;
   while end > 0 && !text.is_char_boundary(end) {
      end -= 1;
   }
   &text[..end]
}

#[derive(Debug)]
struct FifoMap<K, V> {
   map:   HashMap<K, V>,
   order: VecDeque<K>,
}

impl<K, V> Default for FifoMap<K, V> {
   fn default() -> Self {
      Self {
         map:   HashMap::new(),
         order: VecDeque::new(),
      }
   }
}

impl<K: Eq + Hash + Clone, V> FifoMap<K, V> {
   fn get(&self, k: &K) -> Option<&V> {
      self.map.get(k)
   }

   fn get_mut(&mut self, k: &K) -> Option<&mut V> {
      self.map.get_mut(k)
   }

   fn insert(&mut self, k: K, v: V, max: usize) {
      if !self.map.contains_key(&k) {
         while self.map.len() >= max {
            let Some(evict) = self.order.pop_front() else {
               break;
            };
            self.map.remove(&evict);
         }
         self.order.push_back(k.clone());
      }
      self.map.insert(k, v);
   }

   fn entry_or_default(&mut self, k: K, max: usize) -> &mut V
   where
      V: Default,
   {
      if !self.map.contains_key(&k) {
         while self.map.len() >= max {
            let Some(evict) = self.order.pop_front() else {
               break;
            };
            self.map.remove(&evict);
         }
         self.order.push_back(k.clone());
         self.map.insert(k.clone(), V::default());
      }
      self.map.entry(k).or_default()
   }

   fn remove(&mut self, k: &K) -> Option<V> {
      let removed = self.map.remove(k)?;
      self.order.retain(|existing| existing != k);
      Some(removed)
   }

   fn retain(&mut self, mut f: impl FnMut(&K, &mut V) -> bool) {
      self.map.retain(|k, v| f(k, v));
      self.order.retain(|k| self.map.contains_key(k));
   }

   fn clear(&mut self) {
      self.map.clear();
      self.order.clear();
   }
}

#[derive(Debug)]
struct KnownUser {
   username:    String,
   global_name: Option<String>,
   avatar:      Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct RoleColorCache {
   user_names:   FifoMap<u64, KnownUser>,
   guild_roles:  FifoMap<u64, FifoMap<u64, (i64, u32)>>,
   member_roles: FifoMap<(u64, u64), (Option<String>, Vec<u64>)>,
   name_colors:  FifoMap<u64, FifoMap<String, u32>>,
}

impl RoleColorCache {
   pub(crate) fn clear_all(&mut self) {
      self.user_names.clear();
      self.guild_roles.clear();
      self.member_roles.clear();
      self.name_colors.clear();
   }

   pub(crate) fn remove_guild(&mut self, gid: u64) {
      self.guild_roles.remove(&gid);
      self.name_colors.remove(&gid);
      self.member_roles.retain(|&(g, _), _| g != gid);
   }

   pub(crate) fn role_color_for_typing_name(
      &self,
      guild_id: u64,
      display_name: &str,
   ) -> Option<u32> {
      let trimmed = display_name.trim();
      if trimmed.is_empty() {
         return None;
      }
      self.name_colors.get(&guild_id)?.map.get(trimmed).copied()
   }

   pub(crate) fn ingest_ready(&mut self, ready: &ReadyPayload) {
      if let Some(user) = &ready.user {
         self.ingest_user(user);
      }
      if let Some(users) = &ready.users {
         for u in users {
            self.ingest_user(u);
         }
      }
      if let Some(guilds) = &ready.guilds {
         for (idx, g) in guilds.iter().enumerate() {
            self.ingest_guild(g);
            if let (Some(gid), Some(list)) = (
               parse_u64_id(g.id.as_deref()),
               ready.merged_members.as_ref().and_then(|m| m.get(idx)),
            ) {
               for m in list {
                  self.ingest_member(gid, None, m);
               }
            }
         }
      }
   }

   pub(crate) fn ingest_guild(&mut self, guild: &GuildPayload) {
      let Some(gid) = parse_u64_id(guild.id.as_deref()) else {
         return;
      };
      if let Some(roles) = &guild.roles {
         for r in roles {
            self.ingest_role(gid, r);
         }
      }
      if let Some(members) = &guild.members {
         for m in members {
            self.ingest_member(gid, None, m);
         }
      }
   }

   pub(crate) fn ingest_role(&mut self, gid: u64, role: &RolePayload) {
      let Some(rid) = parse_u64_id(role.id.as_deref()) else {
         return;
      };
      let pos = role.position.unwrap_or(0);
      let color = role.color.unwrap_or(0) as u32 & 0x00FF_FFFF;
      let entry = self.guild_roles.entry_or_default(gid, MAX_GUILD_CACHE);
      if color == 0 {
         entry.remove(&rid);
      } else {
         entry.insert(rid, (pos, color), MAX_ROLES_PER_GUILD);
      }
   }

   pub(crate) fn remove_role(&mut self, gid: u64, rid: u64) {
      if let Some(roles) = self.guild_roles.get_mut(&gid) {
         roles.remove(&rid);
      }
      self.recompute_guild_name_colors(gid);
   }

   pub(crate) fn recompute_guild_name_colors(&mut self, gid: u64) {
      let members: Vec<(u64, Option<String>, Vec<u64>)> = self
         .member_roles
         .map
         .iter()
         .filter(|&(&(g, _), _)| g == gid)
         .map(|(&(_, uid), (nick, roles))| (uid, nick.clone(), roles.clone()))
         .collect();
      for (uid, nick, roles) in members {
         self.apply_member_name_color(gid, uid, nick.as_deref(), &roles);
      }
   }

   pub(crate) fn ingest_user(&mut self, user: &UserPayload) {
      let Some(uid) = parse_u64_id(user.id.as_deref()) else {
         return;
      };
      let Some(raw_username) = user.username.as_deref() else {
         return;
      };
      let username = truncate_utf8(raw_username, MAX_NAME_BYTES).to_owned();
      let global_name = user
         .global_name
         .as_deref()
         .filter(|s| !s.trim().is_empty())
         .map(|s| truncate_utf8(s, MAX_NAME_BYTES).to_owned());
      let known = KnownUser {
         username,
         global_name,
         avatar: user.avatar.clone(),
      };
      self.user_names.insert(uid, known, MAX_MEMBER_CACHE);
   }

   /// The name Discord shows for a person on this server, or everywhere without
   /// one, and the picture.
   pub(crate) fn name_and_avatar(
      &self,
      guild: Option<u64>,
      user: u64,
   ) -> Option<(&str, Option<&str>)> {
      let known = self.user_names.get(&user)?;
      let nick = guild
         .and_then(|guild| self.member_roles.get(&(guild, user)))
         .and_then(|(nick, _)| nick.as_deref());
      let name = nick
         .or(known.global_name.as_deref())
         .unwrap_or(&known.username);
      Some((name, known.avatar.as_deref()))
   }

   pub(crate) fn ingest_member(
      &mut self,
      gid: u64,
      fallback_uid: Option<u64>,
      member: &MemberPayload,
   ) {
      if let Some(u) = &member.user {
         self.ingest_user(u);
      }
      let uid = member
         .user
         .as_ref()
         .and_then(|u| parse_u64_id(u.id.as_deref()))
         .or_else(|| parse_u64_id(member.user_id.as_deref()))
         .or(fallback_uid);
      let Some(uid) = uid else {
         return;
      };
      let nick = member
         .nick
         .as_deref()
         .filter(|s| !s.trim().is_empty())
         .map(|s| truncate_utf8(s, MAX_NAME_BYTES).to_owned());
      let prev_nick = self
         .member_roles
         .get(&(gid, uid))
         .and_then(|(old_nick, _)| old_nick.clone());
      if let Some(old) = prev_nick.filter(|old| Some(old.as_str()) != nick.as_deref()) {
         let same_as_user = self
            .user_names
            .get(&uid)
            .is_some_and(|u| u.username == old || u.global_name.as_ref() == Some(&old));
         if !same_as_user {
            if let Some(gmap) = self.name_colors.get_mut(&gid) {
               gmap.remove(&old);
            }
         }
      }
      self.apply_member_name_color(gid, uid, nick.as_deref(), &member.roles);
      self
         .member_roles
         .insert((gid, uid), (nick, member.roles.clone()), MAX_MEMBER_CACHE);
   }

   fn highest_role_color(&self, gid: u64, role_ids: &[u64]) -> Option<u32> {
      let roles = self.guild_roles.get(&gid)?;
      role_ids
         .iter()
         .filter_map(|rid| roles.get(rid).copied())
         .filter(|&(_, rgb)| rgb != 0)
         .max_by_key(|&(pos, _)| pos)
         .map(|(_, rgb)| rgb)
   }

   fn apply_member_name_color(&mut self, gid: u64, uid: u64, nick: Option<&str>, role_ids: &[u64]) {
      let color = self.highest_role_color(gid, role_ids);
      let mut names = Vec::with_capacity(3);
      if let Some(n) = nick {
         names.push(n.to_owned());
      }
      if let Some(user) = self.user_names.get(&uid) {
         names.extend(user.global_name.clone());
         names.push(user.username.clone());
      }
      if names.is_empty() {
         return;
      }
      match color {
         Some(rgb) => {
            let gmap = self.name_colors.entry_or_default(gid, MAX_GUILD_CACHE);
            for name in names {
               gmap.insert(name, rgb, MAX_NAMES_PER_GUILD);
            }
         },
         None => {
            if let Some(gmap) = self.name_colors.get_mut(&gid) {
               for name in names {
                  gmap.remove(&name);
               }
            }
         },
      }
   }
}
