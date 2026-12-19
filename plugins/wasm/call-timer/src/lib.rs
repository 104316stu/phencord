//! WASM port of `CallTimer` (`callTimer`).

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
   UiBadge,
   UiPanelItem,
   UiSurfaceKind,
};
pub use state::{
   CallTimerFormat,
   CallTimerSettings,
   format_call_duration,
};
use state::{
   VoiceStateUpdatePayload,
   build_css,
};

pub const PANEL_ITEM_ID: &str = "call-timer:active";
pub const BADGE_PREFIX: &str = "call-timer:user:";
const CALL_ENDED_TOAST_MIN_MS: u64 = 3_000;
const MAX_VOICE_STATE_ENTRIES: usize = 1024;
const MAX_HOST_BADGES: usize = 256;
const MAX_TICK_BADGE_UPSERTS: usize = 64;

#[phencord_sdk::plugin(
    id = "callTimer",
    name = "CallTimer",
    description = "Adds a timer to vcs",
    authors = ["aerosstube"],
    tags = ["Voice", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, Notifications, DynamicTheme, UiSurface],
)]
#[derive(Debug, Default)]
pub struct CallTimer {
   enabled:              bool,
   active_call_start_ms: Option<u64>,
   active_channel_id:    Option<String>,
   active_is_self:       bool,
   user_join_times:      BTreeMap<String, u64>,
   user_join_order:      VecDeque<String>,
   emitted_badges:       VecDeque<String>,
   last_badge_texts:     BTreeMap<String, String>,
   last_panel_snapshot:  Option<(String, Option<String>)>,
   tick_cursor:          usize,
}

impl CallTimer {
   pub fn active_channel_id(&self) -> Option<&str> {
      self.active_channel_id.as_deref()
   }

   pub fn format_active_at(&self, now_ms: u64, format: CallTimerFormat) -> Option<String> {
      let start_ms = self.active_call_start_ms?;
      Some(format_call_duration(
         now_ms.saturating_sub(start_ms),
         format,
      ))
   }

