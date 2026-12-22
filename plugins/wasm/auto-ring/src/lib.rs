//! `AutoRing` (`autoRing`): keeps ringing somebody in a DM or group DM call
//! until they join.
//!
//! It is chosen per person from the user context menu, holds a timer only while
//! somebody is being rung, and stops when they join or decline, the user leaves
//! the call, or the time limit is reached.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod settings;
mod state;

use std::collections::BTreeMap;

use phencord_sdk::{
   Cx,
   CxV2,
   DynamicMenuItem,
   GatewayEvent,
   HostError,
   MenuKind,
   MenuTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestResponse,
   RestRoute,
   SettingValue,
   ToastKind,
};
pub use settings::AutoRingSettings;
use state::{
   CallPayload,
   RingState,
   StopReason,
   VoiceStatePayload,
   retry_after_ms,
};

const MENU_TOGGLE_ID: &str = "auto-ring:toggle";
const TIMER_INTERVAL_MS: u64 = 1_000;

#[phencord_sdk::plugin_v2(
    id = "autoRing",
    name = "AutoRing",
    description = "Adds 'Auto Ring until joined' to the user menu in DM and group calls, which rings somebody again whenever the ring runs out.",
    authors = ["104316stu"],
    tags = ["Voice", "Friends"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, Notifications],
    needs_v2 = [ContextMenus, DiscordRestWrite, Timers],
    gateway_events = ["CALL_CREATE", "CALL_UPDATE", "CALL_DELETE", "VOICE_STATE_UPDATE"],
    hooks = [GatewayEvent, AsyncCallbacks, MenuContributor, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct AutoRing {
   enabled:   bool,
   state:     RingState,
   timer_id:  Option<u64>,
   in_flight: BTreeMap<u64, String>,
}

impl AutoRing {
   fn toast(cx: &mut CxV2<'_, AutoRingSettings>, text: &str, kind: ToastKind) {
      if cx.settings().notify {
         let _ = cx.system().show_typed_toast(text, kind);
      }
   }

   fn stopped(cx: &mut CxV2<'_, AutoRingSettings>, reason: StopReason) {
      let (text, kind) = match reason {
         StopReason::Joined => ("Auto Ring stopped: they joined", ToastKind::Success),
         StopReason::TimedOut => ("Auto Ring gave up: nobody joined", ToastKind::Info),
         StopReason::EndedEarly => ("Auto Ring stopped: the ring was ended", ToastKind::Info),
         StopReason::Refused => {
            (
               "Auto Ring stopped: Discord refused the ring",
               ToastKind::Failure,
            )
         },
      };
      Self::toast(cx, text, kind);
   }

   /// Rings whoever is due, and keeps the timer only while there is somebody
   /// to ring.
   fn drive(&mut self, cx: &mut CxV2<'_, AutoRingSettings>, now_ms: u64) {
      let settings = *cx.settings();
      if self.state.expire(now_ms, settings.max_duration_ms()) > 0 {
         Self::stopped(cx, StopReason::TimedOut);
      }
      if let Some(channel_id) = self.state.own_call().map(str::to_owned) {
         for user_id in self.state.due(now_ms, settings.min_gap_ms()) {
            if self.in_flight.values().any(|id| *id == user_id) {
               continue;
            }
            let route = RestRoute::RingCall(channel_id.clone(), vec![user_id.clone()]);
            match cx.rest().rest_send(&route) {
               Ok(req_id) => {
                  self.state.on_ring_sent(&user_id, now_ms);
                  self.in_flight.insert(req_id, user_id);
               },
               Err(err) => {
                  cx.log()
                     .warn(&format!("autoRing: could not send a ring: {err:?}"));
                  if self.state.on_ring_failed(&user_id, now_ms, 0) {
                     Self::stopped(cx, StopReason::Refused);
                  }
               },
            }
         }
      }
      self.sync_timer(cx);
   }

   fn sync_timer(&mut self, cx: &mut CxV2<'_, AutoRingSettings>) {
      match (self.state.has_targets(), self.timer_id) {
         (true, None) => {
            match cx.system().set_timer(TIMER_INTERVAL_MS, true) {
               Ok(id) => self.timer_id = Some(id),
               Err(err) => {
                  cx.log()
                     .warn(&format!("autoRing: could not start the timer: {err:?}"));
               },
            }
         },
         (false, Some(id)) => {
            let _ = cx.system().cancel_timer(id);
            self.timer_id = None;
         },
         _ => {},
      }
   }

   fn on_voice_state(&mut self, cx: &mut CxV2<'_, AutoRingSettings>, payload: &VoiceStatePayload) {
      let is_own = cx
         .gateway()
         .is_own_account(&payload.user_id)
         .unwrap_or(false);
      if is_own {
         self.state.on_own_voice(payload);
      } else if self.state.on_other_voice(payload) {
         Self::stopped(cx, StopReason::Joined);
      }
   }

   fn on_call(&mut self, cx: &mut CxV2<'_, AutoRingSettings>, payload: &CallPayload, now_ms: u64) {
      for voice in payload.voice_states.iter().flatten() {
         self.on_voice_state(cx, &VoiceStatePayload {
            user_id:    voice.user_id.clone(),
            channel_id: Some(payload.channel_id.clone()),
            guild_id:   None,
         });
      }
      if !self.state.on_call(payload, now_ms).is_empty() {
         Self::stopped(cx, StopReason::EndedEarly);
      }
   }
}

impl Plugin for AutoRing {
   type Settings = AutoRingSettings;

   fn manifest() -> PluginManifest {
      AutoRing::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for AutoRing {
   fn manifest_v2() -> PluginManifestV2 {
      AutoRing::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui_tap().register_menu_contributor(&[MenuKind::User])?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.state = RingState::default();
      for req_id in std::mem::take(&mut self.in_flight).into_keys() {
         let _ = cx.rest().cancel_request(req_id);
      }
      self.sync_timer(cx);
      let _ = cx.ui_tap().unregister_menu_contributors();
   }

   fn on_setting_changed_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      // Every setting is read where it is used.
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      match event.name.as_str() {
         "CALL_CREATE" | "CALL_UPDATE" => {
            let Ok(payload) = serde_json::from_str::<CallPayload>(&event.payload_json) else {
               return;
            };
            self.on_call(cx, &payload, now_ms);
         },
         "CALL_DELETE" => {
            let Ok(payload) = serde_json::from_str::<CallPayload>(&event.payload_json) else {
               return;
            };
            self.state.on_call_deleted(&payload.channel_id);
         },
         "VOICE_STATE_UPDATE" => {
            let Ok(payload) = serde_json::from_str::<VoiceStatePayload>(&event.payload_json) else {
               return;
            };
            self.on_voice_state(cx, &payload);
         },
         _ => return,
      }
      if cx.settings().keep_own_calls_ringing && self.state.adopt_own_rings(now_ms) > 0 {
         Self::toast(cx, "Auto Ring is on for this call", ToastKind::Info);
      }
      self.sync_timer(cx);
   }

   fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _now_ms: u64) {
      if self.enabled && self.timer_id == Some(timer_id) {
         let now_ms = cx.time().now_ms().unwrap_or(0);
         self.drive(cx, now_ms);
      }
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      let Some(user_id) = self.in_flight.remove(&req_id) else {
         return;
      };
      let retry_ms = match res {
         Ok(resp) if (200..300).contains(&resp.status_code) => {
            self.state.on_ring_accepted(&user_id);
            return;
         },
         Ok(resp) if resp.status_code == 429 => retry_after_ms(&resp.body_json),
         Ok(resp) if (400..500).contains(&resp.status_code) => {
            cx.log().warn(&format!(
               "autoRing: Discord refused a ring: HTTP {}",
               resp.status_code
            ));
            if self.state.is_target(&user_id) {
               self.state.dismiss(&user_id);
               Self::stopped(cx, StopReason::Refused);
               self.sync_timer(cx);
            }
            return;
         },
         _ => 0,
      };
      let now_ms = cx.time().now_ms().unwrap_or(0);
      if self.state.on_ring_failed(&user_id, now_ms, retry_ms) {
         Self::stopped(cx, StopReason::Refused);
         self.sync_timer(cx);
      }
   }

   fn build_menu_items(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      if !self.enabled || target.kind != MenuKind::User {
         return Vec::new();
      }
      let Some(user_id) = target.user_id.as_deref() else {
         return Vec::new();
      };
      let label = if self.state.is_target(user_id) {
         "Stop Auto Ring"
      } else if self.state.can_target(user_id)
         && !cx.gateway().is_own_account(user_id).unwrap_or(true)
      {
         "Auto Ring until joined"
      } else {
         return Vec::new();
      };
      vec![DynamicMenuItem {
         item_id:  MENU_TOGGLE_ID.to_owned(),
         label:    label.to_owned(),
         sublabel: None,
         danger:   false,
         disabled: false,
      }]
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      if !self.enabled || item_id != MENU_TOGGLE_ID {
         return;
      }
      let Some(user_id) = target.user_id.as_deref() else {
         return;
      };
      let now_ms = cx.time().now_ms().unwrap_or(0);
      if self.state.is_target(user_id) {
         self.state.dismiss(user_id);
         Self::toast(cx, "Auto Ring is off", ToastKind::Info);
      } else if self.state.can_target(user_id) {
         self.state.start(user_id, now_ms);
         Self::toast(cx, "Auto Ring is on", ToastKind::Success);
      }
      self.drive(cx, now_ms);
   }
}

#[cfg(test)] mod tests;
