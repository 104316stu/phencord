//! Native in-memory mock host for unit testing plugins without Discord.

#![forbid(unsafe_code)]

mod harness;
mod harness_v2;
mod mock_v2_api;
mod v2;

use std::collections::{
   BTreeMap,
   BTreeSet,
};

pub use harness::TestHarness;
pub use harness_v2::TestHarnessV2;
pub use v2::MockHostV2;

use crate::{
   plugin::{
      HostApi,
      Plugin,
   },
   settings::SettingReader,
   types::{
      Grant,
      HostError,
      LogLevel,
      NarratorUtterance,
      SettingValue,
      ThemeToken,
      UiBadge,
      UiMenuItem,
      UiPanelItem,
   },
};

const MAX_STORE_KEYS: usize = 128;
const MAX_STORE_KEY_BYTES: usize = 128;
const MAX_STORE_VALUE_BYTES: usize = 64 * 1024;
const MAX_STORE_TOTAL_BYTES: usize = 512 * 1024;
const MAX_BADGES: usize = 256;
const MAX_PANEL_ITEMS: usize = 16;
const MAX_MENU_ITEMS: usize = 32;
const MAX_CSS_BYTES: usize = 64 * 1024;
const MAX_THEME_TOKENS: usize = 64;

/// In-memory host enforcing capability grants and recording every plugin side
/// effect.
#[derive(Clone, Debug, Default)]
pub struct MockHost {
   pub grants:             BTreeSet<Grant>,
   pub now_ms:             u64,
   pub unix_ms:            u64,
   pub settings:           BTreeMap<String, SettingValue>,
   pub store:              BTreeMap<String, String>,
   pub current_user_id:    Option<String>,
   pub own_accounts:       BTreeSet<String>,
   pub active_channel_id:  Option<String>,
   pub active_guild_id:    Option<String>,
   pub os_double_click_ms: Option<u64>,

   pub logs:                      Vec<(LogLevel, String)>,
   pub local_notices:             Vec<(String, String)>,
   pub call_idle_policy:          Option<(bool, bool)>,
   pub notification_volume_scale: Option<f32>,
   pub volume_boost:              Option<f64>,
   pub streamer_mode_requests:    Vec<bool>,
   pub narrator_utterances:       Vec<NarratorUtterance>,
   pub narrator_stops:            usize,
   pub toasts:                    Vec<(String, String)>,
   /// How many more toasts pass before the limit. `None` lets all pass.
   pub toasts_left:               Option<usize>,
   /// The same for changes in the store.
   pub store_changes_left:        Option<usize>,
   pub badges:                    BTreeMap<String, UiBadge>,
   pub panel_items:               BTreeMap<String, UiPanelItem>,
   pub menu_items:                BTreeMap<String, UiMenuItem>,
   pub css:                       Option<String>,
   pub semantic_tokens:           Vec<ThemeToken>,
   pub refresh_requests:          usize,
   pub permission_denials:        Vec<String>,
}

/// Takes one of what is left before a limit.
fn take_one(left: &mut Option<usize>) -> Result<(), HostError> {
   if let Some(left) = left {
      *left = left.checked_sub(1).ok_or(HostError::LimitExceeded)?;
   }
   Ok(())
}

impl MockHost {
   /// Creates a mock host granting exactly the capabilities in `grants`.
   pub fn new(grants: impl IntoIterator<Item = Grant>) -> Self {
      Self {
         grants: grants.into_iter().collect(),
         ..Self::default()
      }
   }

   /// Creates a mock host pre-populated with every grant declared by
   /// `P::manifest().needs`.
   pub fn for_plugin<P: Plugin>() -> Self {
      Self::new(P::manifest().needs)
   }

   /// Creates a mock host with zero grants (useful for permission-denied
   /// tests).
   pub fn empty() -> Self {
      Self::default()
   }

   pub fn set_bool(&mut self, key: impl Into<String>, value: bool) {
      self.settings.insert(key.into(), SettingValue::Bool(value));
   }

