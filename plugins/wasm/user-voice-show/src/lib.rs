//! WASM port of `UserVoiceShow` (`userVoiceShow`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;
mod state;

use std::collections::{
   BTreeMap,
   BTreeSet,
   VecDeque,
};

use gateway::{
   ChannelPayload,
   GuildPayload,
   ReadyPayload,
   VoiceStatePayload,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   GatewayEvent,
   Plugin,
   PluginError,
   PluginManifest,
   SettingValue,
   UiBadge,
   Verdict,
   json_id_str,
};
use serde_json::Value;
pub use state::{
   UserVoiceShowSettings,
   VoiceChannelPresence,
   VoiceIndicatorSurface,
};
use state::{
   active_surface_count,
   badge_surface_enabled,
   badge_user_id,
   build_css,
   surface_specs,
};

const MAX_VOICE_STATE_ENTRIES: usize = 1024;
const MAX_HOST_BADGES: usize = 256;
/// The name Discord's servers send for a channel the account may not view.
const NAME_OF_HIDDEN: &str = "___hidden___";
/// What Discord shows for it.
const SHOWN_FOR_HIDDEN: &str = "No Access";

#[phencord_sdk::plugin(
    id = "userVoiceShow",
    name = "UserVoiceShow",
    description = "Shows an indicator when a user is in a Voice Channel",
    authors = ["aerosstube"],
    tags = ["Voice", "Appearance", "Friends"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, DynamicTheme, UiSurface],
)]
#[derive(Debug)]
pub struct UserVoiceShow {
   enabled:        bool,
   channel_names:  BoundedCache<String>,
   presence:       BTreeMap<String, VoiceChannelPresence>,
   presence_order: VecDeque<String>,
   emitted_badges: VecDeque<String>,
}

impl Default for UserVoiceShow {
   fn default() -> Self {
      Self {
         enabled:        false,
         channel_names:  BoundedCache::new(MAX_VOICE_STATE_ENTRIES),
         presence:       BTreeMap::new(),
         presence_order: VecDeque::new(),
         emitted_badges: VecDeque::new(),
      }
   }
}

impl UserVoiceShow {
   pub fn presence_for_user(
      &self,
      user_id: &str,
      surface: VoiceIndicatorSurface,
      settings: UserVoiceShowSettings,
   ) -> Option<&VoiceChannelPresence> {
      if !self.enabled || !settings.shows_on(surface) {
         return None;
      }
      self.presence.get(user_id)
   }

   fn record_channel(&mut self, channel: ChannelPayload) -> Option<(String, String)> {
      let id = channel.id?;
      let name = channel.name?;
      let trimmed = name.trim();
      if trimmed.is_empty() {
         return None;
      }
      let owned = if trimmed == NAME_OF_HIDDEN {
         SHOWN_FOR_HIDDEN.to_owned()
      } else {
         trimmed.to_owned()
      };
      self.channel_names.insert(id.clone(), owned.clone());
      Some((id, owned))
   }

   fn track_badge_upsert(&mut self, cx: &mut Cx<'_, UserVoiceShowSettings>, badge: UiBadge) {
      if !self.emitted_badges.iter().any(|id| id == &badge.id) {
         while self.emitted_badges.len() >= MAX_HOST_BADGES {
            let Some(oldest) = self.emitted_badges.pop_front() else {
               break;
            };
            let _ = cx.ui().remove_badge(&oldest);
         }
         self.emitted_badges.push_back(badge.id.clone());
      }
      let _ = cx.ui().upsert_badge(&badge);
   }

   fn remove_badge_if_emitted(&mut self, cx: &mut Cx<'_, UserVoiceShowSettings>, badge_id: &str) {
      if let Some(pos) = self.emitted_badges.iter().position(|id| id == badge_id) {
         self.emitted_badges.remove(pos);
         let _ = cx.ui().remove_badge(badge_id);
      }
   }

