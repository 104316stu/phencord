//! WASM port of `OnePingPerDM` (`onePingPerDM`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;
mod state;

use gateway::{
   ChannelPayload,
   IncomingMessagePayload,
   MessageAckPayload,
   ReadyPayload,
   ReadySupplementalPayload,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   CxV2,
   GatewayEvent,
   MessageAlertPolicy,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SoundDecision,
   Verdict,
   VoiceDecision,
   VoiceEvent,
};
pub use state::{
   DmChannelKind,
   DmPingChannelState,
   OnePingSettings,
   OnePingTracker,
};
use state::{
   MAX_CACHE_ENTRIES,
   MessageFacts,
   dm_kind_from_channel_type,
   message_dm_kind,
};

#[phencord_sdk::plugin_v2(
    id = "onePingPerDM",
    name = "OnePingPerDM",
    description = "Plays one sound per direct or group chat until you read it",
    authors = ["aerosstube"],
    tags = ["Notifications", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, Sound, Gateway],
    needs_v2 = [MessageAlertPolicy],
    gateway_events = [
        "READY",
        "READY_SUPPLEMENTAL",
        "CHANNEL_CREATE",
        "CHANNEL_UPDATE",
        "CHANNEL_DELETE",
        "MESSAGE_ACK",
    ],
    hooks = [GatewayEvent, IncomingMessage, VoiceEvent],
)]
#[derive(Debug)]
pub struct OnePingPerDm {
   enabled:         bool,
   tracker:         OnePingTracker,
   known_channels:  BoundedCache<DmChannelKind>,
   recent_messages: BoundedCache<MessageFacts>,
}

impl Default for OnePingPerDm {
   fn default() -> Self {
      Self {
         enabled:         false,
         tracker:         OnePingTracker::new(),
         known_channels:  BoundedCache::new(MAX_CACHE_ENTRIES),
         recent_messages: BoundedCache::new(MAX_CACHE_ENTRIES),
      }
   }
}

fn is_message_sound(name: &str) -> bool {
   matches!(name, "message1" | "message2" | "message3" | "discodo") || name.ends_with("_message1")
}

impl OnePingPerDm {
   fn remember_dm_channels(&mut self, channels: Vec<ChannelPayload>) {
      for ch in channels {
         if let (Some(id), Some(kind)) = (ch.id, ch.kind.and_then(dm_kind_from_channel_type)) {
            self.known_channels.insert(id, kind);
         }
      }
   }

   pub fn should_mute_message_ping(
      &mut self,
      channel_id: &str,
      message_id: &str,
      settings: OnePingSettings,
   ) -> bool {
      if !self.enabled {
         return false;
      }
      let known = self.known_channels.get(channel_id).copied();
      let mut facts = self
         .recent_messages
         .get(message_id)
         .copied()
         .unwrap_or_default();
      if let Some(muted) = facts.muted {
         return muted;
      }
      let Some(kind) = known.or(facts.kind) else {
         return false;
      };
      let play = self.tracker.should_play_ping(
         channel_id,
         kind,
         facts.mentions_me,
         facts.mentions_everyone,
         Some(message_id),
         settings,
      );
      facts.muted = Some(!play);
      self.recent_messages.insert(message_id.to_owned(), facts);
      !play
   }
}

impl Plugin for OnePingPerDm {
   type Settings = OnePingSettings;

   fn manifest() -> PluginManifest {
      OnePingPerDm::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      Ok(())
   }

   fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
      self.tracker.clear();
      self.known_channels.clear();
      self.recent_messages.clear();
   }

   fn on_gateway_event(&mut self, _cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            if let Some(chs) = ready.private_channels {
               self.remember_dm_channels(chs);
            }
         },
         "READY_SUPPLEMENTAL" => {
            let Ok(supp) = serde_json::from_str::<ReadySupplementalPayload>(&event.payload_json)
            else {
               return;
            };
            if let Some(chs) = supp.lazy_private_channels {
               self.remember_dm_channels(chs);
            }
         },
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            let (Some(id), Some(ch_type)) = (ch.id, ch.kind) else {
               return;
            };
            if let Some(kind) = dm_kind_from_channel_type(ch_type) {
               self.known_channels.insert(id, kind);
            } else {
               self.known_channels.remove(&id);
            }
         },
         "CHANNEL_DELETE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            if let Some(id) = ch.id {
               self.known_channels.remove(&id);
               self.tracker.mark_channel_read(&id);
            }
         },
         "MESSAGE_ACK" => {
            let Ok(ack) = serde_json::from_str::<MessageAckPayload>(&event.payload_json) else {
               return;
            };
            if let Some(ch) = ack.channel_id {
               self.tracker.mark_channel_read(&ch);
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
      if !self.enabled {
         return Verdict::Pass;
      }
      let Ok(msg) = serde_json::from_str::<IncomingMessagePayload>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(message_id) = msg.id.clone() else {
         return Verdict::Pass;
      };
      let Some(kind) = message_dm_kind(&msg) else {
         return Verdict::Pass;
      };
      let mentions_me = match msg.mentions.as_deref() {
         Some(mentions) if !mentions.is_empty() => {
            cx.gateway()
               .current_user_id()
               .ok()
               .flatten()
               .is_some_and(|me| {
                  mentions
                     .iter()
                     .any(|m| m.id.as_deref() == Some(me.as_str()))
               })
         },
         _ => false,
      };
      let mentions_everyone = msg.mention_everyone.unwrap_or(false);
      let mut facts = self
         .recent_messages
         .get(&message_id)
         .copied()
         .unwrap_or_default();
      facts.kind = Some(kind);
      facts.mentions_me = mentions_me;
      facts.mentions_everyone = mentions_everyone;
      self.recent_messages.insert(message_id, facts);
      Verdict::Pass
   }

   fn on_voice_event(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      event: &VoiceEvent,
   ) -> VoiceDecision {
      if !self.enabled {
         return VoiceDecision::Pass;
      }
      let VoiceEvent::SoundPlay(sound) = event else {
         return VoiceDecision::Pass;
      };
      if sound.is_ringtone || !is_message_sound(&sound.name) {
         return VoiceDecision::Pass;
      }
      let (Some(channel_id), Some(message_id)) = (
         sound
            .channel_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
         sound
            .message_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
      ) else {
         return VoiceDecision::Pass;
      };
      let settings = *cx.settings();
      if self.should_mute_message_ping(channel_id, message_id, settings) {
         VoiceDecision::Sound(SoundDecision {
            rename_to: None,
            volume:    0.0,
            mute:      true,
         })
      } else {
         VoiceDecision::Pass
      }
   }
}

impl PluginV2 for OnePingPerDm {
   fn manifest_v2() -> PluginManifestV2 {
      OnePingPerDm::manifest_v2()
   }

   /// Only with this policy Discord's sounds come with their channel and
   /// message. No channel in it means that the plugin decides about each sound.
   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.presence()
         .set_message_alert_mute(Some(&MessageAlertPolicy {
            enabled:           true,
            channel_to_affect: String::new(),
            allow_mentions:    false,
            allow_everyone:    false,
         }))?;
      cx.with_v1(|v1| self.enable(v1))
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      let _ = cx.presence().set_message_alert_mute(None);
      cx.with_v1(|v1| self.disable(v1));
   }
}

#[cfg(test)] mod tests;