   pub fn set_string(&mut self, key: impl Into<String>, value: impl Into<String>) {
      self
         .settings
         .insert(key.into(), SettingValue::String(value.into()));
   }

   pub fn set_number(&mut self, key: impl Into<String>, value: f64) {
      self
         .settings
         .insert(key.into(), SettingValue::Number(value));
   }

   pub fn advance_ms(&mut self, delta: u64) {
      self.now_ms = self.now_ms.saturating_add(delta);
      self.unix_ms = self.unix_ms.saturating_add(delta);
   }

   /// Simulates automatic host revocation of registered side effects on disable
   /// or trap.
   pub fn clear_registered_resources(&mut self) {
      self.call_idle_policy = None;
      self.notification_volume_scale = None;
      self.volume_boost = None;
      self.badges.clear();
      self.panel_items.clear();
      self.menu_items.clear();
      self.css = None;
      self.semantic_tokens.clear();
   }

   fn require_grant(&mut self, grant: Grant, op: &str) -> Result<(), HostError> {
      if self.grants.contains(&grant) {
         Ok(())
      } else {
         self.permission_denials.push(op.to_owned());
         Err(HostError::PermissionDenied)
      }
   }

   fn require_any_grant(&mut self, grants: &[Grant], op: &str) -> Result<(), HostError> {
      if grants.iter().any(|g| self.grants.contains(g)) {
         Ok(())
      } else {
         self.permission_denials.push(op.to_owned());
         Err(HostError::PermissionDenied)
      }
   }

   fn store_total_bytes(&self) -> usize {
      self.store.iter().map(|(k, v)| k.len() + v.len()).sum()
   }
}

impl SettingReader for MockHost {
   fn get_bool(&self, key: &str) -> Option<bool> {
      match self.settings.get(key) {
         Some(SettingValue::Bool(v)) => Some(*v),
         _ => None,
      }
   }

   fn get_string(&self, key: &str) -> Option<String> {
      match self.settings.get(key) {
         Some(SettingValue::String(v)) => Some(v.clone()),
         _ => None,
      }
   }

   fn get_number(&self, key: &str) -> Option<f64> {
      match self.settings.get(key) {
         Some(SettingValue::Number(v)) => Some(*v),
         _ => None,
      }
   }
}

impl HostApi for MockHost {
   fn log(&mut self, level: LogLevel, message: &str) {
      let truncated = if message.len() > 2048 {
         let mut end = 2048;
         while !message.is_char_boundary(end) {
            end -= 1;
         }
         &message[..end]
      } else {
         message
      };
      self.logs.push((level, truncated.to_owned()));
   }

   fn now_ms(&mut self) -> Result<u64, HostError> {
      self.require_grant(Grant::Time, "host-time::now-ms")?;
      Ok(self.now_ms)
   }

   fn unix_ms(&mut self) -> Result<u64, HostError> {
      self.require_grant(Grant::Time, "host-time::unix-ms")?;
      Ok(self.unix_ms)
   }

   fn store_get(&mut self, key: &str) -> Result<Option<String>, HostError> {
      self.require_grant(Grant::LocalStore, "host-store::get")?;
      Ok(self.store.get(key).cloned())
   }

   fn store_set(&mut self, key: &str, value: &str) -> Result<(), HostError> {
      self.require_grant(Grant::LocalStore, "host-store::set")?;
      take_one(&mut self.store_changes_left)?;
      if key.is_empty() || key.len() > MAX_STORE_KEY_BYTES || value.len() > MAX_STORE_VALUE_BYTES {
         return Err(HostError::LimitExceeded);
      }
      let existing_bytes = self.store.get(key).map_or(0, |old| key.len() + old.len());
      let is_new = existing_bytes == 0;
      if is_new && self.store.len() >= MAX_STORE_KEYS {
         return Err(HostError::LimitExceeded);
      }
      let next_total = self
         .store_total_bytes()
         .saturating_sub(existing_bytes)
         .saturating_add(key.len() + value.len());
      if next_total > MAX_STORE_TOTAL_BYTES {
         return Err(HostError::LimitExceeded);
      }
      self.store.insert(key.to_owned(), value.to_owned());
      Ok(())
   }