   fn remove_all_user_badges(&mut self, cx: &mut Cx<'_, UserVoiceShowSettings>, user_id: &str) {
      for prefix in ["uvs:profile:", "uvs:member:", "uvs:message:"] {
         self.remove_badge_if_emitted(cx, &format!("{prefix}{user_id}"));
      }
   }

   fn sync_user_badges(
      &mut self,
      cx: &mut Cx<'_, UserVoiceShowSettings>,
      user_id: &str,
      presence: Option<&VoiceChannelPresence>,
      settings: UserVoiceShowSettings,
      only_missing: bool,
   ) {
      for (surface, on, prefix) in surface_specs(settings) {
         let badge_id = format!("{prefix}{user_id}");
         if let (true, Some(p)) = (on, presence) {
            if only_missing && self.emitted_badges.iter().any(|id| id == &badge_id) {
               continue;
            }
            let badge = UiBadge {
               id: badge_id,
               target_id: user_id.to_owned(),
               surface,
               text: format!("🔊 {}", p.channel_name),
               tooltip: Some(format!("In voice channel: {}", p.channel_name)),
               color_hex: None,
            };
            self.track_badge_upsert(cx, badge);
         } else {
            self.remove_badge_if_emitted(cx, &badge_id);
         }
      }
   }

   fn update_presence(
      &mut self,
      cx: &mut Cx<'_, UserVoiceShowSettings>,
      user_id: &str,
      presence: Option<VoiceChannelPresence>,
   ) {
      let settings = *cx.settings();
      match presence {
         Some(p) => {
            if !self.presence.contains_key(user_id) {
               while self.presence.len() >= MAX_VOICE_STATE_ENTRIES {
                  let Some(oldest) = self.presence_order.pop_front() else {
                     break;
                  };
                  self.presence.remove(&oldest);
                  self.remove_all_user_badges(cx, &oldest);
               }
               self.presence_order.push_back(user_id.to_owned());
            }
            self.sync_user_badges(cx, user_id, Some(&p), settings, false);
            self.presence.insert(user_id.to_owned(), p);
         },
         None => {
            if self.presence.remove(user_id).is_some() {
               if let Some(pos) = self.presence_order.iter().position(|id| id == user_id) {
                  self.presence_order.remove(pos);
               }
               self.remove_all_user_badges(cx, user_id);
            }
         },
      }
   }

   fn ingest_guild(&mut self, cx: &mut Cx<'_, UserVoiceShowSettings>, guild: GuildPayload) {
      for ch in guild.channels.into_iter().flatten() {
         self.record_channel(ch);
      }
      if let Some(partial) = guild.partial_updates {
         for ch in partial.channels.into_iter().flatten() {
            self.record_channel(ch);
         }
      }
      let guild_id = guild.id;
      for vs in guild.voice_states.into_iter().flatten() {
         let Some(uid) = vs.user_id else {
            continue;
         };
         if let Some(cid) = vs.channel_id {
            let cname = self
               .channel_names
               .get(&cid)
               .cloned()
               .unwrap_or_else(|| "Voice".to_owned());
            self.update_presence(
               cx,
               &uid,
               Some(VoiceChannelPresence {
                  guild_id:     guild_id.clone(),
                  channel_id:   cid,
                  channel_name: cname,
               }),
            );
         }
      }
   }
}

impl Plugin for UserVoiceShow {
   type Settings = UserVoiceShowSettings;

   fn manifest() -> PluginManifest {
      UserVoiceShow::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      let settings = *cx.settings();
      cx.ui().set_css(&build_css(settings))?;
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
      self.channel_names.clear();
      self.presence.clear();
      self.presence_order.clear();
      while let Some(id) = self.emitted_badges.pop_front() {
         let _ = cx.ui().remove_badge(&id);
      }
      let _ = cx.ui().clear_css();
      let _ = cx.ui().clear_semantic_tokens();
   }

