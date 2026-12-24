//! WASM v0.2 port of `MemberCount` (`memberCount`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod parse;

use std::collections::{
   BTreeMap,
   BTreeSet,
   VecDeque,
};

use parse::{
   GuildDeletePayload,
   GuildMemberListUpdatePayload,
   GuildPayload,
   ReadyPayload,
   ReadySupplementalPayload,
   VoiceStateBatchPayload,
   VoiceStatePayload,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   UiPanelItem,
};
use serde_json::json;

/// Phencord draws the row above the member list from this panel item.
pub const PANEL_ID: &str = "memberCount:numbers";
/// Servers in one panel item, whose text may have 2 KiB.
const MAX_GUILDS_PER_ITEM: usize = 24;
const MAX_GUILDS: usize = 512;
const STORE_KEY: &str = "totals";
const MAX_VOICE_USERS_PER_GUILD: usize = 512;
const MAX_TOTAL_VOICE_USERS: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct MemberCountSettings {
   #[setting(
      key = "toolTip",
      label = "Tool Tip",
      description = "Show member count on the server tooltip",
      default = true,
      requires_restart = false
   )]
   pub tool_tip:       bool,
   #[setting(
      key = "memberList",
      label = "Member List",
      description = "Show member count in the member list",
      default = true,
      requires_restart = false
   )]
   pub member_list:    bool,
   #[setting(
      key = "voiceActivity",
      label = "Voice Activity",
      description = "Show voice activity with member count in the member list",
      default = true
   )]
   pub voice_activity: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuildMemberCountEntry {
   pub name:     String,
   pub total:    u64,
   /// `None` until Discord told.
   pub online:   Option<u64>,
   pub in_voice: BTreeSet<String>,
}

#[phencord_sdk::plugin_v2(
    id = "memberCount",
    name = "MemberCount",
    description = "Shows the number of online members, total members, and users in voice channels on the server \u{2014} in the member list and tooltip.",
    authors = ["aerosstube"],
    tags = ["Servers", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, LocalStore, UiSurface],
    needs_v2 = [],
    gateway_events = [
        "READY",
        "READY_SUPPLEMENTAL",
        "GUILD_CREATE",
        "GUILD_DELETE",
        "VOICE_STATE_UPDATE",
        "VOICE_STATE_UPDATE_BATCH",
        "GUILD_MEMBER_LIST_UPDATE",
    ],
    hooks = [GatewayEvent],
)]
#[derive(Debug, Default)]
pub struct MemberCount {
   guilds:            BTreeMap<String, GuildMemberCountEntry>,
   order:             VecDeque<String>,
   total_voice_users: usize,
   /// Servers with other numbers than Phencord knows.
   changed:           BTreeSet<String>,
   /// How many members servers had when Discord last said so. `READY` leaves
   /// out servers Discord has in its cache.
   saved:             BTreeMap<String, u64>,
   /// Phencord has to forget the servers it knows.
   is_new_session:    bool,
}

impl MemberCount {
   pub fn guild_count(&self) -> usize {
      self.guilds.len()
   }

   pub fn total_voice_users(&self) -> usize {
      self.total_voice_users
   }

   /// Reads the totals of the last time.
   fn load(&mut self, cx: &mut CxV2<'_, MemberCountSettings>) {
      let raw = cx.store().get(STORE_KEY).ok().flatten();
      self.saved = raw
         .and_then(|raw| serde_json::from_str(&raw).ok())
         .unwrap_or_default();
   }

   /// Keeps the totals that changed noticeably. Those of big servers change all
   /// the time.
   fn save(&mut self, cx: &mut CxV2<'_, MemberCountSettings>) {
      let mut is_new = false;
      for id in &self.changed {
         let total = self.guilds.get(id).map_or(0, |guild| guild.total);
         let before = self.saved.get(id).copied().unwrap_or(0);
         if total > 0 && total.abs_diff(before) > before / 100 {
            is_new = true;
            self.saved.insert(id.clone(), total);
         }
      }
      while self.saved.len() > MAX_GUILDS {
         self.saved.pop_first();
      }
      if is_new {
         if let Ok(raw) = serde_json::to_string(&self.saved) {
            let _ = cx.store().set(STORE_KEY, &raw);
         }
      }
   }

