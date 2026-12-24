//! WASM port of `UserVoiceShow` (`userVoiceShow`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;
mod state;

use std::collections::BTreeMap;

use gateway::{
   ChannelPayload,
   GuildPayload,
   ReadyPayload,
   VoiceStatePayload,
   VoiceStatesPayload,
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
   build_css,
   surface_specs,
};

const MAX_VOICE_STATE_ENTRIES: usize = 1024;
/// Channels of all servers one can talk in.
const MAX_CHANNEL_NAMES: usize = 8192;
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
   /// The same people by [`VoiceChannelPresence::since`].
   presence_order: BTreeMap<u64, String>,
   /// Who has badges, and the channel they name.
   badged:         BTreeMap<String, String>,
   /// The surfaces of [`surface_specs`] these people have them on.
   badged_on:      [bool; 3],
}

impl Default for UserVoiceShow {
   fn default() -> Self {
      Self {
         enabled:        false,
         channel_names:  BoundedCache::new(MAX_CHANNEL_NAMES),
         presence:       BTreeMap::new(),
         presence_order: BTreeMap::new(),
         badged:         BTreeMap::new(),
         badged_on:      [false; 3],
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
      const VOICE: u64 = 2;
      const GROUP: u64 = 3;
      const STAGE: u64 = 13;
      if channel
         .kind
         .is_some_and(|kind| !matches!(kind, VOICE | GROUP | STAGE))
      {
         return None;
      }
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

   /// Works in that somebody joined, moved or left. `false` if nothing is to
   /// be shown differently, as when people mute themselves.
   fn change_voice_state(&mut self, state: VoiceStatePayload, account: Option<&str>) -> bool {
      let Some(user_id) = state.user_id else {
         return false;
      };
      let Some(channel_id) = state.channel_id else {
         return self.leave(&user_id, state.guild_id.as_deref());
      };
      let channel_name = self
         .channel_names
         .get(&channel_id)
         .cloned()
         .unwrap_or_else(|| "Voice".to_owned());
      let known = self.presence.get(&user_id);
      let changed = known.is_none_or(|known| known.channel_name != channel_name);
      let since = match known {
         Some(known) => known.since,
         None => self.make_room_for(&user_id),
      };
      self.presence.insert(user_id, VoiceChannelPresence {
         account: account.map(str::to_owned),
         guild_id: state.guild_id,
         channel_id,
         channel_name,
         since,
      });
      changed
   }

   /// The place of somebody new. Who came first is forgotten when there are too
   /// many.
   fn make_room_for(&mut self, user_id: &str) -> u64 {
      while self.presence.len() >= MAX_VOICE_STATE_ENTRIES {
         let Some((_, oldest)) = self.presence_order.pop_first() else {
            break;
         };
         self.presence.remove(&oldest);
      }
      let since = self
         .presence_order
         .last_key_value()
         .map_or(0, |(last, _)| last + 1);
      self.presence_order.insert(since, user_id.to_owned());
      since
   }

   /// Whoever left this server may be in voice elsewhere by now.
   fn leave(&mut self, user_id: &str, guild_id: Option<&str>) -> bool {
      let known = self.presence.get(user_id);
      let Some(known) = known.filter(|known| known.guild_id.as_deref() == guild_id) else {
         return false;
      };
      self.presence_order.remove(&known.since);
      self.presence.remove(user_id);
      true
   }

   fn forget(&mut self, gone: impl Fn(&VoiceChannelPresence) -> bool) {
      let order = &mut self.presence_order;
      self.presence.retain(|_, presence| {
         let gone = gone(presence);
         if gone {
            order.remove(&presence.since);
         }
         !gone
      });
   }

   fn ingest_guild(&mut self, guild: GuildPayload, account: Option<&str>) {
      let changed = guild.partial_updates.and_then(|partial| partial.channels);
      for channel in guild.channels.into_iter().chain(changed).flatten() {
         self.record_channel(channel);
      }
      for mut state in guild.voice_states.into_iter().flatten() {
         state.guild_id.clone_from(&guild.id);
         self.change_voice_state(state, account);
      }
   }

   /// Gives the newest people their badges, as many as the host takes, and
   /// removes all others.
   fn sync_badges(&mut self, cx: &mut Cx<'_, UserVoiceShowSettings>) {
      let settings = *cx.settings();
      let surfaces = surface_specs(settings);
      let on = surfaces.map(|(_, on, _)| on);
      let was_on = std::mem::replace(&mut self.badged_on, on);
      // No more people with one surface than with all: this runs at every
      // change, and the budget of a short event is small.
      let most = if on.contains(&true) {
         MAX_HOST_BADGES / on.len()
      } else {
         0
      };
      let wanted: BTreeMap<&str, &str> = self
         .presence_order
         .values()
         .rev()
         .take(most)
         .filter_map(|user| {
            Some((
               user.as_str(),
               self.presence.get(user)?.channel_name.as_str(),
            ))
         })
         .collect();
      // These first, so that the host never has too many.
      self.badged.retain(|user, _| {
         let stays = wanted.contains_key(user.as_str());
         for ((_, on, prefix), was_on) in surfaces.into_iter().zip(was_on) {
            if was_on && !(on && stays) {
               let _ = cx.ui().remove_badge(&format!("{prefix}{user}"));
            }
         }
         stays
      });
      for (user, channel) in wanted {
         let same = self.badged.get(user).is_some_and(|named| named == channel);
         for ((surface, on, prefix), was_on) in surfaces.into_iter().zip(was_on) {
            if on && !(was_on && same) {
               let _ = cx.ui().upsert_badge(&UiBadge {
                  id: format!("{prefix}{user}"),
                  target_id: user.to_owned(),
                  surface,
                  text: format!("🔊 {channel}"),
                  tooltip: Some(format!("In voice channel: {channel}")),
                  color_hex: None,
               });
            }
         }
         if !same {
            self.badged.insert(user.to_owned(), channel.to_owned());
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
      self.sync_badges(cx);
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
      self.sync_badges(cx);
   }

   fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      let account = event.current_user_id.as_deref();
      match event.name.as_str() {
         // The second one tells who was in a voice channel when Discord
         // connected.
         "READY" | "READY_SUPPLEMENTAL" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            if event.name == "READY" {
               self.forget(|presence| presence.account.as_deref() == account);
            }
            for guild in ready.guilds.into_iter().flatten() {
               self.ingest_guild(guild, account);
            }
            self.sync_badges(cx);
         },
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
               return;
            };
            self.ingest_guild(guild, account);
            self.sync_badges(cx);
         },
         "GUILD_DELETE" => {
            let Ok(GuildPayload { id: Some(id), .. }) = serde_json::from_str(&event.payload_json)
            else {
               return;
            };
            // Another account may still be there.
            self.forget(|presence| {
               presence.guild_id.as_ref() == Some(&id) && presence.account.as_deref() == account
            });
            self.sync_badges(cx);
         },
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            let Some((cid, cname)) = self.record_channel(ch) else {
               return;
            };
            for presence in self.presence.values_mut() {
               if presence.channel_id == cid {
                  presence.channel_name.clone_from(&cname);
               }
            }
            self.sync_badges(cx);
         },
         "VOICE_STATE_UPDATE" => {
            let Ok(state) = serde_json::from_str::<VoiceStatePayload>(&event.payload_json) else {
               return;
            };
            if self.change_voice_state(state, account) {
               self.sync_badges(cx);
            }
         },
         "VOICE_STATE_UPDATE_BATCH" | "PASSIVE_UPDATE_V2" => {
            let Ok(states) = serde_json::from_str::<VoiceStatesPayload>(&event.payload_json) else {
               return;
            };
            let mut changed = false;
            for user in states.removed_voice_states.iter().flatten() {
               if let Some(user) = json_id_str(Some(user)) {
                  changed |= self.leave(&user, states.guild_id.as_deref());
               }
            }
            for mut state in states.voice_states.into_iter().flatten() {
               state.guild_id = state.guild_id.or_else(|| states.guild_id.clone());
               changed |= self.change_voice_state(state, account);
            }
            if changed {
               self.sync_badges(cx);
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
