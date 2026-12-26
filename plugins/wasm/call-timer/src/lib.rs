//! WASM port of `CallTimer` (`callTimer`).
//!
//! Phencord draws both times: the one of the call below the channel in the
//! voice panel, and the one of somebody else in the card that Discord shows for
//! a person in a voice channel. The plugin tells who joined when.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod state;

use std::collections::{
   BTreeMap,
   VecDeque,
};

use phencord_sdk::{
   Cx,
   GatewayEvent,
   Plugin,
   PluginError,
   PluginManifest,
   SettingValue,
   UiPanelItem,
};
use serde_json::json;
pub use state::{
   CallTimerFormat,
   CallTimerSettings,
   format_call_duration,
};
use state::{
   Supplemental,
   VoiceStateUpdatePayload,
   VoiceStates,
};

pub const PANEL_ITEM_ID: &str = "call-timer:active";
/// Who joined when, for the card of a person.
pub const PEOPLE_ITEM_ID: &str = "call-timer:people";
const MAX_PEOPLE: usize = 4_096;
/// People in one panel item, whose text may have 2 KiB.
const MAX_PEOPLE_PER_ITEM: usize = 40;

#[phencord_sdk::plugin(
    id = "callTimer",
    name = "CallTimer",
    description = "Tells you in a pop-up how long a call lasted once you leave",
    authors = ["aerosstube"],
    tags = ["Voice", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, UiSurface],
)]
#[derive(Debug, Default)]
pub struct CallTimer {
   enabled:              bool,
   active_call_start_ms: Option<u64>,
   active_channel_id:    Option<String>,
   last_panel_text:      Option<String>,
   people:               People,
}

/// Where a person is.
#[derive(Debug)]
struct Person {
   channel:   String,
   /// Unix time in milliseconds, `None` if it is not known.
   joined_ms: Option<u64>,
}

/// Everybody in the voice channels of the account.
#[derive(Debug, Default)]
struct People {
   known:  BTreeMap<String, Person>,
   order:  VecDeque<String>,
   /// What Phencord does not know yet, `None` for somebody who left.
   untold: BTreeMap<String, Option<u64>>,
}

impl People {
   fn tell(&mut self, id: String, joined_ms: Option<u64>) {
      self.untold.insert(id, joined_ms);
   }

   fn leave(&mut self, id: &str) {
      if self.known.remove(id).is_some() {
         self.order.retain(|known| known != id);
         self.tell(id.to_owned(), None);
      }
   }

   /// `id` is in `channel`. Muting and streaming say so again.
   fn join(&mut self, id: String, channel: String, joined_ms: Option<u64>) {
      if let Some(known) = self.known.get_mut(&id) {
         if known.channel == channel && (known.joined_ms.is_some() || joined_ms.is_none()) {
            return;
         }
         *known = Person { channel, joined_ms };
      } else {
         if self.known.len() >= MAX_PEOPLE {
            if let Some(oldest) = self.order.pop_front() {
               self.leave(&oldest);
            }
         }
         self.order.push_back(id.clone());
         self.known.insert(id.clone(), Person { channel, joined_ms });
      }
      self.tell(id, joined_ms);
   }

   /// Tells everybody again.
   fn tell_all(&mut self) {
      self.untold = self
         .known
         .iter()
         .filter_map(|(id, person)| Some((id.clone(), Some(person.joined_ms?))))
         .collect();
   }
}

impl CallTimer {
   pub fn active_channel_id(&self) -> Option<&str> {
      self.active_channel_id.as_deref()
   }

