//! Bounded guild, role, member, and channel state for `permissionsViewer`.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   VecDeque,
};

use crate::{
   parse::{
      ChannelPayload,
      GuildPayload,
      MAX_CHANNELS,
      MAX_GUILDS,
      MAX_MEMBERS,
      MAX_ROLES_PER_GUILD,
      MemberPayload,
      RolePayload,
   },
   perms::{
      ADMINISTRATOR,
      OverwriteRecord,
      PERMISSION_FLAGS,
      RoleRecord,
      RoleSortOrder,
      clamp_utf8,
      compare_roles,
      compute_base_permissions,
      compute_channel_permissions,
   },
};

#[derive(Clone, Debug, Default)]
pub struct GuildPermsData {
   pub name:     String,
   pub owner_id: Option<String>,
   pub roles:    BTreeMap<String, RoleRecord>,
   role_order:   VecDeque<String>,
}

#[derive(Clone, Debug)]
pub struct ChannelRecord {
   pub guild_id:   String,
   pub name:       String,
   pub overwrites: Vec<OverwriteRecord>,
}

/// A user and one of their servers. There are thousands, and comparing numbers
/// takes a plugin far less time than comparing texts.
type MemberKey = (u64, u64);

fn member_key(guild_id: &str, user_id: &str) -> Option<MemberKey> {
   Some((user_id.parse().ok()?, guild_id.parse().ok()?))
}

#[derive(Debug, Default)]
pub struct PermissionsStore {
   guilds:        BTreeMap<String, GuildPermsData>,
   guild_order:   VecDeque<String>,
   members:       BTreeMap<MemberKey, Vec<String>>,
   member_order:  VecDeque<MemberKey>,
   channels:      BTreeMap<String, ChannelRecord>,
   channel_order: VecDeque<String>,
}

impl PermissionsStore {
   pub fn guild_count(&self) -> usize {
      self.guilds.len()
   }

   pub fn member_count(&self) -> usize {
      self.members.len()
   }

   pub fn channel_count(&self) -> usize {
      self.channels.len()
   }

   pub fn clear(&mut self) {
      self.guilds.clear();
      self.guild_order.clear();
      self.members.clear();
      self.member_order.clear();
      self.channels.clear();
      self.channel_order.clear();
   }

   fn ensure_guild(&mut self, guild_id: &str) -> &mut GuildPermsData {
      if !self.guilds.contains_key(guild_id) {
         while self.guilds.len() >= MAX_GUILDS {
            let Some(oldest) = self.guild_order.pop_front() else {
               break;
            };
            self.remove_guild(&oldest);
         }
         self.guild_order.push_back(guild_id.to_owned());
      }
      self.guilds.entry(guild_id.to_owned()).or_default()
   }

   pub fn remove_guild(&mut self, guild_id: &str) {
      self.guilds.remove(guild_id);
      self.guild_order.retain(|id| id != guild_id);
      if let Ok(guild) = guild_id.parse::<u64>() {
         self.members.retain(|&(_, g), _| g != guild);
         self.member_order.retain(|&(_, g)| g != guild);
      }
      self.channels.retain(|_, ch| ch.guild_id != guild_id);
      self
         .channel_order
         .retain(|cid| self.channels.contains_key(cid));
   }

   pub fn upsert_role(&mut self, guild_id: &str, role: RolePayload) {
      let Some(rid) = role.id.filter(|s| !s.is_empty()) else {
         return;
      };
      let guild = self.ensure_guild(guild_id);
      if !guild.roles.contains_key(&rid) {
         while guild.roles.len() >= MAX_ROLES_PER_GUILD {
            let Some(oldest) = guild.role_order.pop_front() else {
               break;
            };
            guild.roles.remove(&oldest);
         }
         guild.role_order.push_back(rid.clone());
      }
      let name = role
         .name
         .filter(|s| !s.trim().is_empty())
         .map_or_else(|| rid.clone(), |s| clamp_utf8(s.trim(), 96));
      guild.roles.insert(rid.clone(), RoleRecord {
         id: rid,
         name,
         position: role.position,
         permissions: role.permissions,
      });
   }

   pub fn remove_role(&mut self, guild_id: &str, role_id: &str) {
      if let Some(guild) = self.guilds.get_mut(guild_id) {
         guild.roles.remove(role_id);
         guild.role_order.retain(|id| id != role_id);
      }
   }

   pub fn upsert_member(&mut self, guild_id: &str, member: MemberPayload) {
      self.upsert_members(guild_id, [member]);
   }

   /// Looks for the server only once.
   pub fn upsert_members(
      &mut self,
      guild_id: &str,
      members: impl IntoIterator<Item = MemberPayload>,
   ) {
      let Ok(guild) = guild_id.parse::<u64>() else {
         return;
      };
      let mut members = members.into_iter().peekable();
      if members.peek().is_some() {
         self.ensure_guild(guild_id);
      }
      for member in members {
         self.put_member(guild, member);
      }
   }