   /// Shows the servers of the last time until Discord says more.
   fn remember(&mut self) {
      for id in self.saved.keys().cloned().collect::<Vec<_>>() {
         self.know_guild(&id);
      }
   }

   /// Tells Phencord the settings and what changed.
   fn publish(&mut self, cx: &mut CxV2<'_, MemberCountSettings>) {
      self.save(cx);
      let settings = *cx.settings();
      let mut changed = std::mem::take(&mut self.changed).into_iter().peekable();
      loop {
         let guilds: Vec<_> = changed
            .by_ref()
            .filter_map(|id| {
               let guild = self.guilds.get(&id)?;
               Some((id, guild.online, guild.total, guild.in_voice.len()))
            })
            .take(MAX_GUILDS_PER_ITEM)
            .collect();
         let item = UiPanelItem {
            id:        PANEL_ID.to_owned(),
            title:     json!({
               "list": settings.member_list,
               "voice": settings.voice_activity,
               "reset": self.is_new_session,
               "guilds": guilds,
            })
            .to_string(),
            subtitle:  None,
            action_id: None,
         };
         if cx.ui().upsert_panel_item(&item).is_err() {
            cx.log().warn("[memberCount] the numbers were not taken");
            return;
         }
         self.is_new_session = false;
         if changed.peek().is_none() {
            return;
         }
      }
   }

   fn insert_guild(&mut self, guild: GuildPayload) {
      let Some(id) = guild.id else {
         return;
      };
      let name = guild
         .properties
         .and_then(|p| p.name)
         .or(guild.name)
         .unwrap_or_else(|| id.clone());
      let total = guild.member_count.unwrap_or(0);
      let online = guild
         .approximate_presence_count
         .filter(|&n| n > 0)
         .or((guild.presences > 0).then_some(guild.presences))
         // A list seen before knows better than nothing.
         .or_else(|| self.guilds.get(&id)?.online);

      if let Some(prev) = self.guilds.remove(&id) {
         self.total_voice_users = self.total_voice_users.saturating_sub(prev.in_voice.len());
         if let Some(pos) = self.order.iter().position(|existing| existing == &id) {
            self.order.remove(pos);
         }
      } else {
         while self.guilds.len() >= MAX_GUILDS {
            let Some(oldest) = self.order.pop_front() else {
               break;
            };
            if let Some(evicted) = self.guilds.remove(&oldest) {
               self.total_voice_users = self
                  .total_voice_users
                  .saturating_sub(evicted.in_voice.len());
            }
         }
      }

      let mut in_voice = BTreeSet::new();
      for vs in guild.voice_states {
         if vs.channel_id.is_none() {
            continue;
         }
         if let Some(uid) = vs.user_id {
            if in_voice.len() >= MAX_VOICE_USERS_PER_GUILD
               || self.total_voice_users >= MAX_TOTAL_VOICE_USERS
            {
               break;
            }
            if in_voice.insert(uid) {
               self.total_voice_users += 1;
            }
         }
      }

      self.order.push_back(id.clone());
      self.changed.insert(id.clone());
      self.guilds.insert(id, GuildMemberCountEntry {
         name,
         total,
         online,
         in_voice,
      });
   }

   /// Makes an entry for a server `READY` said nothing about: Discord has it
   /// from its cache then.
   fn know_guild(&mut self, id: &str) {
      if !self.guilds.contains_key(id) {
         self.insert_guild(GuildPayload {
            id: Some(id.to_owned()),
            member_count: self.saved.get(id).copied(),
            ..GuildPayload::default()
         });
      }
   }

   fn remove_guild(&mut self, id: &str) {
      self.saved.remove(id);
      if let Some(removed) = self.guilds.remove(id) {
         self.total_voice_users = self
            .total_voice_users
            .saturating_sub(removed.in_voice.len());
         if let Some(pos) = self.order.iter().position(|existing| existing == id) {
            self.order.remove(pos);
         }
      }
   }