   pub fn format_user_hover_at(
      &self,
      user_id: &str,
      now_ms: u64,
      settings: CallTimerSettings,
   ) -> Option<String> {
      if !self.enabled || !settings.show_in_hover_card {
         return None;
      }
      let join_ms = *self.user_join_times.get(user_id)?;
      Some(format_call_duration(
         now_ms.saturating_sub(join_ms),
         settings.format,
      ))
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

   fn sync_panel_item(&mut self, cx: &mut Cx<'_, CallTimerSettings>, now_ms: u64) {
      let format = cx.settings().format;
      if let Some(start_ms) = self.active_call_start_ms {
         let title = format_call_duration(now_ms.saturating_sub(start_ms), format);
         let subtitle = self.active_channel_id.clone();
         if self
            .last_panel_snapshot
            .as_ref()
            .is_some_and(|(t, s)| t == &title && s == &subtitle)
         {
            return;
         }
         let item = UiPanelItem {
            id:        PANEL_ITEM_ID.to_owned(),
            title:     title.clone(),
            subtitle:  subtitle.clone(),
            action_id: None,
         };
         self.last_panel_snapshot = Some((title, subtitle));
         let _ = cx.ui().upsert_panel_item(&item);
      } else if self.last_panel_snapshot.take().is_some() {
         let _ = cx.ui().remove_panel_item(PANEL_ITEM_ID);
      }
   }

   fn remove_badge_if_emitted(&mut self, cx: &mut Cx<'_, CallTimerSettings>, badge_id: &str) {
      self.last_badge_texts.remove(badge_id);
      if let Some(pos) = self.emitted_badges.iter().position(|id| id == badge_id) {
         self.emitted_badges.remove(pos);
         let _ = cx.ui().remove_badge(badge_id);
      }
   }

   fn clear_all_badges(&mut self, cx: &mut Cx<'_, CallTimerSettings>) {
      self.last_badge_texts.clear();
      while let Some(badge_id) = self.emitted_badges.pop_front() {
         let _ = cx.ui().remove_badge(&badge_id);
      }
   }

   fn clear_peer_state(&mut self, cx: &mut Cx<'_, CallTimerSettings>) {
      self.user_join_times.clear();
      self.user_join_order.clear();
      self.tick_cursor = 0;
      self.clear_all_badges(cx);
   }

   /// Upserts a peer's hover badge only when its formatted text changed.
   /// Returns `true` if a host `upsert_badge` call was emitted.
   fn sync_user_badge(
      &mut self,
      cx: &mut Cx<'_, CallTimerSettings>,
      user_id: &str,
      join_ms: u64,
      now_ms: u64,
   ) -> bool {
      let settings = *cx.settings();
      let badge_id = format!("{BADGE_PREFIX}{user_id}");
      if !settings.show_in_hover_card {
         self.remove_badge_if_emitted(cx, &badge_id);
         return false;
      }
      let text = format_call_duration(now_ms.saturating_sub(join_ms), settings.format);
      let already_emitted = self.emitted_badges.iter().any(|id| id == &badge_id);
      if already_emitted
         && self
            .last_badge_texts
            .get(&badge_id)
            .is_some_and(|prev| prev == &text)
      {
         return false;
      }
      if !already_emitted {
         while self.emitted_badges.len() >= MAX_HOST_BADGES {
            let Some(oldest) = self.emitted_badges.pop_front() else {
               break;
            };
            self.last_badge_texts.remove(&oldest);
            let _ = cx.ui().remove_badge(&oldest);
         }
         self.emitted_badges.push_back(badge_id.clone());
      }
      self.last_badge_texts.insert(badge_id.clone(), text.clone());
      let badge = UiBadge {
         id: badge_id,
         target_id: user_id.to_owned(),
         surface: UiSurfaceKind::UserProfile,
         text,
         tooltip: Some("Time in voice channel".to_owned()),
         color_hex: None,
      };
      let _ = cx.ui().upsert_badge(&badge);
      true
   }

   fn record_user_join(
      &mut self,
      cx: &mut Cx<'_, CallTimerSettings>,
      user_id: String,
      now_ms: u64,
   ) {
      // Preserve original join time on mute, deafen, or stream-toggle updates.
      if self.user_join_times.contains_key(&user_id) {
         return;
      }
      while self.user_join_times.len() >= MAX_VOICE_STATE_ENTRIES {
         let Some(oldest) = self.user_join_order.pop_front() else {
            break;
         };
         self.user_join_times.remove(&oldest);
         self.remove_badge_if_emitted(cx, &format!("{BADGE_PREFIX}{oldest}"));
      }
      self.user_join_order.push_back(user_id.clone());
      self.user_join_times.insert(user_id.clone(), now_ms);
      self.sync_user_badge(cx, &user_id, now_ms, now_ms);
   }

   fn record_user_leave(&mut self, cx: &mut Cx<'_, CallTimerSettings>, user_id: &str) {
      if self.user_join_times.remove(user_id).is_some() {
         if let Some(pos) = self.user_join_order.iter().position(|id| id == user_id) {
            self.user_join_order.remove(pos);
         }
         self.remove_badge_if_emitted(cx, &format!("{BADGE_PREFIX}{user_id}"));
      }
   }

   fn refresh_all_badges(&mut self, cx: &mut Cx<'_, CallTimerSettings>, now_ms: u64) {
      let settings = *cx.settings();
      if !settings.show_in_hover_card {
         self.clear_all_badges(cx);
         return;
      }
      let entries: Vec<(String, u64)> = self
         .user_join_times
         .iter()
         .take(MAX_HOST_BADGES)
         .map(|(uid, &join_ms)| (uid.clone(), join_ms))
         .collect();
      for (uid, join_ms) in entries {
         self.sync_user_badge(cx, &uid, join_ms, now_ms);
      }
   }

   fn refresh_emitted_badges_bounded(
      &mut self,
      cx: &mut Cx<'_, CallTimerSettings>,
      now_ms: u64,
      max_upserts: usize,
   ) {
      if !cx.settings().show_in_hover_card {
         self.clear_all_badges(cx);
         return;
      }
      let len = self.emitted_badges.len();
      if len == 0 {
         self.tick_cursor = 0;
         return;
      }
      let start = self.tick_cursor % len;
      let candidates: Vec<(String, u64)> = (0..len)
         .filter_map(|offset| {
            let badge_id = self.emitted_badges.get((start + offset) % len)?;
            let uid = badge_id.strip_prefix(BADGE_PREFIX)?;
            let &join_ms = self.user_join_times.get(uid)?;
            Some((uid.to_owned(), join_ms))
         })
         .collect();

      let mut upserts = 0usize;
      let mut visited = 0usize;
      for (uid, join_ms) in candidates {
         visited += 1;
         if self.sync_user_badge(cx, &uid, join_ms, now_ms) {
            upserts += 1;
            if upserts >= max_upserts {
               break;
            }
         }
      }
      self.tick_cursor = (start + visited) % len;
   }
}

impl Plugin for CallTimer {
   type Settings = CallTimerSettings;