   fn put_member(&mut self, guild: u64, member: MemberPayload) {
      let uid = member
         .user
         .and_then(|u| u.id)
         .or(member.user_id)
         .filter(|s| !s.is_empty());
      let Some(user) = uid.and_then(|uid| uid.parse().ok()) else {
         return;
      };
      let key: MemberKey = (user, guild);
      if !self.members.contains_key(&key) {
         while self.members.len() >= MAX_MEMBERS {
            let Some(oldest) = self.member_order.pop_front() else {
               break;
            };
            self.members.remove(&oldest);
         }
         self.member_order.push_back(key);
      }
      let role_ids: Vec<String> = member.roles.into_iter().filter_map(|item| item.0).collect();
      self.members.insert(key, role_ids);
   }

   pub fn upsert_channel(&mut self, fallback_guild_id: Option<&str>, ch: ChannelPayload) {
      let Some(cid) = ch.id.filter(|s| !s.is_empty()) else {
         return;
      };
      let Some(gid) = ch
         .guild_id
         .as_deref()
         .or(fallback_guild_id)
         .filter(|s| !s.is_empty())
         .map(str::to_owned)
      else {
         return;
      };
      self.ensure_guild(&gid);
      if !self.channels.contains_key(&cid) {
         while self.channels.len() >= MAX_CHANNELS {
            let Some(oldest) = self.channel_order.pop_front() else {
               break;
            };
            self.channels.remove(&oldest);
         }
         self.channel_order.push_back(cid.clone());
      }
      let overwrites = ch
         .permission_overwrites
         .into_iter()
         .filter_map(|ow| {
            let id = ow.id.filter(|s| !s.is_empty())?;
            Some(OverwriteRecord {
               id,
               kind: ow.kind,
               allow: ow.allow,
               deny: ow.deny,
            })
         })
         .collect();
      let name = ch
         .name
         .filter(|s| !s.trim().is_empty())
         .map_or_else(|| cid.clone(), |s| clamp_utf8(s.trim(), 96));
      self.channels.insert(cid, ChannelRecord {
         guild_id: gid,
         name,
         overwrites,
      });
   }

   pub fn remove_channel(&mut self, channel_id: &str) {
      if self.channels.remove(channel_id).is_some() {
         self.channel_order.retain(|id| id != channel_id);
      }
   }

   pub fn ingest_guild(&mut self, guild: GuildPayload) {
      let Some(gid) = guild.id.filter(|s| !s.is_empty()) else {
         return;
      };
      let owner_id = guild
         .owner_id
         .or_else(|| guild.properties.as_ref().and_then(|p| p.owner_id.clone()));
      let name = guild
         .properties
         .and_then(|p| p.name)
         .or(guild.name)
         .filter(|s| !s.trim().is_empty())
         .map(|s| clamp_utf8(s.trim(), 96));
      {
         let entry = self.ensure_guild(&gid);
         if let Some(n) = name {
            entry.name = n;
         } else if entry.name.is_empty() {
            entry.name = gid.clone();
         }
         if owner_id.is_some() {
            entry.owner_id = owner_id;
         }
      }
      for role in guild.roles {
         self.upsert_role(&gid, role);
      }
      self.upsert_members(&gid, guild.members);
      for ch in guild.channels {
         self.upsert_channel(Some(&gid), ch);
      }
   }

   pub fn has_guild(&self, guild_id: &str) -> bool {
      self.guilds.contains_key(guild_id)
   }

   pub fn channel_guild_id(&self, channel_id: &str) -> Option<&str> {
      self.channels.get(channel_id).map(|ch| ch.guild_id.as_str())
   }

   pub fn find_guild_for_role(&self, role_id: &str) -> Option<&str> {
      let mut iter = self
         .guilds
         .iter()
         .filter(|(_, guild)| guild.roles.contains_key(role_id))
         .map(|(gid, _)| gid.as_str());
      let first = iter.next()?;
      iter.next().is_none().then_some(first)
   }

   pub fn find_unique_guild_for_user(&self, user_id: &str) -> Option<&str> {
      let user = user_id.parse::<u64>().ok()?;
      let mut joined = self.members.range((user, 0)..=(user, u64::MAX));
      let joined_id = joined.next().map(|(&(_, guild), _)| guild.to_string());
      if joined.next().is_some() {
         return None;
      }
      let joined = joined_id.and_then(|id| self.guilds.get_key_value(&id));
      let owned = self
         .guilds
         .iter()
         .filter(|(_, guild)| guild.owner_id.as_deref() == Some(user_id));
      let mut matched = joined.into_iter().chain(owned).map(|(id, _)| id.as_str());
      let first = matched.next()?;
      matched.all(|id| id == first).then_some(first)
   }

