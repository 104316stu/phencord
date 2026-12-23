//! `mentionAvatars` ABI v2 (`@0.3.0`) WASM Component plugin for Phencord.
//!
//! Observes user/member avatars and role icons from Gateway and Store read
//! snapshots, builds strictly validated `cdn.discordapp.com` URLs, and syncs
//! bounded deltas plus `showAtSymbol` / `showRoleIcons` flags to the host's
//! owner-gated `mentionAvatars:cache` panel bridge.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod payload;
mod urls;

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashMap,
   VecDeque,
};

use payload::{
   GuildPayload,
   MemberPayload,
   MessagePayload,
   ReadyPayload,
   RoleEventPayload,
   RolePayload,
   UserPayload,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   HostError,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   types_v2_rest::{
      StoreQuery,
      StoreSnapshotEntry,
   },
};
use serde_json::Value;
pub use urls::{
   MAX_SNAPSHOT_BYTES,
   chunk_snapshots,
   is_valid_asset_hash,
   is_valid_snowflake,
   role_icon_url,
   user_avatar_url,
};
use urls::{
   build_snapshot_json,
   chunk_snapshot_batches,
   upsert_bounded,
   value_id_string,
};

pub const PANEL_ID: &str = "mentionAvatars:cache";
pub const MAX_USERS: usize = 2048;
pub const MAX_ROLES: usize = 512;
const MAX_INITIAL_GUILD_ROLE_READS: usize = 32;
const MAX_STORE_READ_BATCH: usize = 16;
const MAX_PENDING_READS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct MentionAvatarsSettings {
   #[setting(
      key = "showAtSymbol",
      label = "Show @ Symbol",
      description = "Whether the @ symbol should be displayed on user mentions",
      default = true
   )]
   pub show_at_symbol:  bool,
   #[setting(
      key = "showRoleIcons",
      label = "Show Role Icons",
      description = "Show role icons next to role mentions when available",
      default = true
   )]
   pub show_role_icons: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingRead {
   GuildList,
   GuildRoles,
}

#[phencord_sdk::plugin_v2(
    id = "mentionAvatars",
    name = "MentionAvatars",
    description = "Shows user avatars and role icons inside mentions",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway],
    needs_v2 = [SettingsPanelSnapshot, DiscordStoreRead],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_ROLE_CREATE",
        "GUILD_ROLE_UPDATE",
        "GUILD_MEMBER_ADD",
        "GUILD_MEMBER_UPDATE",
        "MESSAGE_CREATE",
        "MESSAGE_UPDATE",
        "USER_UPDATE",
    ],
    hooks = [GatewayEvent, AsyncCallbacks],
)]
#[derive(Debug)]
pub struct MentionAvatars {
   enabled:         bool,
   show_at_symbol:  bool,
   show_role_icons: bool,
   users:           HashMap<String, String>,
   user_order:      VecDeque<String>,
   roles:           HashMap<String, String>,
   role_order:      VecDeque<String>,
   dirty_users:     BTreeMap<String, String>,
   dirty_roles:     BTreeMap<String, String>,
   dirty_replace:   bool,
   flags_dirty:     bool,
   pending:         BTreeMap<u64, PendingRead>,
   seen_guilds:     BTreeSet<String>,
}

impl Default for MentionAvatars {
   fn default() -> Self {
      Self {
         enabled:         false,
         show_at_symbol:  true,
         show_role_icons: true,
         users:           HashMap::new(),
         user_order:      VecDeque::new(),
         roles:           HashMap::new(),
         role_order:      VecDeque::new(),
         dirty_users:     BTreeMap::new(),
         dirty_roles:     BTreeMap::new(),
         dirty_replace:   false,
         flags_dirty:     false,
         pending:         BTreeMap::new(),
         seen_guilds:     BTreeSet::new(),
      }
   }
}

