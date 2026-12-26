//! Bounded FIFO guild role/member color cache and HSL saturation scaling.

#![forbid(unsafe_code)]

use std::{
   borrow::Borrow,
   cmp::Reverse,
   collections::{
      HashMap,
      VecDeque,
   },
   hash::Hash,
};

use crate::gateway::{
   ChannelIdOnly,
   GuildPayload,
   MemberListUpdatePayload,
   MemberPayload,
   MessageCreatePayload,
   ReadyPayload,
   RolePayload,
   UserPayload,
   parse_u64_id,
};

const MAX_MEMBER_CACHE: usize = 2_048;
const MAX_GUILD_CACHE: usize = 256;
const MAX_ROLES_PER_GUILD: usize = 256;
const MAX_NAMES_PER_GUILD: usize = 2_048;
const MAX_CHANNELS: usize = 16_384;
const MAX_MSG_AUTHORS: usize = 2_048;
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
   fn get<Q>(&self, k: &Q) -> Option<&V>
   where
      K: Borrow<Q>,
      Q: Eq + Hash + ?Sized,
   {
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

#[derive(Clone, Debug)]
struct RoleEntry {
   position: i64,
   color:    u32,
   name:     Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct RoleCache {
   user_names:       FifoMap<u64, (String, Option<String>)>,
   guild_roles:      FifoMap<u64, FifoMap<u64, RoleEntry>>,
   role_name_colors: FifoMap<u64, FifoMap<String, (i64, u32)>>,
   member_roles:     FifoMap<(u64, u64), (Option<String>, Vec<u64>)>,
   member_top_color: FifoMap<(u64, u64), u32>,
   /// The color of a name, and whether it is the one people see and not a
   /// username.
   name_colors:      FifoMap<u64, FifoMap<String, (u32, bool)>>,
   channel_guilds:   FifoMap<u64, u64>,
   /// The server is `None` when Discord did not name it.
   msg_authors:      FifoMap<u64, (Option<u64>, u64)>,
}

impl RoleCache {
   pub(crate) fn clear_all(&mut self) {
      self.user_names.clear();
      self.guild_roles.clear();
      self.role_name_colors.clear();
      self.member_roles.clear();
      self.member_top_color.clear();
      self.name_colors.clear();
      self.channel_guilds.clear();
      self.msg_authors.clear();
   }

   pub(crate) fn remove_guild(&mut self, gid: u64) {
      self.guild_roles.remove(&gid);
      self.role_name_colors.remove(&gid);
      self.name_colors.remove(&gid);
      self.member_roles.retain(|&(g, _), _| g != gid);
      self.member_top_color.retain(|&(g, _), _| g != gid);
      self.channel_guilds.retain(|_, &mut g| g != gid);
      self.msg_authors.retain(|_, &mut (g, _)| g != Some(gid));
   }

   pub(crate) fn guild_for_channel(&self, channel_id: u64) -> Option<u64> {
      self.channel_guilds.get(&channel_id).copied()
   }

   pub(crate) fn knows(&self, gid: u64, uid: u64) -> bool {
      self.member_roles.get(&(gid, uid)).is_some()
   }

   pub(crate) fn member_color(&self, gid: u64, uid: u64) -> Option<u32> {
      self.member_top_color.get(&(gid, uid)).copied()
   }

   pub(crate) fn message_author_color(&self, open: Option<u64>, msg_id: u64) -> Option<u32> {
      let &(gid, uid) = self.msg_authors.get(&msg_id)?;
      self.member_color(gid.or(open)?, uid)
   }

   pub(crate) fn role_header_color(&self, gid: Option<u64>, header_text: &str) -> Option<u32> {
      let trimmed = header_text.trim();
      let clean = trimmed
         .rsplit_once('—')
         .or_else(|| trimmed.rsplit_once('-'))
         .filter(|(_, tail)| tail.trim().bytes().all(|b| b.is_ascii_digit()))
         .map(|(head, _)| head.trim())
         .unwrap_or(trimmed);
      if clean.is_empty() {
         return None;
      }
      let lower = clean.to_ascii_lowercase();
      if let Some(g) = gid {
         return self
            .role_name_colors
            .get(&g)?
            .get(&lower)
            .map(|&(_, rgb)| rgb);
      }
      let mut hit: Option<u32> = None;
      for gmap in self.role_name_colors.map.values() {
         if let Some(&(_, rgb)) = gmap.get(&lower) {
            match hit {
               None => hit = Some(rgb),
               Some(prev) if prev == rgb => {},
               Some(_) => return None,
            }
         }
      }
      hit
   }

   pub(crate) fn color_for_name(&self, gid: Option<u64>, display_name: &str) -> Option<u32> {
      let key = display_name.trim().trim_start_matches('@');
      if key.is_empty() {
         return None;
      }
      if let Some(g) = gid {
         return self.name_colors.get(&g)?.get(key).map(|&(rgb, _)| rgb);
      }
      let mut hit: Option<u32> = None;
      for gmap in self.name_colors.map.values() {
         if let Some(&(rgb, _)) = gmap.get(key) {
            match hit {
               None => hit = Some(rgb),
               Some(prev) if prev == rgb => {},
               Some(_) => return None,
            }
         }
      }
      hit
   }

   pub(crate) fn color_for_shown_name(&self, gid: u64, name: &str) -> Option<u32> {
      let &(rgb, shown) = self.name_colors.get(&gid)?.get(name.trim())?;
      shown.then_some(rgb)
   }

   pub(crate) fn ingest_ready(&mut self, ready: &ReadyPayload) {
      if let Some(u) = &ready.user {
         self.ingest_user(u);
      }
      for u in &ready.users {
         self.ingest_user(u);
      }
      for (idx, g) in ready.guilds.iter().enumerate() {
         self.ingest_guild_parts(g.id.as_deref(), &g.channels, &g.roles, &g.members);
         if let (Some(gid), Some(list)) =
            (parse_u64_id(g.id.as_deref()), ready.merged_members.get(idx))
         {
            for m in &list.0 {
               self.ingest_member(gid, None, m);
            }
         }
      }
   }

   pub(crate) fn ingest_guild(&mut self, guild: &GuildPayload) {
      self.ingest_guild_parts(
         guild.id.as_deref(),
         &guild.channels,
         &guild.roles,
         &guild.members,
      );
   }

   fn ingest_guild_parts(
      &mut self,
      raw_id: Option<&str>,
      channels: &[ChannelIdOnly],
      roles: &[RolePayload],
      members: &[MemberPayload],
   ) {
      let Some(gid) = parse_u64_id(raw_id) else {
         return;
      };
      for ch in channels {
         if let Some(cid) = parse_u64_id(ch.id.as_deref()) {
            self.channel_guilds.insert(cid, gid, MAX_CHANNELS);
         }
      }
      for r in roles {
         self.put_role(gid, r);
      }
      if !roles.is_empty() {
         // Once for all of them, it goes over every role of the server.
         self.rebuild_role_name_index(gid);
      }
      for m in members {
         self.ingest_member(gid, None, m);
      }
   }

   pub(crate) fn ingest_role(&mut self, gid: u64, role: &RolePayload) {
      self.put_role(gid, role);
      self.rebuild_role_name_index(gid);
   }

   fn put_role(&mut self, gid: u64, role: &RolePayload) {
      let Some(rid) = parse_u64_id(role.id.as_deref()) else {
         return;
      };
      let pos = role.position.unwrap_or(0);
      let color = (role.color.unwrap_or(0) as u32) & 0x00FF_FFFF;
      let name = role
         .name
         .as_deref()
         .map(str::trim)
         .filter(|s| !s.is_empty())
         .map(|s| truncate_utf8(s, MAX_NAME_BYTES).to_ascii_lowercase());
      let entry = self.guild_roles.entry_or_default(gid, MAX_GUILD_CACHE);
      if color == 0 {
         entry.remove(&rid);
      } else {
         entry.insert(
            rid,
            RoleEntry {
               position: pos,
               color,
               name,
            },
            MAX_ROLES_PER_GUILD,
         );
      }
   }

   pub(crate) fn remove_role(&mut self, gid: u64, rid: u64) {
      if let Some(roles) = self.guild_roles.get_mut(&gid) {
         roles.remove(&rid);
      }
      self.rebuild_role_name_index(gid);
      self.recompute_guild_member_colors(gid);
   }

   fn rebuild_role_name_index(&mut self, gid: u64) {
      let mut best: HashMap<String, (i64, u64, u32)> = HashMap::new();
      if let Some(roles) = self.guild_roles.get(&gid) {
         for (&rid, r) in &roles.map {
            if let Some(ref name) = r.name {
               let replace = best.get(name).is_none_or(|&(prev_pos, prev_rid, _)| {
                  (r.position, Reverse(rid)) > (prev_pos, Reverse(prev_rid))
               });
               if replace {
                  best.insert(name.clone(), (r.position, rid, r.color));
               }
            }
         }
      }
      let mut idx_map = FifoMap::default();
      for (name, (pos, _, color)) in best {
         idx_map.insert(name, (pos, color), MAX_ROLES_PER_GUILD);
      }
      self.role_name_colors.insert(gid, idx_map, MAX_GUILD_CACHE);
   }

   pub(crate) fn recompute_guild_member_colors(&mut self, gid: u64) {
      let snapshot: Vec<(u64, Option<String>, Vec<u64>)> = self
         .member_roles
         .map
         .iter()
         .filter(|&(&(g, _), _)| g == gid)
         .map(|(&(_, uid), (nick, roles))| (uid, nick.clone(), roles.clone()))
         .collect();
      for (uid, nick, roles) in snapshot {
         self.apply_member_color(gid, uid, nick.as_deref(), nick.as_deref(), &roles);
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
      self
         .user_names
         .insert(uid, (username, global_name), MAX_MEMBER_CACHE);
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
      self.apply_member_color(
         gid,
         uid,
         prev_nick.as_deref(),
         nick.as_deref(),
         &member.roles,
      );
      self
         .member_roles
         .insert((gid, uid), (nick, member.roles.clone()), MAX_MEMBER_CACHE);
   }

   pub(crate) fn ingest_member_list(&mut self, payload: &MemberListUpdatePayload) {
      let Some(gid) = parse_u64_id(payload.guild_id.as_deref()) else {
         return;
      };
      for op in &payload.ops {
         for item in &op.items {
            if let Some(m) = &item.member {
               self.ingest_member(gid, None, m);
            }
         }
         if let Some(m) = op.item.as_ref().and_then(|i| i.member.as_ref()) {
            self.ingest_member(gid, None, m);
         }
      }
   }

   pub(crate) fn ingest_message(&mut self, msg: &MessageCreatePayload) {
      let gid = parse_u64_id(msg.guild_id.as_deref());
      let cid = parse_u64_id(msg.channel_id.as_deref());
      if let (Some(g), Some(c)) = (gid, cid) {
         self.channel_guilds.insert(c, g, MAX_CHANNELS);
      }
      if let Some(author) = &msg.author {
         self.ingest_user(author);
      }
      for mention in &msg.mentions {
         self.ingest_user(&mention.user);
         if let Some((g, member)) = gid.zip(mention.member.as_ref()) {
            self.ingest_member(g, parse_u64_id(mention.user.id.as_deref()), member);
         }
      }
      let author_uid = msg
         .author
         .as_ref()
         .and_then(|u| parse_u64_id(u.id.as_deref()));
      if let (Some(g), Some(member)) = (gid, &msg.member) {
         self.ingest_member(g, author_uid, member);
      }
      if let Some((mid, uid)) = parse_u64_id(msg.id.as_deref()).zip(author_uid) {
         let gid = gid
            .or_else(|| self.guild_for_channel(cid?))
            .or_else(|| self.msg_authors.get(&mid).and_then(|&(old, _)| old));
         self.msg_authors.insert(mid, (gid, uid), MAX_MSG_AUTHORS);
      }
   }

   /// Selects the highest `position` non-zero color among `role_ids`, breaking
   /// ties by smaller (older) `role_id` to match Discord's role hierarchy.
   pub(crate) fn highest_role_color(&self, gid: u64, role_ids: &[u64]) -> Option<u32> {
      let roles = self.guild_roles.get(&gid)?;
      role_ids
         .iter()
         .filter_map(|&rid| {
            let entry = roles.get(&rid)?;
            (entry.color != 0).then_some((entry.position, rid, entry.color))
         })
         .max_by_key(|&(pos, rid, _)| (pos, Reverse(rid)))
         .map(|(_, _, rgb)| rgb)
   }

   fn apply_member_color(
      &mut self,
      gid: u64,
      uid: u64,
      prev_nick: Option<&str>,
      nick: Option<&str>,
      role_ids: &[u64],
   ) {
      let color = self.highest_role_color(gid, role_ids);
      match color {
         Some(rgb) => {
            self
               .member_top_color
               .insert((gid, uid), rgb, MAX_MEMBER_CACHE);
         },
         None => {
            self.member_top_color.remove(&(gid, uid));
         },
      }
      let mut names = Vec::with_capacity(3);
      if let Some(n) = nick {
         names.push(n.to_owned());
      }
      if let Some((username, global_name)) = self.user_names.get(&uid) {
         if let Some(gn) = global_name {
            names.push(gn.clone());
         }
         names.push(username.clone());
      }
      if let Some(old) = prev_nick {
         if Some(old) != nick && !names.iter().any(|cur| cur == old) {
            if let Some(gmap) = self.name_colors.get_mut(&gid) {
               gmap.remove(&old.to_owned());
            }
         }
      }
      if let Some(rgb) = color {
         let gmap = self.name_colors.entry_or_default(gid, MAX_GUILD_CACHE);
         for (i, name) in names.into_iter().enumerate() {
            let taken = i > 0 && gmap.get(&name).is_some_and(|&(_, shown)| shown);
            if !taken {
               gmap.insert(name, (rgb, i == 0), MAX_NAMES_PER_GUILD);
            }
         }
      } else if let Some(gmap) = self.name_colors.get_mut(&gid) {
         for name in names {
            gmap.remove(&name);
         }
      }
   }
}
