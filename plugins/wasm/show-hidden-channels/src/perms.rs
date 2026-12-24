//! Discord effective `VIEW_CHANNEL` permission math and guild/channel state
//! types.

#![forbid(unsafe_code)]

use std::{
   cell::RefCell,
   collections::{
      BTreeMap,
      BTreeSet,
   },
};

use serde::Serialize;

use crate::parse::{
   ChannelPayload,
   MAX_CHANNELS_PER_GUILD,
   MAX_NAME_BYTES,
   MAX_OVERWRITES_PER_CHANNEL,
   MAX_ROLES_PER_GUILD,
   MAX_TOPIC_BYTES,
   RolePayload,
   VoiceStatePayload,
   is_valid_snowflake,
   truncate_utf8,
};

pub const PERM_ADMINISTRATOR: u128 = 1 << 3;
pub const PERM_VIEW_CHANNEL: u128 = 1 << 10;
const OVERWRITE_ROLE: u8 = 0;
const OVERWRITE_MEMBER: u8 = 1;
const MAX_ALLOWED_LIST: usize = 32;
const MAX_VOICE_PER_GUILD: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedRole {
   pub id:          String,
   pub name:        String,
   pub permissions: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedOverwrite {
   pub id:    String,
   pub kind:  u8,
   pub allow: u128,
   pub deny:  u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedChannel {
   pub id:         String,
   pub name:       String,
   pub topic:      Option<String>,
   pub kind:       u8,
   pub overwrites: Vec<CachedOverwrite>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HiddenChannelInfo {
   pub id:              String,
   pub guild_id:        String,
   pub name:            String,
   pub topic:           Option<String>,
   pub channel_type:    &'static str,
   pub connected_users: usize,
   pub allowed_roles:   Vec<String>,
   pub allowed_users:   Vec<String>,
}

#[derive(Debug, Default)]
pub struct GuildPermState {
   pub id:              String,
   pub name:            String,
   pub owner_id:        Option<String>,
   pub roles:           BTreeMap<String, CachedRole>,
   pub channels:        BTreeMap<String, CachedChannel>,
   pub self_roles:      BTreeSet<String>,
   pub voice_by_user:   BTreeMap<String, String>,
   /// Tells this state from every other one since the start.
   pub(crate) revision: u64,
   /// The filter and what [`Self::hidden_count`] found with it.
   pub(crate) counted:  RefCell<Option<(String, usize)>>,
}

impl GuildPermState {
   pub fn can_view_channel(&self, channel: &CachedChannel, self_user_id: Option<&str>) -> bool {
      self
         .base_permissions(self_user_id)
         .is_none_or(|base| self.channel_is_visible(base, channel, self_user_id))
   }

   /// How many hidden channels `filter` lets through, counted once per change.
   pub(crate) fn hidden_count(&self, self_user_id: Option<&str>, filter: &str) -> usize {
      if let Some((known, count)) = &*self.counted.borrow() {
         if known == filter {
            return *count;
         }
      }
      let count = self.hidden_channels(self_user_id, filter).count();
      *self.counted.borrow_mut() = Some((filter.to_owned(), count));
      count
   }

   pub(crate) fn hidden_channels<'a>(
      &'a self,
      self_user_id: Option<&'a str>,
      filter: &'a str,
   ) -> impl Iterator<Item = &'a CachedChannel> + 'a {
      let base = self.base_permissions(self_user_id);
      base.into_iter().flat_map(move |base| {
         self
            .channels
            .values()
            .filter(move |ch| self.passes_filter(ch, filter))
            .filter(move |ch| !self.channel_is_visible(base, ch, self_user_id))
      })
   }

   pub(crate) fn passes_filter(&self, channel: &CachedChannel, filter: &str) -> bool {
      // Only this filter asks who is connected.
      let connected_users = if filter == "2" {
         self.voice_user_count(channel)
      } else {
         0
      };
      matches_channel_filter(channel.kind, connected_users, filter)
   }

   /// What the account may do before a channel says otherwise, `None` if it
   /// sees every channel.
   fn base_permissions(&self, self_user_id: Option<&str>) -> Option<u128> {
      if self_user_id.is_some() && self.owner_id.as_deref() == self_user_id {
         return None;
      }
      let mut perms = self.roles.get(&self.id).map_or(0u128, |r| r.permissions);
      for rid in &self.self_roles {
         if let Some(role) = self.roles.get(rid) {
            perms |= role.permissions;
         }
      }
      ((perms & PERM_ADMINISTRATOR) == 0).then_some(perms)
   }

   fn channel_is_visible(
      &self,
      mut perms: u128,
      channel: &CachedChannel,
      self_user_id: Option<&str>,
   ) -> bool {
      // @everyone overwrite applies first.
      if let Some(everyone_ow) = channel
         .overwrites
         .iter()
         .find(|ow| ow.kind == OVERWRITE_ROLE && ow.id == self.id)
      {
         perms &= !everyone_ow.deny;
         perms |= everyone_ow.allow;
      }

      // Role overwrites are OR'd across all held roles before masking; skip
      // @everyone.
      let mut role_allow = 0u128;
      let mut role_deny = 0u128;
      for ow in &channel.overwrites {
         if ow.kind == OVERWRITE_ROLE && ow.id != self.id && self.self_roles.contains(&ow.id) {
            role_allow |= ow.allow;
            role_deny |= ow.deny;
         }
      }
      perms &= !role_deny;
      perms |= role_allow;

      // Member overwrite applies last and overrides role overwrites.
      if let Some(uid) = self_user_id {
         if let Some(member_ow) = channel
            .overwrites
            .iter()
            .find(|ow| ow.kind == OVERWRITE_MEMBER && ow.id == uid)
         {
            perms &= !member_ow.deny;
            perms |= member_ow.allow;
         }
      }

      (perms & PERM_VIEW_CHANNEL) != 0
   }

   pub fn voice_user_count(&self, channel: &CachedChannel) -> usize {
      if !matches!(channel.kind, 2 | 13) {
         return 0;
      }
      self
         .voice_by_user
         .values()
         .filter(|cid| **cid == channel.id)
         .count()
   }

   pub(crate) fn allowed_entities(&self, channel: &CachedChannel) -> (Vec<String>, Vec<String>) {
      let mut roles = Vec::new();
      let mut users = Vec::new();
      for ow in &channel.overwrites {
         if (ow.allow & PERM_VIEW_CHANNEL) == 0 {
            continue;
         }
         if ow.kind == OVERWRITE_ROLE && roles.len() < MAX_ALLOWED_LIST {
            let label = self
               .roles
               .get(&ow.id)
               .map_or_else(|| ow.id.clone(), |r| r.name.clone());
            roles.push(label);
         } else if ow.kind == OVERWRITE_MEMBER && users.len() < MAX_ALLOWED_LIST {
            users.push(ow.id.clone());
         }
      }
      for role in self.roles.values() {
         if roles.len() >= MAX_ALLOWED_LIST {
            break;
         }
         if (role.permissions & PERM_ADMINISTRATOR) != 0 && !roles.contains(&role.name) {
            roles.push(role.name.clone());
         }
      }
      (roles, users)
   }
}

pub fn channel_type_label(kind: u8) -> &'static str {
   match kind {
      0 => "text",
      2 => "voice",
      4 => "category",
      5 => "announcement",
      13 => "stage",
      15 => "forum",
      16 => "media",
      _ => "other",
   }
}

pub(crate) fn matches_channel_filter(kind: u8, connected_users: usize, filter: &str) -> bool {
   match filter {
      "1" => matches!(kind, 2 | 13),
      "2" => matches!(kind, 2 | 13) && connected_users > 0,
      _ => true,
   }
}

pub(crate) fn insert_role(map: &mut BTreeMap<String, CachedRole>, r: &RolePayload) -> bool {
   let Some(id) = r.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
      return false;
   };
   if !map.contains_key(id) && map.len() >= MAX_ROLES_PER_GUILD {
      return false;
   }
   let name = r
      .name
      .as_deref()
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .map_or_else(
         || id.to_owned(),
         |s| truncate_utf8(s, MAX_NAME_BYTES).to_owned(),
      );
   map.insert(id.to_owned(), CachedRole {
      id: id.to_owned(),
      name,
      permissions: r.permissions,
   });
   true
}