   fn on_setting_changed(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      let settings = *cx.settings();
      let _ = cx.ui().set_css(&build_css(settings));

      let active_surfaces = active_surface_count(settings);
      let max_users = MAX_HOST_BADGES.checked_div(active_surfaces).unwrap_or(0);
      let skip = self.presence_order.len().saturating_sub(max_users);
      let target_users: Vec<(String, VoiceChannelPresence)> = self
         .presence_order
         .iter()
         .skip(skip)
         .filter_map(|uid| self.presence.get(uid).map(|p| (uid.clone(), p.clone())))
         .collect();
      let target_set: BTreeSet<&str> = target_users.iter().map(|(uid, _)| uid.as_str()).collect();

      // Remove disabled surfaces and evicted users first so upserts never
      // exceed MAX_HOST_BADGES.
      let to_remove: Vec<String> = self
         .emitted_badges
         .iter()
         .filter(|id| {
            !badge_surface_enabled(id, settings)
               || badge_user_id(id).is_none_or(|uid| !target_set.contains(uid))
         })
         .cloned()
         .collect();
      for badge_id in to_remove {
         self.remove_badge_if_emitted(cx, &badge_id);
      }

      for (uid, p) in target_users {
         self.sync_user_badges(cx, &uid, Some(&p), settings, true);
      }
   }

   fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      match event.name.as_str() {
         // The second one tells who was in a voice channel when Discord
         // connected.
         "READY" | "READY_SUPPLEMENTAL" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            for guild in ready.guilds.into_iter().flatten() {
               self.ingest_guild(cx, guild);
            }
         },
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return;
            };
            self.ingest_guild(cx, guild);
         },
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            let Some((cid, cname)) = self.record_channel(ch) else {
               return;
            };
            let settings = *cx.settings();
            let mut affected = Vec::new();
            for (uid, p) in &mut self.presence {
               if p.channel_id == cid && p.channel_name != cname {
                  p.channel_name = cname.clone();
                  if self
                     .emitted_badges
                     .iter()
                     .any(|id| badge_user_id(id) == Some(uid.as_str()))
                  {
                     affected.push((uid.clone(), p.clone()));
                  }
               }
            }
            for (uid, p) in affected {
               self.sync_user_badges(cx, &uid, Some(&p), settings, false);
            }
         },
         "VOICE_STATE_UPDATE" => {
            let Ok(vs) = serde_json::from_str::<VoiceStatePayload>(&event.payload_json) else {
               return;
            };
            let Some(uid) = vs.user_id else {
               return;
            };
            match vs.channel_id {
               Some(cid) => {
                  let cname = self
                     .channel_names
                     .get(&cid)
                     .cloned()
                     .unwrap_or_else(|| "Voice".to_owned());
                  self.update_presence(
                     cx,
                     &uid,
                     Some(VoiceChannelPresence {
                        guild_id:     vs.guild_id,
                        channel_id:   cid,
                        channel_name: cname,
                     }),
                  );
               },
               None => self.update_presence(cx, &uid, None),
            }
         },
         _ => {},
      }
   }

   fn on_incoming_message(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      let settings = *cx.settings();
      if !self.enabled || !settings.show_in_messages || self.presence.is_empty() {
         return Verdict::Pass;
      }
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(uid) = msg
         .get("author")
         .and_then(|author| json_id_str(author.get("id")))
      else {
         return Verdict::Pass;
      };
      let Some(presence) = self.presence.get(&uid) else {
         return Verdict::Pass;
      };
      let badge = format!(" [🔊 {}]", presence.channel_name);
      let Some(author) = msg.get_mut("author").and_then(Value::as_object_mut) else {
         return Verdict::Pass;
      };
      if let Some(gn) = author.get("global_name").and_then(Value::as_str) {
         if !gn.is_empty() && !gn.contains("[🔊 ") {
            author.insert(
               "global_name".to_owned(),
               Value::String(format!("{gn}{badge}")),
            );
            return serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified);
         }
      }
      if let Some(un) = author.get("username").and_then(Value::as_str) {
         if !un.is_empty() && !un.contains("[🔊 ") {
            author.insert("username".to_owned(), Value::String(format!("{un}{badge}")));
            return serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified);
         }
      }
      Verdict::Pass
   }
}

#[cfg(test)] mod tests;