   fn resolve_current_user_id(
      cx: &mut Cx<'_, CallTimerSettings>,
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

   /// When the user of `data` joined, on the clock of `now_ms`: Discord tells
   /// how long ago that was, which counts for calls that were under way before.
   fn joined_ms(
      cx: &mut Cx<'_, CallTimerSettings>,
      data: &VoiceStateUpdatePayload,
      now_ms: u64,
   ) -> u64 {
      let ago = data
         .connected_ms()
         .zip(cx.time().unix_ms().ok())
         .map_or(0, |(joined, now)| now.saturating_sub(joined));
      now_ms.saturating_sub(ago)
   }

   fn sync_panel_item(&mut self, cx: &mut Cx<'_, CallTimerSettings>, now_ms: u64) {
      let format = cx.settings().format;
      if let Some(start_ms) = self.active_call_start_ms {
         let title = format_call_duration(now_ms.saturating_sub(start_ms), format);
         if self.last_panel_text.as_ref() == Some(&title) {
            return;
         }
         let item = UiPanelItem {
            id:        PANEL_ITEM_ID.to_owned(),
            title:     title.clone(),
            subtitle:  None,
            action_id: None,
         };
         self.last_panel_text = Some(title);
         let _ = cx.ui().upsert_panel_item(&item);
      } else if self.last_panel_text.take().is_some() {
         let _ = cx.ui().remove_panel_item(PANEL_ITEM_ID);
      }
   }

   /// Tells Phencord what changed about the people, `anew` from the start.
   fn sync_people(&mut self, cx: &mut Cx<'_, CallTimerSettings>, anew: bool) {
      let settings = *cx.settings();
      if !settings.show_in_hover_card {
         self.people.untold.clear();
         return;
      }
      if anew {
         self.people.tell_all();
      } else if self.people.untold.is_empty() {
         return;
      }
      let untold: Vec<_> = std::mem::take(&mut self.people.untold)
         .into_iter()
         .collect();
      let mut anew = anew;
      let mut parts = untold.chunks(MAX_PEOPLE_PER_ITEM);
      loop {
         let part = parts.next().unwrap_or_default();
         let item = UiPanelItem {
            id:        PEOPLE_ITEM_ID.to_owned(),
            title:     json!({
               "human": settings.format == CallTimerFormat::Human,
               "reset": anew,
               "people": part,
            })
            .to_string(),
            subtitle:  None,
            action_id: None,
         };
         if cx.ui().upsert_panel_item(&item).is_err() {
            cx.log()
               .warn("[callTimer] the times of others were not taken");
            return;
         }
         anew = false;
         if parts.len() == 0 {
            return;
         }
      }
   }

   fn leave_call(&mut self) {
      self.active_call_start_ms = None;
      self.active_channel_id = None;
   }

   /// Everybody who was in a voice channel before.
   fn meet(&mut self, states: Vec<VoiceStateUpdatePayload>) {
      for state in states {
         let joined_ms = state.connected_ms();
         if let (Some(user), Some(channel)) = (state.user_id, state.channel_id) {
            self.people.join(user, channel, joined_ms);
         }
      }
   }

   fn on_voice_state(
      &mut self,
      cx: &mut Cx<'_, CallTimerSettings>,
      data: VoiceStateUpdatePayload,
      is_self: bool,
   ) {
      let now_ms = cx.time().now_ms().unwrap_or(0);
      if is_self {
         match data.channel_id.as_deref() {
            Some(channel) if self.active_channel_id.as_deref() != Some(channel) => {
               if cx.settings().track_self {
                  self.active_call_start_ms = Some(Self::joined_ms(cx, &data, now_ms));
                  self.active_channel_id = Some(channel.to_owned());
               }
            },
            Some(_) => {},
            None => self.leave_call(),
         }
         self.sync_panel_item(cx, now_ms);
      }
      let Some(user) = data.user_id.clone() else {
         return;
      };
      let Some(channel) = data.channel_id.clone() else {
         self.people.leave(&user);
         return;
      };
      // Who comes in now joined now, unless Discord says otherwise.
      let is_new = self
         .people
         .known
         .get(&user)
         .is_none_or(|person| person.channel != channel);
      let joined_ms = data
         .connected_ms()
         .or_else(|| cx.time().unix_ms().ok().filter(|_| is_new));
      self.people.join(user, channel, joined_ms);
   }
}

impl Plugin for CallTimer {
   type Settings = CallTimerSettings;

   fn manifest() -> PluginManifest {
      CallTimer::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.sync_people(cx, true);
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      *self = Self::default();
      let _ = cx.ui().remove_panel_item(PANEL_ITEM_ID);
      let _ = cx.ui().remove_panel_item(PEOPLE_ITEM_ID);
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
      if !cx.settings().track_self {
         self.leave_call();
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      self.sync_panel_item(cx, now_ms);
      if cx.settings().show_in_hover_card {
         self.sync_people(cx, true);
      } else {
         let _ = cx.ui().remove_panel_item(PEOPLE_ITEM_ID);
      }
   }

   fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      let payload = event.payload_json.as_str();
      match event.name.as_str() {
         "VOICE_STATE_UPDATE" => {
            let Ok(data) = serde_json::from_str::<VoiceStateUpdatePayload>(payload) else {
               return;
            };
            let me = Self::resolve_current_user_id(cx, event);
            let is_self = data.user_id.is_some() && me == data.user_id;
            self.on_voice_state(cx, data, is_self);
         },
         "VOICE_STATE_UPDATE_BATCH" => {
            let Ok(batch) = serde_json::from_str::<VoiceStates>(payload) else {
               return;
            };
            let me = Self::resolve_current_user_id(cx, event);
            for data in batch.voice_states {
               let is_self = data.user_id.is_some() && me == data.user_id;
               self.on_voice_state(cx, data, is_self);
            }
         },
         // Another connection; the servers with their people follow.
         "READY" => {
            self.people = People::default();
            self.sync_people(cx, true);
            return;
         },
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<VoiceStates>(payload) else {
               return;
            };
            self.meet(guild.voice_states);
         },
         "READY_SUPPLEMENTAL" => {
            let Ok(ready) = serde_json::from_str::<Supplemental>(payload) else {
               return;
            };
            for guild in ready.guilds.unwrap_or_default() {
               self.meet(guild.voice_states);
            }
         },
         _ => return,
      }
      self.sync_people(cx, false);
   }

   fn on_tick(&mut self, cx: &mut Cx<'_, Self::Settings>, now_ms: u64) {
      if self.enabled && self.active_call_start_ms.is_some() {
         self.sync_panel_item(cx, now_ms);
      }
   }
}

#[cfg(test)] mod tests;