   fn manifest() -> PluginManifest {
      CallTimer::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      let settings = *cx.settings();
      cx.ui().set_css(&build_css(settings))?;
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
      self.active_call_start_ms = None;
      self.active_channel_id = None;
      self.active_is_self = false;
      self.last_panel_snapshot = None;
      self.clear_peer_state(cx);
      let _ = cx.ui().remove_panel_item(PANEL_ITEM_ID);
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
      if self.active_is_self && !settings.track_self {
         self.active_call_start_ms = None;
         self.active_channel_id = None;
         self.active_is_self = false;
         self.clear_peer_state(cx);
      }
      let _ = cx.ui().set_css(&build_css(settings));
      let now_ms = cx.time().now_ms().unwrap_or(0);
      self.sync_panel_item(cx, now_ms);
      self.refresh_all_badges(cx, now_ms);
   }

   fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled || event.name != "VOICE_STATE_UPDATE" {
         return;
      }
      let Ok(data) = serde_json::from_str::<VoiceStateUpdatePayload>(&event.payload_json) else {
         return;
      };
      let Some(user_id) = data.user_id else {
         return;
      };
      let self_id = Self::resolve_current_user_id(cx, event);
      let is_self = self_id.as_deref() == Some(user_id.as_str());
      let now_ms = cx.time().now_ms().unwrap_or(0);

      if is_self {
         match data.channel_id.as_deref() {
            Some(ch) => {
               if self.active_channel_id.as_deref() != Some(ch) {
                  self.clear_peer_state(cx);
                  if cx.settings().track_self {
                     self.active_call_start_ms = Some(now_ms);
                     self.active_channel_id = Some(ch.to_owned());
                     self.active_is_self = true;
                     self.sync_panel_item(cx, now_ms);
                  }
               }
            },
            None => {
               self.clear_peer_state(cx);
               self.active_channel_id = None;
               self.active_is_self = false;
               if let Some(start_ms) = self.active_call_start_ms.take() {
                  self.sync_panel_item(cx, now_ms);
                  let elapsed_ms = now_ms.saturating_sub(start_ms);
                  if elapsed_ms >= CALL_ENDED_TOAST_MIN_MS {
                     let text = format_call_duration(elapsed_ms, cx.settings().format);
                     let _ = cx
                        .ui()
                        .show_toast("Call Ended", &format!("Voice call duration: {text}"));
                  }
               }
            },
         }
      } else if let Some(ch) = data.channel_id.as_deref() {
         if self.active_channel_id.as_deref() == Some(ch) {
            self.record_user_join(cx, user_id, now_ms);
         } else {
            self.record_user_leave(cx, &user_id);
         }
      } else {
         self.record_user_leave(cx, &user_id);
      }
   }

   fn on_tick(&mut self, cx: &mut Cx<'_, Self::Settings>, now_ms: u64) {
      if !self.enabled {
         return;
      }
      if self.active_call_start_ms.is_some() {
         self.sync_panel_item(cx, now_ms);
      }
      if cx.settings().show_in_hover_card && !self.emitted_badges.is_empty() {
         self.refresh_emitted_badges_bounded(cx, now_ms, MAX_TICK_BADGE_UPSERTS);
      }
   }
}

#[cfg(test)] mod tests;