pub(crate) fn insert_channel(
   map: &mut BTreeMap<String, CachedChannel>,
   ch: &ChannelPayload,
) -> bool {
   let Some(id) = ch.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
      return false;
   };
   if !map.contains_key(id) && map.len() >= MAX_CHANNELS_PER_GUILD {
      return false;
   }
   let name = ch
      .name
      .as_deref()
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .map_or_else(
         || id.to_owned(),
         |s| truncate_utf8(s, MAX_NAME_BYTES).to_owned(),
      );
   let topic = ch
      .topic
      .as_deref()
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .map(|s| truncate_utf8(s, MAX_TOPIC_BYTES).to_owned());
   let overwrites = ch
      .permission_overwrites
      .iter()
      .take(MAX_OVERWRITES_PER_CHANNEL)
      .filter_map(|ow| {
         let oid = ow.id.as_deref().filter(|s| is_valid_snowflake(s))?;
         if ow.kind != OVERWRITE_ROLE && ow.kind != OVERWRITE_MEMBER {
            return None;
         }
         Some(CachedOverwrite {
            id:    oid.to_owned(),
            kind:  ow.kind,
            allow: ow.allow,
            deny:  ow.deny,
         })
      })
      .collect();
   map.insert(id.to_owned(), CachedChannel {
      id: id.to_owned(),
      name,
      topic,
      kind: ch.kind.unwrap_or(0),
      overwrites,
   });
   true
}

pub(crate) fn apply_voice_to_guild(state: &mut GuildPermState, vs: &VoiceStatePayload) -> bool {
   let Some(uid) = vs.user_id.as_deref().filter(|s| is_valid_snowflake(s)) else {
      return false;
   };
   match vs.channel_id.as_deref().filter(|s| is_valid_snowflake(s)) {
      Some(cid) => {
         if !state.voice_by_user.contains_key(uid)
            && state.voice_by_user.len() >= MAX_VOICE_PER_GUILD
         {
            return false;
         }
         // Also comes when somebody only mutes themselves.
         let before = state.voice_by_user.insert(uid.to_owned(), cid.to_owned());
         before.as_deref() != Some(cid)
      },
      None => state.voice_by_user.remove(uid).is_some(),
   }
}
