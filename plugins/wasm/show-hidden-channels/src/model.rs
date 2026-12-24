//! Bounded guild channel store, reports, and snapshot JSON for
//! `showHiddenChannels`.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   VecDeque,
};

use serde_json::json;

pub use crate::perms::{
   CachedChannel,
   CachedOverwrite,
   CachedRole,
   GuildPermState,
   HiddenChannelInfo,
   PERM_ADMINISTRATOR,
   PERM_VIEW_CHANNEL,
   channel_type_label,
};
use crate::{
   parse::{
      ChannelPayload,
      GuildPayload,
      MAX_GUILDS,
      MAX_NAME_BYTES,
      MemberPayload,
      ReadyPayload,
      RolePayload,
      VoiceStateBatchPayload,
      VoiceStatePayload,
      is_valid_snowflake,
      truncate_utf8,
   },
   perms::{
      apply_voice_to_guild,
      insert_channel,
      insert_role,
   },
};

const MAX_PANEL_JSON_BYTES: usize = 8 * 1024;
const MAX_PANEL_CHANNELS: usize = 64;
const MAX_REPORT_BYTES: usize = 2_048;

#[derive(Debug, Default)]
pub struct HiddenChannelsStore {
   self_user_id:      Option<String>,
   guilds:            BTreeMap<String, GuildPermState>,
   guild_order:       VecDeque<String>,
   selected_guild_id: Option<String>,
   revision:          u64,
}

impl HiddenChannelsStore {
   pub fn clear(&mut self) {
      self.self_user_id = None;
      self.guilds.clear();
      self.guild_order.clear();
      self.selected_guild_id = None;
   }

   pub fn guild_count(&self) -> usize {
      self.guilds.len()
   }

   pub fn select_guild(&mut self, gid: &str) {
      if is_valid_snowflake(gid) {
         self.selected_guild_id = Some(gid.to_owned());
      }
   }

   pub fn set_self_user_id(&mut self, id: Option<&str>) {
      let Some(valid) = id.filter(|s| is_valid_snowflake(s)) else {
         return;
      };
      if self.self_user_id.as_deref() == Some(valid) {
         return;
      }
      self.self_user_id = Some(valid.to_owned());
      // An owner sees everything.
      let servers: Vec<String> = self.guilds.keys().cloned().collect();
      for gid in servers {
         self.guild_mut(&gid);
      }
   }

   pub(crate) fn self_user_id(&self) -> Option<&str> {
      self.self_user_id.as_deref()
   }

   /// A server that is about to change.
   fn guild_mut(&mut self, gid: &str) -> Option<&mut GuildPermState> {
      let state = self.guilds.get_mut(gid)?;
      self.revision += 1;
      state.revision = self.revision;
      state.counted.take();
      Some(state)
   }

   fn ensure_guild_slot(&mut self, gid: &str) -> &mut GuildPermState {
      if !self.guilds.contains_key(gid) {
         while self.guild_order.len() >= MAX_GUILDS {
            if let Some(oldest) = self.guild_order.pop_front() {
               self.guilds.remove(&oldest);
            }
         }
         self.guild_order.push_back(gid.to_owned());
      }
      self.revision += 1;
      let state = self.guilds.entry(gid.to_owned()).or_insert_with(|| {
         GuildPermState {
            id: gid.to_owned(),
            ..GuildPermState::default()
         }
      });
      state.revision = self.revision;
      state.counted.take();
      state
   }

   pub(crate) fn apply_ready(&mut self, ready: &ReadyPayload, host_self_id: Option<&str>) {
      self.clear();
      let uid = ready
         .user
         .as_ref()
         .and_then(|u| u.id.as_deref())
         .or(host_self_id);
      self.set_self_user_id(uid);
      for (idx, g) in ready.guilds.iter().enumerate() {
         let Some(g) = g else {
            continue;
         };
         if !self.apply_guild_create(g) {
            continue;
         }
         if let (Some(self_id), Some(gid), Some(members)) = (
            self.self_user_id.clone(),
            g.id.as_deref().filter(|s| is_valid_snowflake(s)),
            ready.merged_members.get(idx),
         ) {
            if let Some(state) = self.guild_mut(gid) {
               for m in members {
                  if m.resolved_user_id() == Some(self_id.as_str()) {
                     state.self_roles = m.roles.iter().cloned().collect();
                  }
               }
            }
         }
      }
   }

