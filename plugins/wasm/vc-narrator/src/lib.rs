//! WASM port of `VcNarrator` (`vcNarrator`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod format;
mod gateway;

pub use format::{
   NarratorEvent,
   NarratorIdentity,
   VcNarratorSettings,
   format_narrator_announcement,
   strip_non_latin,
};
use gateway::{
   ChannelPayload,
   GuildCreatePayload,
   ReadyPayload,
   ReadySupplementalPayload,
   UserPayload,
   VoiceStateBatchPayload,
   VoiceStatePayload,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   GatewayEvent,
   Plugin,
   PluginError,
   PluginManifest,
};

const MAX_VOICE_STATE_ENTRIES: usize = 1024;
/// Voice channels of all servers, somebody may be on two hundred of them.
const MAX_CHANNEL_NAMES: usize = 8192;
const MAX_USER_NAME_ENTRIES: usize = 4 * MAX_VOICE_STATE_ENTRIES;
const MAX_OWN_SESSIONS: usize = 8;

/// Tracked voice state snapshot for transition detection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackedVoiceState {
   pub channel_id: Option<String>,
   pub self_mute:  bool,
   pub self_deaf:  bool,
}

/// `(username, global_name)` remembered for voice states without a `member`
/// object.
type UserName = (String, Option<String>);

/// Classifies a voice state transition into the narrator event to announce, if
/// any.
pub fn classify_voice_state_transition(
   is_self: bool,
   prev: &TrackedVoiceState,
   next: &TrackedVoiceState,
   my_channel: Option<&str>,
) -> Option<NarratorEvent> {
   if is_self {
      return match (prev.channel_id.as_deref(), next.channel_id.as_deref()) {
         (None, Some(_)) => Some(NarratorEvent::Join),
         (Some(_), None) => Some(NarratorEvent::Leave),
         (Some(old), Some(new)) if old != new => Some(NarratorEvent::Move),
         (Some(_), Some(_)) => {
            if next.self_deaf != prev.self_deaf {
               Some(if next.self_deaf {
                  NarratorEvent::Deafen
               } else {
                  NarratorEvent::Undeafen
               })
            } else if next.self_mute != prev.self_mute {
               Some(if next.self_mute {
                  NarratorEvent::Mute
               } else {
                  NarratorEvent::Unmute
               })
            } else {
               None
            }
         },
         (None, None) => None,
      };
   }

   let my_ch = my_channel?;
   if prev.channel_id == next.channel_id {
      return None;
   }
   match (prev.channel_id.as_deref(), next.channel_id.as_deref()) {
      (None, Some(c)) if c == my_ch => Some(NarratorEvent::Join),
      (Some(old), None) if old == my_ch => Some(NarratorEvent::Leave),
      (Some(old), Some(c)) if c == my_ch && old != my_ch => Some(NarratorEvent::Join),
      (Some(old), Some(c)) if old == my_ch && c != my_ch => Some(NarratorEvent::Leave),
      _ => None,
   }
}

#[phencord_sdk::plugin(
    id = "vcNarrator",
    name = "VcNarrator",
    description = "Says out loud who joins or leaves your voice channel, and when you mute yourself",
    authors = ["aerosstube"],
    tags = ["Voice", "Accessibility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Narrator],
)]
#[derive(Debug)]
pub struct VcNarrator {
   enabled:       bool,
   channel_names: BoundedCache<String>,
   voice_states:  BoundedCache<TrackedVoiceState>,
   user_names:    BoundedCache<UserName>,
   own_sessions:  BoundedCache<String>,
}

impl Default for VcNarrator {
   fn default() -> Self {
      Self {
         enabled:       false,
         channel_names: BoundedCache::new(MAX_CHANNEL_NAMES),
         voice_states:  BoundedCache::new(MAX_VOICE_STATE_ENTRIES),
         user_names:    BoundedCache::new(MAX_USER_NAME_ENTRIES),
         own_sessions:  BoundedCache::new(MAX_OWN_SESSIONS),
      }
   }
}