   /// Computes effective permissions and granting-role attribution for a user
   /// (optionally in a channel).
   pub fn evaluate_user(
      &self,
      guild_id: &str,
      user_id: &str,
      channel_id: Option<&str>,
      order: RoleSortOrder,
   ) -> Option<(u64, Vec<(&'static str, String)>)> {
      let guild = self.guilds.get(guild_id)?;
      let is_owner = guild.owner_id.as_deref() == Some(user_id);
      let cached_member = member_key(guild_id, user_id).and_then(|key| self.members.get(&key));
      if cached_member.is_none() && !is_owner {
         return None;
      }
      let everyone = guild.roles.get(guild_id);
      let everyone_perms = everyone.map_or(0, |r| r.permissions);
      let mut member_roles: Vec<&RoleRecord> = cached_member
         .into_iter()
         .flatten()
         .filter_map(|rid| guild.roles.get(rid))
         .collect();
      member_roles.sort_by(|a, b| compare_roles(a, b, order));

      let mask = match channel_id.and_then(|cid| self.channels.get(cid)) {
         Some(ch) if ch.guild_id == guild_id => {
            compute_channel_permissions(
               guild_id,
               guild.owner_id.as_deref(),
               Some(user_id),
               everyone_perms,
               &member_roles,
               &ch.overwrites,
            )
         },
         _ => {
            compute_base_permissions(
               guild_id,
               guild.owner_id.as_deref(),
               user_id,
               everyone_perms,
               &member_roles,
            )
         },
      };

      let has_admin = (compute_base_permissions(
         guild_id,
         guild.owner_id.as_deref(),
         user_id,
         everyone_perms,
         &member_roles,
      ) & ADMINISTRATOR)
         != 0;
      let overwrites = channel_id
         .and_then(|cid| self.channels.get(cid))
         .filter(|ch| ch.guild_id == guild_id)
         .map(|ch| ch.overwrites.as_slice());

      let sources = PERMISSION_FLAGS
         .iter()
         .filter_map(|&(bit, name)| {
            if (mask & bit) == 0 {
               return None;
            }
            if is_owner {
               return Some((name, "Guild Owner".to_owned()));
            }
            if has_admin {
               let via =
                  if order == RoleSortOrder::LowestFirst && (everyone_perms & ADMINISTRATOR) != 0 {
                     "@everyone"
                  } else {
                     member_roles
                        .iter()
                        .find(|r| (r.permissions & ADMINISTRATOR) != 0)
                        .map_or("@everyone", |r| r.name.as_str())
                  };
               return Some((name, format!("{via} (Admin)")));
            }
            if let Some(ows) = overwrites {
               if ows
                  .iter()
                  .any(|ow| ow.id == user_id && (ow.allow & bit) != 0)
               {
                  return Some((name, "Member Overwrite".to_owned()));
               }
               if let Some(role) = member_roles.iter().find(|r| {
                  ows.iter()
                     .any(|ow| ow.id == r.id && ow.kind == 0 && (ow.allow & bit) != 0)
               }) {
                  return Some((name, format!("{} (Channel Overwrite)", role.name)));
               }
               if ows
                  .iter()
                  .any(|ow| ow.id == guild_id && (ow.allow & bit) != 0)
               {
                  return Some((name, "@everyone (Channel Overwrite)".to_owned()));
               }
            }
            if let Some(role) = member_roles.iter().find(|r| (r.permissions & bit) != 0) {
               return Some((name, role.name.clone()));
            }
            if (everyone_perms & bit) != 0 {
               return Some((name, "@everyone".to_owned()));
            }
            Some((name, "Inherited".to_owned()))
         })
         .collect();

      Some((mask, sources))
   }

   /// Evaluates `@everyone` effective permissions for a channel.
   pub fn evaluate_channel(&self, guild_id: &str, channel_id: &str) -> Option<(String, u64)> {
      let guild = self.guilds.get(guild_id)?;
      let ch = self.channels.get(channel_id)?;
      if ch.guild_id != guild_id {
         return None;
      }
      let everyone_perms = guild.roles.get(guild_id).map_or(0, |r| r.permissions);
      let mask = compute_channel_permissions(
         guild_id,
         guild.owner_id.as_deref(),
         None,
         everyone_perms,
         &[],
         &ch.overwrites,
      );
      Some((ch.name.clone(), mask))
   }

   /// Lists guild roles sorted according to `order`.
   #[cfg(test)]
   pub fn sorted_roles(&self, guild_id: &str, order: RoleSortOrder) -> Vec<&RoleRecord> {
      let Some(guild) = self.guilds.get(guild_id) else {
         return Vec::new();
      };
      let mut roles: Vec<&RoleRecord> = guild.roles.values().collect();
      roles.sort_by(|a, b| compare_roles(a, b, order));
      roles
   }
}