   pub(crate) fn apply_guild_create(&mut self, g: &GuildPayload) -> bool {
      if g.unavailable == Some(true) {
         return false;
      }
      let Some(gid) = g.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
         return false;
      };
      let self_id = self.self_user_id.clone();
      let state = self.ensure_guild_slot(gid);
      let raw_name = g
         .properties
         .as_ref()
         .and_then(|p| p.name.as_deref())
         .or(g.name.as_deref())
         .unwrap_or("Unknown Server");
      state.name = truncate_utf8(raw_name.trim(), MAX_NAME_BYTES).to_owned();
      if let Some(owner) = g
         .properties
         .as_ref()
         .and_then(|p| p.owner_id.as_deref())
         .or(g.owner_id.as_deref())
         .filter(|s| is_valid_snowflake(s))
      {
         state.owner_id = Some(owner.to_owned());
      }
      state.roles.clear();
      for r in &g.roles {
         insert_role(&mut state.roles, r);
      }
      state.channels.clear();
      for ch in &g.channels {
         insert_channel(&mut state.channels, ch);
      }
      if let Some(uid) = self_id.as_deref() {
         for m in &g.members {
            if m.resolved_user_id() == Some(uid) {
               state.self_roles = m.roles.iter().cloned().collect();
            }
         }
      }
      state.voice_by_user.clear();
      for vs in &g.voice_states {
         apply_voice_to_guild(state, vs);
      }
      true
   }

   pub(crate) fn apply_channel_upsert(&mut self, ch: &ChannelPayload) -> bool {
      let Some(gid) = ch.guild_id.as_deref().filter(|s| is_valid_snowflake(s)) else {
         return false;
      };
      let Some(state) = self.guild_mut(gid) else {
         return false;
      };
      insert_channel(&mut state.channels, ch)
   }

   pub(crate) fn apply_channel_delete(&mut self, ch: &ChannelPayload) -> bool {
      let (Some(gid), Some(cid)) = (
         ch.guild_id.as_deref().filter(|s| is_valid_snowflake(s)),
         ch.id.as_deref().filter(|s| is_valid_snowflake(s)),
      ) else {
         return false;
      };
      let Some(state) = self.guild_mut(gid) else {
         return false;
      };
      state.voice_by_user.retain(|_, v| v != cid);
      state.channels.remove(cid).is_some()
   }

   pub(crate) fn apply_role_upsert(&mut self, guild_id: &str, role: &RolePayload) -> bool {
      if !is_valid_snowflake(guild_id) {
         return false;
      }
      let Some(state) = self.guild_mut(guild_id) else {
         return false;
      };
      insert_role(&mut state.roles, role)
   }

   pub(crate) fn apply_role_delete(&mut self, guild_id: &str, role_id: &str) -> bool {
      if !is_valid_snowflake(guild_id) || !is_valid_snowflake(role_id) {
         return false;
      }
      let Some(state) = self.guild_mut(guild_id) else {
         return false;
      };
      state.self_roles.remove(role_id);
      state.roles.remove(role_id).is_some()
   }

   pub(crate) fn apply_member_update(&mut self, m: &MemberPayload) -> bool {
      let (Some(gid), Some(uid)) = (
         m.guild_id.as_deref().filter(|s| is_valid_snowflake(s)),
         m.resolved_user_id().filter(|s| is_valid_snowflake(s)),
      ) else {
         return false;
      };
      if self.self_user_id.as_deref() != Some(uid) {
         return false;
      }
      let Some(state) = self.guild_mut(gid) else {
         return false;
      };
      state.self_roles = m.roles.iter().cloned().collect();
      true
   }

   pub(crate) fn apply_guild_delete(&mut self, guild_id: &str) -> bool {
      if !is_valid_snowflake(guild_id) {
         return false;
      }
      let removed = self.guilds.remove(guild_id).is_some();
      if removed {
         if let Some(pos) = self.guild_order.iter().position(|id| id == guild_id) {
            self.guild_order.remove(pos);
         }
         if self.selected_guild_id.as_deref() == Some(guild_id) {
            self.selected_guild_id = None;
         }
      }
      removed
   }

   pub(crate) fn apply_voice_state(&mut self, vs: &VoiceStatePayload) -> bool {
      let Some(gid) = vs.guild_id.as_deref().filter(|s| is_valid_snowflake(s)) else {
         return false;
      };
      let Some(state) = self.guild_mut(gid) else {
         return false;
      };
      apply_voice_to_guild(state, vs)
   }

   pub(crate) fn apply_voice_state_batch(&mut self, batch: &VoiceStateBatchPayload) -> bool {
      let mut changed = false;
      for vs in &batch.voice_states {
         let Some(gid) = vs
            .guild_id
            .as_deref()
            .or(batch.guild_id.as_deref())
            .filter(|s| is_valid_snowflake(s))
         else {
            continue;
         };
         if let Some(state) = self.guild_mut(gid) {
            changed |= apply_voice_to_guild(state, vs);
         }
      }
      changed
   }

   pub fn hidden_in_guild(&self, guild_id: &str, filter: &str) -> Vec<HiddenChannelInfo> {
      self
         .guilds
         .get(guild_id)
         .map(|g| self.hidden_of(g, filter).collect())
         .unwrap_or_default()
   }

   /// Looks at each channel only once it is asked for.
   fn hidden_of<'a>(
      &'a self,
      g: &'a GuildPermState,
      filter: &'a str,
   ) -> impl Iterator<Item = HiddenChannelInfo> + 'a {
      g.hidden_channels(self.self_user_id.as_deref(), filter)
         .map(|ch| {
            let (allowed_roles, allowed_users) = g.allowed_entities(ch);
            HiddenChannelInfo {
               id: ch.id.clone(),
               guild_id: g.id.clone(),
               name: ch.name.clone(),
               topic: ch.topic.clone(),
               channel_type: channel_type_label(ch.kind),
               connected_users: g.voice_user_count(ch),
               allowed_roles,
               allowed_users,
            }
         })
   }

   pub fn find_hidden_channel(&self, channel_id: &str, filter: &str) -> Option<HiddenChannelInfo> {
      for g in self.guilds.values() {
         let Some(ch) = g.channels.get(channel_id) else {
            continue;
         };
         if g.can_view_channel(ch, self.self_user_id.as_deref()) {
            return None;
         }
         if !g.passes_filter(ch, filter) {
            return None;
         }
         let connected_users = g.voice_user_count(ch);
         let (allowed_roles, allowed_users) = g.allowed_entities(ch);
         return Some(HiddenChannelInfo {
            id: ch.id.clone(),
            guild_id: g.id.clone(),
            name: ch.name.clone(),
            topic: ch.topic.clone(),
            channel_type: channel_type_label(ch.kind),
            connected_users,
            allowed_roles,
            allowed_users,
         });
      }
      None
   }

   pub fn hidden_count(&self, guild_id: &str, filter: &str) -> usize {
      self
         .guilds
         .get(guild_id)
         .map_or(0, |g| g.hidden_count(self.self_user_id.as_deref(), filter))
   }

   pub fn all_hidden_summary(&self, filter: &str) -> Vec<(String, usize)> {
      self
         .guilds
         .values()
         .filter_map(|g| {
            let count = g.hidden_count(self.self_user_id.as_deref(), filter);
            (count > 0).then(|| (g.id.clone(), count))
         })
         .collect()
   }

   pub fn format_guild_report(&self, guild_id: &str, filter: &str) -> String {
      let count = self.hidden_count(guild_id, filter);
      let Some(g) = self.guilds.get(guild_id).filter(|_| count > 0) else {
         return "No hidden channels found in this server.".to_owned();
      };
      let mut out = format!("Hidden channels in {} ({count}):", g.name);
      for ch in g.hidden_channels(self.self_user_id.as_deref(), filter) {
         let voice_info = match g.voice_user_count(ch) {
            0 => String::new(),
            connected => format!(", {connected} in voice"),
         };
         let line = format!(
            "\n- #{} [{}]{voice_info}",
            ch.name,
            channel_type_label(ch.kind)
         );
         if out.len().saturating_add(line.len()) > MAX_REPORT_BYTES {
            break;
         }
         out.push_str(&line);
      }
      truncate_utf8(&out, MAX_REPORT_BYTES).to_owned()
   }

   /// The server the panel shows.
   fn panel_guild(&self) -> Option<&GuildPermState> {
      self
         .selected_guild_id
         .as_ref()
         .and_then(|id| self.guilds.get(id))
         .or_else(|| self.guilds.values().next())
   }

   /// Differs once [`Self::panel_snapshot_json`] may.
   pub(crate) fn panel_revision(&self) -> Option<u64> {
      self.panel_guild().map(|g| g.revision)
   }

   /// Lists as many channels as fit into [`MAX_PANEL_JSON_BYTES`]. A small
   /// event may lead to this, and the time for one is short.
   pub fn panel_snapshot_json(&self, filter: &str, show_mode: &str) -> String {
      let guild = self.panel_guild();
      let head = json!({
         "channelFilter": filter,
         "showMode": show_mode,
         "selectedGuildId": guild.map(|g| g.id.as_str()),
      });
      let mut out = head.to_string();
      out.pop();
      out.push_str(",\"channels\":[");
      let channels = guild
         .into_iter()
         .flat_map(|g| self.hidden_of(g, filter))
         .take(MAX_PANEL_CHANNELS);
      for (index, channel) in channels.enumerate() {
         let Ok(channel) = serde_json::to_string(&channel) else {
            continue;
         };
         if out.len() + channel.len() + 3 > MAX_PANEL_JSON_BYTES {
            break;
         }
         if index > 0 {
            out.push(',');
         }
         out.push_str(&channel);
      }
      out.push_str("]}");
      out
   }
}