   fn store_remove(&mut self, key: &str) -> Result<(), HostError> {
      self.require_grant(Grant::LocalStore, "host-store::remove")?;
      take_one(&mut self.store_changes_left)?;
      self.store.remove(key);
      Ok(())
   }

   fn store_clear(&mut self) -> Result<(), HostError> {
      self.require_grant(Grant::LocalStore, "host-store::clear")?;
      self.store.clear();
      Ok(())
   }

   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      self.require_grant(Grant::Gateway, "host-gateway::current-user-id")?;
      Ok(self.current_user_id.clone())
   }

   fn is_own_account(&mut self, user_id: &str) -> Result<bool, HostError> {
      self.require_grant(Grant::Gateway, "host-gateway::is-own-account")?;
      Ok(self.own_accounts.contains(user_id) || self.current_user_id.as_deref() == Some(user_id))
   }

   fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, HostError> {
      self.require_grant(Grant::Gateway, "host-gateway::is-foreign-user")?;
      let has_known = self.current_user_id.is_some() || !self.own_accounts.is_empty();
      let is_own =
         self.own_accounts.contains(user_id) || self.current_user_id.as_deref() == Some(user_id);
      Ok(has_known && !is_own)
   }

   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      self.require_any_grant(
         &[
            Grant::OutgoingMessage,
            Grant::EditMessage,
            Grant::IncomingMessage,
         ],
         "host-messages::active-channel-id",
      )?;
      Ok(self.active_channel_id.clone())
   }

   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      self.require_any_grant(
         &[
            Grant::OutgoingMessage,
            Grant::EditMessage,
            Grant::IncomingMessage,
         ],
         "host-messages::active-guild-id",
      )?;
      Ok(self.active_guild_id.clone())
   }

   fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), HostError> {
      self.require_any_grant(
         &[
            Grant::OutgoingMessage,
            Grant::EditMessage,
            Grant::IncomingMessage,
         ],
         "host-messages::emit-local-notice",
      )?;
      self
         .local_notices
         .push((channel_id.to_owned(), body.to_owned()));
      Ok(())
   }

   fn set_call_idle_policy(
      &mut self,
      suppress_dm_disconnect: bool,
      suppress_afk_move: bool,
   ) -> Result<(), HostError> {
      self.require_grant(Grant::VoiceCallIdle, "host-voice::set-call-idle-policy")?;
      self.call_idle_policy = Some((suppress_dm_disconnect, suppress_afk_move));
      Ok(())
   }

   fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), HostError> {
      self.require_grant(Grant::Sound, "host-voice::set-notification-volume-scale")?;
      self.notification_volume_scale = match scale {
         Some(val) if val.is_finite() => Some(val.clamp(0.0, 1.0)),
         Some(_) => return Err(HostError::InvalidArgument),
         None => None,
      };
      Ok(())
   }

   fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), HostError> {
      self.require_grant(Grant::VoiceVolume, "host-voice::set-volume-boost")?;
      self.volume_boost = match multiplier {
         Some(val) if val.is_finite() => Some(val.clamp(1.0, 5.0)),
         Some(_) => return Err(HostError::InvalidArgument),
         None => None,
      };
      Ok(())
   }

   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      self.require_grant(Grant::VoiceJoin, "host-voice::os-double-click-ms")?;
      Ok(self.os_double_click_ms)
   }

   fn request_streamer_mode(&mut self, enable: bool) -> Result<(), HostError> {
      self.require_grant(Grant::StreamerMode, "host-voice::request-streamer-mode")?;
      self.streamer_mode_requests.push(enable);
      Ok(())
   }

   fn narrator_speak(&mut self, utterance: &NarratorUtterance) -> Result<(), HostError> {
      self.require_grant(Grant::Narrator, "host-voice::narrator-speak")?;
      self.narrator_utterances.push(utterance.clone());
      Ok(())
   }

   fn narrator_stop(&mut self) -> Result<(), HostError> {
      self.require_grant(Grant::Narrator, "host-voice::narrator-stop")?;
      self.narrator_stops += 1;
      Ok(())
   }

   fn show_toast(&mut self, title: &str, body: &str) -> Result<(), HostError> {
      self.require_grant(Grant::Notifications, "host-ui::show-toast")?;
      take_one(&mut self.toasts_left)?;
      self.toasts.push((title.to_owned(), body.to_owned()));
      Ok(())
   }

   fn upsert_badge(&mut self, badge: &UiBadge) -> Result<(), HostError> {
      self.require_grant(Grant::UiSurface, "host-ui::upsert-badge")?;
      if !self.badges.contains_key(&badge.id) && self.badges.len() >= MAX_BADGES {
         return Err(HostError::LimitExceeded);
      }
      self.badges.insert(badge.id.clone(), badge.clone());
      Ok(())
   }

   fn remove_badge(&mut self, id: &str) -> Result<(), HostError> {
      self.require_grant(Grant::UiSurface, "host-ui::remove-badge")?;
      self.badges.remove(id);
      Ok(())
   }

   fn upsert_panel_item(&mut self, item: &UiPanelItem) -> Result<(), HostError> {
      self.require_grant(Grant::UiSurface, "host-ui::upsert-panel-item")?;
      if !self.panel_items.contains_key(&item.id) && self.panel_items.len() >= MAX_PANEL_ITEMS {
         return Err(HostError::LimitExceeded);
      }
      self.panel_items.insert(item.id.clone(), item.clone());
      Ok(())
   }

   fn remove_panel_item(&mut self, id: &str) -> Result<(), HostError> {
      self.require_grant(Grant::UiSurface, "host-ui::remove-panel-item")?;
      self.panel_items.remove(id);
      Ok(())
   }

   fn register_menu_item(&mut self, item: &UiMenuItem) -> Result<(), HostError> {
      self.require_grant(Grant::UiSurface, "host-ui::register-menu-item")?;
      if !self.menu_items.contains_key(&item.id) && self.menu_items.len() >= MAX_MENU_ITEMS {
         return Err(HostError::LimitExceeded);
      }
      self.menu_items.insert(item.id.clone(), item.clone());
      Ok(())
   }

   fn unregister_menu_item(&mut self, id: &str) -> Result<(), HostError> {
      self.require_grant(Grant::UiSurface, "host-ui::unregister-menu-item")?;
      self.menu_items.remove(id);
      Ok(())
   }

   fn set_css(&mut self, css: &str) -> Result<(), HostError> {
      self.require_grant(Grant::DynamicTheme, "host-ui::set-css")?;
      if css.len() > MAX_CSS_BYTES {
         return Err(HostError::LimitExceeded);
      }
      self.css = Some(css.to_owned());
      Ok(())
   }

   fn clear_css(&mut self) -> Result<(), HostError> {
      self.require_grant(Grant::DynamicTheme, "host-ui::clear-css")?;
      self.css = None;
      Ok(())
   }

   fn set_semantic_tokens(&mut self, tokens: &[ThemeToken]) -> Result<(), HostError> {
      self.require_grant(Grant::DynamicTheme, "host-ui::set-semantic-tokens")?;
      if tokens.len() > MAX_THEME_TOKENS {
         return Err(HostError::LimitExceeded);
      }
      self.semantic_tokens = tokens.to_vec();
      Ok(())
   }

   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      self.require_grant(Grant::DynamicTheme, "host-ui::clear-semantic-tokens")?;
      self.semantic_tokens.clear();
      Ok(())
   }

   fn request_refresh(&mut self) -> Result<(), HostError> {
      self.require_any_grant(
         &[Grant::UiSurface, Grant::DynamicTheme],
         "host-ui::request-refresh",
      )?;
      self.refresh_requests += 1;
      Ok(())
   }
}