impl MentionAvatars {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }

   pub fn cached_counts(&self) -> (usize, usize) {
      (self.users.len(), self.roles.len())
   }

   fn observe_user(&mut self, user: &UserPayload<'_>) {
      let Some(id) = user.id.as_deref() else {
         return;
      };
      let avatar = user.avatar.as_deref();
      let disc = user.discriminator.as_deref();
      let Some(url) = user_avatar_url(id, avatar, disc) else {
         return;
      };
      if let Some((key, val, evicted)) =
         upsert_bounded(&mut self.users, &mut self.user_order, MAX_USERS, id, url)
      {
         if let Some(old) = evicted {
            self.dirty_users.remove(&old);
         }
         self.dirty_users.insert(key, val);
      }
   }

   fn observe_role(&mut self, role: &RolePayload<'_>) {
      let Some(id) = role.id.as_deref() else {
         return;
      };
      let icon = role.icon.as_deref();
      let Some(url) = role_icon_url(id, icon) else {
         return;
      };
      if let Some((key, val, evicted)) =
         upsert_bounded(&mut self.roles, &mut self.role_order, MAX_ROLES, id, url)
      {
         if let Some(old) = evicted {
            self.dirty_roles.remove(&old);
         }
         self.dirty_roles.insert(key, val);
      }
   }

   fn observe_role_value(&mut self, obj: &Value) {
      let Some(id) = obj.get("id").and_then(value_id_string) else {
         return;
      };
      let icon = obj.get("icon").and_then(Value::as_str);
      let Some(url) = role_icon_url(&id, icon) else {
         return;
      };
      if let Some((key, val, evicted)) =
         upsert_bounded(&mut self.roles, &mut self.role_order, MAX_ROLES, &id, url)
      {
         if let Some(old) = evicted {
            self.dirty_roles.remove(&old);
         }
         self.dirty_roles.insert(key, val);
      }
   }

   fn observe_guild(&mut self, guild: &GuildPayload<'_>) {
      if let Some(roles) = &guild.roles {
         for role in roles {
            self.observe_role(role);
         }
      }
      if let Some(members) = &guild.members {
         for member in members {
            if let Some(user) = &member.user {
               self.observe_user(user);
            }
         }
      }
   }

   fn flush_dirty(&mut self, cx: &mut CxV2<'_, MentionAvatarsSettings>) -> Result<(), HostError> {
      if self.dirty_users.is_empty()
         && self.dirty_roles.is_empty()
         && !self.flags_dirty
         && !self.dirty_replace
      {
         return Ok(());
      }
      let u_delta: Vec<(String, String)> = self
         .dirty_users
         .iter()
         .map(|(k, v)| (k.clone(), v.clone()))
         .collect();
      let r_delta: Vec<(String, String)> = self
         .dirty_roles
         .iter()
         .map(|(k, v)| (k.clone(), v.clone()))
         .collect();
      let chunks = chunk_snapshot_batches(
         self.enabled,
         self.show_at_symbol,
         self.show_role_icons,
         self.dirty_replace,
         self.flags_dirty || self.dirty_replace,
         &u_delta,
         &r_delta,
      );
      for chunk in chunks {
         cx.ui_tap().publish_panel_snapshot(PANEL_ID, &chunk.json)?;
         for k in chunk.user_keys {
            self.dirty_users.remove(&k);
         }
         for k in chunk.role_keys {
            self.dirty_roles.remove(&k);
         }
         if chunk.replace {
            self.dirty_replace = false;
         }
         self.flags_dirty = false;
      }
      Ok(())
   }

   fn queue_store_read(
      &mut self,
      cx: &mut CxV2<'_, MentionAvatarsSettings>,
      queries: &[StoreQuery],
      kind: PendingRead,
   ) {
      if queries.is_empty() || self.pending.len() >= MAX_PENDING_READS {
         return;
      }
      if let Ok(req_id) = cx.rest().store_read(queries) {
         self.pending.insert(req_id, kind);
      }
   }

   fn reset_state(&mut self, enabled: bool) {
      self.enabled = enabled;
      self.users.clear();
      self.user_order.clear();
      self.roles.clear();
      self.role_order.clear();
      self.dirty_users.clear();
      self.dirty_roles.clear();
      self.dirty_replace = false;
      self.flags_dirty = false;
      self.pending.clear();
      self.seen_guilds.clear();
   }
}

impl Plugin for MentionAvatars {
   type Settings = MentionAvatarsSettings;