impl VcNarrator {
   pub fn tracked_voice_state(&self, user_id: &str) -> Option<&TrackedVoiceState> {
      self.voice_states.get(user_id)
   }

   pub fn lookup_channel_name(&self, channel_id: &str) -> Option<&str> {
      self.channel_names.get(channel_id).map(String::as_str)
   }

   fn resolve_current_user_id(
      cx: &mut Cx<'_, VcNarratorSettings>,
      event: &GatewayEvent,
   ) -> Option<String> {
      event
         .current_user_id
         .as_deref()
         .map(str::trim)
         .filter(|id| !id.is_empty())
         .map(str::to_owned)
         .or_else(|| {
            cx.gateway()
               .current_user_id()
               .ok()
               .flatten()
               .map(|id| id.trim().to_owned())
               .filter(|id| !id.is_empty())
         })
   }

   fn record_channel(&mut self, channel: ChannelPayload) {
      if !channel.can_hold_a_call() {
         return;
      }
      if let (Some(id), Some(name)) = (channel.id, channel.name) {
         let trimmed = name.trim();
         if !trimmed.is_empty() {
            self.channel_names.insert(id, trimmed.to_owned());
         }
      }
   }

   fn remember_user(&mut self, user: UserPayload) {
      if let (Some(id), Some(username)) = (user.id, user.username) {
         self.user_names.insert(id, (username, user.global_name));
      }
   }

   fn is_other_device(&self, uid: &str, session_id: Option<&str>) -> bool {
      match (self.own_sessions.get(uid).map(String::as_str), session_id) {
         (Some(own), Some(session)) => own != session,
         _ => false,
      }
   }

   fn ingest_voice_states(&mut self, self_id: Option<&str>, states: Vec<VoiceStatePayload>) {
      for vs in states {
         let Some(uid) = vs.user_id else {
            continue;
         };
         let other_device =
            self_id == Some(uid.as_str()) && self.is_other_device(&uid, vs.session_id.as_deref());
         self.voice_states.insert(uid, TrackedVoiceState {
            channel_id: vs.channel_id.filter(|_| !other_device),
            self_mute:  vs.self_mute,
            self_deaf:  vs.self_deaf,
         });
      }
   }

   fn handle_voice_state_update(
      &mut self,
      cx: &mut Cx<'_, VcNarratorSettings>,
      self_id: Option<&str>,
      data: VoiceStatePayload,
   ) {
      let Some(uid) = data.user_id else {
         return;
      };
      let member_user = data.member.as_ref().and_then(|m| m.user.as_ref());
      if let Some(u) = member_user {
         if let (Some(id), Some(username)) = (u.id.as_ref(), u.username.as_ref()) {
            self
               .user_names
               .insert(id.clone(), (username.clone(), u.global_name.clone()));
         }
      }

      let is_self = self_id == Some(uid.as_str());
      let other_device = is_self && self.is_other_device(&uid, data.session_id.as_deref());
      let next = TrackedVoiceState {
         // The own account in voice on another device is not this client's
         // call.
         channel_id: data.channel_id.filter(|_| !other_device),
         self_mute:  data.self_mute,
         self_deaf:  data.self_deaf,
      };

      let prev = self.voice_states.get(&uid).cloned().unwrap_or_default();
      let my_channel = self_id
         .and_then(|me| self.voice_states.get(me))
         .and_then(|state| state.channel_id.clone());
      self.voice_states.insert(uid.clone(), next.clone());

      let Some(ev) = classify_voice_state_transition(is_self, &prev, &next, my_channel.as_deref())
      else {
         return;
      };

      let known = self.user_names.get(&uid);
      let username = member_user
         .and_then(|u| u.username.as_deref())
         .or_else(|| known.map(|(name, _)| name.as_str()))
         .unwrap_or(if is_self { "You" } else { "Someone" });
      let display_name = member_user
         .and_then(|u| u.global_name.as_deref())
         .or_else(|| known.and_then(|(_, global)| global.as_deref()));
      let nickname = data.member.as_ref().and_then(|m| m.nick.as_deref());

      let target_ch = match ev {
         NarratorEvent::Leave => prev.channel_id.as_deref().or(next.channel_id.as_deref()),
         _ => next.channel_id.as_deref().or(prev.channel_id.as_deref()),
      };
      let channel_name = target_ch
         .and_then(|id| self.channel_names.get(id).cloned())
         .unwrap_or_else(|| "voice".to_owned());

      let settings = cx.settings().clone();
      let identity = NarratorIdentity {
         username,
         display_name,
         nickname,
         channel_name: &channel_name,
         is_self,
      };
      if let Some(utt) = format_narrator_announcement(&settings, ev, identity) {
         let _ = cx.voice().narrator_speak(&utt);
      }
   }
}

