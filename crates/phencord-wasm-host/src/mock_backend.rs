//! Controllable in-memory [`HostBackend`] implementation for unit and E2E
//! tests.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   sync::{
      Mutex,
      PoisonError,
      mpsc::{
         Receiver,
         Sender,
         channel,
      },
   },
};

use phencord_sdk::types::{
   LogLevel,
   NarratorUtterance,
   SettingValue,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};

use crate::mock_backend_v2::MockHostStateV2;

/// Recorded state and side effects stored inside [`MockHostBackend`].
#[derive(Clone, Debug, Default)]
pub struct MockHostState {
   pub now_ms:             u64,
   pub unix_ms:            u64,
   pub settings:           BTreeMap<String, BTreeMap<String, SettingValue>>,
   pub stores:             BTreeMap<String, BTreeMap<String, String>>,
   pub current_user_id:    Option<String>,
   pub own_accounts:       BTreeSet<String>,
   pub active_channel_id:  Option<String>,
   pub active_guild_id:    Option<String>,
   pub os_double_click_ms: Option<u64>,

   pub logs:                       Vec<(String, LogLevel, String)>,
   pub notices:                    Vec<(String, String, String)>,
   pub call_idle_policies:         BTreeMap<String, (bool, bool)>,
   pub notification_volume_scales: BTreeMap<String, f32>,
   pub volume_boosts:              BTreeMap<String, f64>,
   pub streamer_mode_requests:     Vec<(String, bool)>,
   pub streamer_mode_owners:       BTreeSet<String>,
   pub narrator_utterances:        Vec<(String, NarratorUtterance)>,
   pub narrator_stops:             Vec<String>,
   pub toasts:                     Vec<(String, String, String)>,
   pub badges:                     BTreeMap<String, BTreeMap<String, UiBadge>>,
   pub panel_items:                BTreeMap<String, BTreeMap<String, UiPanelItem>>,
   pub menu_items:                 BTreeMap<String, BTreeMap<String, UiMenuItem>>,
   pub css:                        BTreeMap<String, String>,
   pub semantic_tokens:            BTreeMap<String, Vec<ThemeToken>>,
   pub refreshes:                  Vec<String>,
   pub event_accounts:             Vec<Option<String>>,
   pub revoked_plugins:            Vec<String>,
   pub v2:                         MockHostStateV2,
}

/// Thread-safe mock host backend with controllable clock, settings, KV store,
/// and call log.
#[derive(Debug, Default)]
pub struct MockHostBackend {
   pub(super) state:      Mutex<MockHostState>,
   pub(super) held_event: Hold,
   pub(super) held_css:   Hold,
}

/// Holds up a plugin until the test lets it go on.
#[derive(Debug, Default)]
pub(super) struct Hold(Mutex<Option<(Sender<()>, Receiver<()>)>>);

impl Hold {
   fn next(&self) -> (Receiver<()>, Sender<()>) {
      let (entered_tx, entered_rx) = channel();
      let (release_tx, release_rx) = channel();
      *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((entered_tx, release_rx));
      (entered_rx, release_tx)
   }
   pub(super) fn wait(&self) {
      let held = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
      if let Some((entered, release)) = held {
         let _ = entered.send(());
         let _ = release.recv();
      }
   }
}

impl MockHostBackend {
   pub fn new() -> Self {
      Self::default()
   }
   /// Holds up the next gateway event handed to a plugin. The receiver hears
   /// when the plugin got there, and the event goes on once the sender is
   /// dropped.
   pub fn hold_next_event(&self) -> (Receiver<()>, Sender<()>) {
      self.held_event.next()
   }
   /// Same as [`Self::hold_next_event`] for the next CSS a plugin sets, which
   /// the test plugins do in `enable()`.
   pub fn hold_next_css(&self) -> (Receiver<()>, Sender<()>) {
      self.held_css.next()
   }
   pub fn with_state_mut<R>(&self, f: impl FnOnce(&mut MockHostState) -> R) -> R {
      let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
      f(&mut guard)
   }
   pub fn snapshot(&self) -> MockHostState {
      self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
   }
   pub fn set_now_ms(&self, now_ms: u64) {
      self.with_state_mut(|s| s.now_ms = now_ms);
   }
   pub fn set_unix_ms(&self, unix_ms: u64) {
      self.with_state_mut(|s| s.unix_ms = unix_ms);
   }
   pub fn advance_ms(&self, delta_ms: u64) {
      self.with_state_mut(|s| {
         s.now_ms = s.now_ms.saturating_add(delta_ms);
         s.unix_ms = s.unix_ms.saturating_add(delta_ms);
      });
   }
   pub fn set_bool(&self, plugin_id: &str, key: &str, value: bool) {
      self.with_state_mut(|s| {
         s.settings
            .entry(plugin_id.to_owned())
            .or_default()
            .insert(key.to_owned(), SettingValue::Bool(value));
      });
   }
   pub fn set_string(&self, plugin_id: &str, key: &str, value: &str) {
      self.with_state_mut(|s| {
         s.settings
            .entry(plugin_id.to_owned())
            .or_default()
            .insert(key.to_owned(), SettingValue::String(value.to_owned()));
      });
   }
   pub fn set_number(&self, plugin_id: &str, key: &str, value: f64) {
      self.with_state_mut(|s| {
         s.settings
            .entry(plugin_id.to_owned())
            .or_default()
            .insert(key.to_owned(), SettingValue::Number(value));
      });
   }
   pub fn set_current_user_id(&self, user_id: Option<&str>) {
      self.with_state_mut(|s| s.current_user_id = user_id.map(str::to_owned));
   }
   pub fn add_own_account(&self, user_id: &str) {
      self.with_state_mut(|s| {
         s.own_accounts.insert(user_id.to_owned());
      });
   }
   pub fn set_active_channel_id(&self, channel_id: Option<&str>) {
      self.with_state_mut(|s| s.active_channel_id = channel_id.map(str::to_owned));
   }
   pub fn set_active_guild_id(&self, guild_id: Option<&str>) {
      self.with_state_mut(|s| s.active_guild_id = guild_id.map(str::to_owned));
   }
   pub fn set_os_double_click_ms(&self, ms: Option<u64>) {
      self.with_state_mut(|s| s.os_double_click_ms = ms);
   }
   pub fn store_snapshot(&self, plugin_id: &str) -> BTreeMap<String, String> {
      self.with_state_mut(|s| s.stores.get(plugin_id).cloned().unwrap_or_default())
   }
}