   fn apply_voice_state(&mut self, guild_id: Option<&str>, vs: VoiceStatePayload) {
      let gid = vs.guild_id.as_deref().or(guild_id);
      let (Some(gid), Some(uid)) = (gid, vs.user_id) else {
         return;
      };
      let Some(entry) = self.guilds.get_mut(gid) else {
         return;
      };
      let before = entry.in_voice.len();
      if vs.channel_id.is_some() {
         if entry.in_voice.contains(&uid) {
            return;
         }
         if entry.in_voice.len() >= MAX_VOICE_USERS_PER_GUILD
            || self.total_voice_users >= MAX_TOTAL_VOICE_USERS
         {
            return;
         }
         if entry.in_voice.insert(uid) {
            self.total_voice_users += 1;
         }
      } else if entry.in_voice.remove(&uid) {
         self.total_voice_users = self.total_voice_users.saturating_sub(1);
      }
      if entry.in_voice.len() != before {
         let gid = gid.to_owned();
         self.changed.insert(gid);
      }
   }

   fn apply_gateway_event(&mut self, event: &GatewayEvent) -> bool {
      // Filter event.name strictly BEFORE any JSON deserialization.
      match event.name.as_str() {
         "READY" => {
            let Ok(data) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return false;
            };
            self.forget();
            self.is_new_session = true;
            for g in data.guilds {
               self.insert_guild(g);
            }
            self.remember();
            true
         },
         "GUILD_CREATE" => {
            let Ok(data) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return false;
            };
            self.insert_guild(data);
            true
         },
         "GUILD_DELETE" => {
            let Ok(data) = serde_json::from_str::<GuildDeletePayload>(&event.payload_json) else {
               return false;
            };
            if let Some(id) = data.id.as_deref() {
               self.remove_guild(id);
               return true;
            }
            false
         },
         "READY_SUPPLEMENTAL" => {
            let Ok(data) = serde_json::from_str::<ReadySupplementalPayload>(&event.payload_json)
            else {
               return false;
            };
            for g in data.guilds {
               let gid = g.id.as_deref();
               for vs in g.voice_states {
                  self.apply_voice_state(gid, vs);
               }
            }
            true
         },
         "VOICE_STATE_UPDATE" => {
            let Ok(vs) = serde_json::from_str::<VoiceStatePayload>(&event.payload_json) else {
               return false;
            };
            self.apply_voice_state(None, vs);
            true
         },
         "VOICE_STATE_UPDATE_BATCH" => {
            let Ok(batch) = serde_json::from_str::<VoiceStateBatchPayload>(&event.payload_json)
            else {
               return false;
            };
            for vs in batch.voice_states {
               self.apply_voice_state(None, vs);
            }
            true
         },
         "GUILD_MEMBER_LIST_UPDATE" => {
            let Ok(update) =
               serde_json::from_str::<GuildMemberListUpdatePayload>(&event.payload_json)
            else {
               return false;
            };
            let online = update.online();
            let Some(id) = update.guild_id.as_deref() else {
               return false;
            };
            self.know_guild(id);
            let Some(entry) = self.guilds.get_mut(id) else {
               return false;
            };
            let before = (entry.online, entry.total);
            entry.online = online.or(entry.online);
            if update.id.as_deref() == Some("everyone") {
               entry.total = update.member_count.unwrap_or(entry.total);
            }
            if (entry.online, entry.total) == before {
               return false;
            }
            self.changed.insert(id.to_owned());
            true
         },
         _ => false,
      }
   }

   fn forget(&mut self) {
      self.guilds.clear();
      self.order.clear();
      self.changed.clear();
      self.total_voice_users = 0;
   }
}

impl Plugin for MemberCount {
   type Settings = MemberCountSettings;

   fn manifest() -> PluginManifest {
      MemberCount::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for MemberCount {
   fn manifest_v2() -> PluginManifestV2 {
      MemberCount::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.load(cx);
      self.remember();
      self.publish(cx);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.forget();
      let _ = cx.ui().remove_panel_item(PANEL_ID);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      self.publish(cx);
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if self.apply_gateway_event(event) && (self.is_new_session || !self.changed.is_empty()) {
         self.publish(cx);
      }
   }
}

#[cfg(test)] mod tests;