impl Plugin for VcNarrator {
   type Settings = VcNarratorSettings;

   fn manifest() -> PluginManifest {
      VcNarrator::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
      self.channel_names.clear();
      self.voice_states.clear();
      self.user_names.clear();
      self.own_sessions.clear();
      let _ = cx.voice().narrator_stop();
   }

   fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            let self_id =
               Self::resolve_current_user_id(cx, event).or_else(|| ready.user.and_then(|u| u.id));
            if let (Some(me), Some(session)) = (self_id.clone(), ready.session_id) {
               self.own_sessions.insert(me, session);
            }
            for user in ready.users.into_iter().flatten() {
               self.remember_user(user);
            }
            for guild in ready.guilds.into_iter().flatten() {
               for ch in guild.channels.into_iter().flatten() {
                  self.record_channel(ch);
               }
               // Partial-mode guilds carry only changed channels under
               // `partial_updates`.
               if let Some(partial) = guild.partial_updates {
                  for ch in partial.channels.into_iter().flatten() {
                     self.record_channel(ch);
                  }
               }
               if let Some(states) = guild.voice_states {
                  self.ingest_voice_states(self_id.as_deref(), states);
               }
            }
         },
         "READY_SUPPLEMENTAL" => {
            let Ok(supp) = serde_json::from_str::<ReadySupplementalPayload>(&event.payload_json)
            else {
               return;
            };
            let self_id = Self::resolve_current_user_id(cx, event);
            for guild in supp.guilds.into_iter().flatten() {
               if let Some(states) = guild.voice_states {
                  self.ingest_voice_states(self_id.as_deref(), states);
               }
            }
         },
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<GuildCreatePayload>(&event.payload_json) else {
               return;
            };
            let self_id = Self::resolve_current_user_id(cx, event);
            let changed = guild.partial_updates.and_then(|partial| partial.channels);
            for ch in guild.channels.into_iter().chain(changed).flatten() {
               self.record_channel(ch);
            }
            for member in guild.members.into_iter().flatten() {
               if let Some(user) = member.user {
                  self.remember_user(user);
               }
            }
            if let Some(states) = guild.voice_states {
               self.ingest_voice_states(self_id.as_deref(), states);
            }
         },
         "CALL_CREATE" | "VOICE_STATE_UPDATE_BATCH" => {
            let Ok(batch) = serde_json::from_str::<VoiceStateBatchPayload>(&event.payload_json)
            else {
               return;
            };
            let self_id = Self::resolve_current_user_id(cx, event);
            if let Some(states) = batch.voice_states {
               self.ingest_voice_states(self_id.as_deref(), states);
            }
         },
         "VOICE_STATE_UPDATE" => {
            let Ok(vs) = serde_json::from_str::<VoiceStatePayload>(&event.payload_json) else {
               return;
            };
            let self_id = Self::resolve_current_user_id(cx, event);
            self.handle_voice_state_update(cx, self_id.as_deref(), vs);
         },
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            self.record_channel(ch);
         },
         _ => {},
      }
   }
}

#[cfg(test)] mod tests;