   fn manifest() -> PluginManifest {
      MentionAvatars::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for MentionAvatars {
   fn manifest_v2() -> PluginManifestV2 {
      MentionAvatars::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      let cfg = cx.settings();
      self.show_at_symbol = cfg.show_at_symbol;
      self.show_role_icons = cfg.show_role_icons;
      self.reset_state(true);
      self.dirty_replace = true;
      self.flags_dirty = true;
      self.flush_dirty(cx)?;
      self.queue_store_read(cx, &[StoreQuery::GuildList], PendingRead::GuildList);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.reset_state(false);
      let off = build_snapshot_json(false, true, true, true, &BTreeMap::new(), &BTreeMap::new());
      let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &off);
      let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      value: &SettingValue,
   ) {
      match (key, value) {
         ("showAtSymbol", SettingValue::Bool(v)) => self.show_at_symbol = *v,
         ("showRoleIcons", SettingValue::Bool(v)) => self.show_role_icons = *v,
         _ => return,
      }
      self.flags_dirty = true;
      if self.enabled {
         let _ = self.flush_dirty(cx);
      }
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      match event.name.as_str() {
         "READY" => {
            let Ok(payload) = serde_json::from_str::<ReadyPayload<'_>>(&event.payload_json) else {
               return;
            };
            if let Some(u) = &payload.user {
               self.observe_user(u);
            }
            if let Some(users) = &payload.users {
               for u in users {
                  self.observe_user(u);
               }
            }
            if let Some(guilds) = &payload.guilds {
               for g in guilds {
                  self.observe_guild(g);
               }
            }
         },
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload<'_>>(&event.payload_json) else {
               return;
            };
            self.observe_guild(&guild);
         },
         "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
            let Ok(payload) = serde_json::from_str::<RoleEventPayload<'_>>(&event.payload_json)
            else {
               return;
            };
            if let Some(role) = &payload.role {
               self.observe_role(role);
            }
         },
         "GUILD_MEMBER_ADD" | "GUILD_MEMBER_UPDATE" => {
            let Ok(member) = serde_json::from_str::<MemberPayload<'_>>(&event.payload_json) else {
               return;
            };
            if let Some(user) = &member.user {
               self.observe_user(user);
            }
         },
         "USER_UPDATE" => {
            let Ok(user) = serde_json::from_str::<UserPayload<'_>>(&event.payload_json) else {
               return;
            };
            self.observe_user(&user);
         },
         "MESSAGE_CREATE" | "MESSAGE_UPDATE" => {
            let Ok(msg) = serde_json::from_str::<MessagePayload<'_>>(&event.payload_json) else {
               return;
            };
            if let Some(author) = &msg.author {
               self.observe_user(author);
            }
            if let Some(mentions) = &msg.mentions {
               for m in mentions {
                  self.observe_user(m);
               }
            }
         },
         _ => return,
      }
      let _ = self.flush_dirty(cx);
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      let Some(kind) = self.pending.remove(&req_id) else {
         return;
      };
      if !self.enabled {
         return;
      }
      let Ok(entries) = res else {
         return;
      };
      match kind {
         PendingRead::GuildList => {
            let Some(raw) = entries
               .first()
               .filter(|e| e.found)
               .and_then(|e| e.snapshot_json.as_deref())
            else {
               return;
            };
            let Ok(ids) = serde_json::from_str::<Vec<Value>>(raw) else {
               return;
            };
            let mut queries = Vec::new();
            for item in ids {
               if queries.len() >= MAX_INITIAL_GUILD_ROLE_READS {
                  break;
               }
               if let Some(gid) = value_id_string(&item) {
                  if self.seen_guilds.insert(gid.clone()) {
                     queries.push(StoreQuery::GuildRoles(gid));
                  }
               }
            }
            for batch in queries.chunks(MAX_STORE_READ_BATCH) {
               self.queue_store_read(cx, batch, PendingRead::GuildRoles);
            }
         },
         PendingRead::GuildRoles => {
            for entry in entries {
               if !entry.found {
                  continue;
               }
               let Some(raw) = entry.snapshot_json.as_deref() else {
                  continue;
               };
               let Ok(roles) = serde_json::from_str::<Vec<Value>>(raw) else {
                  continue;
               };
               for role in roles {
                  self.observe_role_value(&role);
               }
            }
            let _ = self.flush_dirty(cx);
         },
      }
   }
}

#[cfg(test)] mod tests;
