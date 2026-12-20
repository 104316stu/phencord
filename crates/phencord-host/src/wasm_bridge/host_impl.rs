//! [`HostBackend`] implementation bridging granted WASM imports to Phencord
//! loader services.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   sync::{
      Arc,
      Mutex,
      OnceLock,
      PoisonError,
      RwLock,
   },
   time::{
      Instant,
      SystemTime,
      UNIX_EPOCH,
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_sdk::{
   types::{
      HostError,
      LogLevel,
      NarratorUtterance,
      ThemeToken,
      UiBadge,
      UiMenuItem,
      UiPanelItem,
   },
   types_v2::{
      ToastKind,
      UrlConfirmPolicy,
   },
   types_v2_rest::{
      RestInterceptClass,
      RestRoute,
      StoreQuery,
      UploadFilenamePolicy,
   },
   types_v2_system::{
      AutoDndPolicy,
      ClientUiPolicyPatch,
      CustomIdlePolicy,
      CustomRpcSnapshot,
      LocalOverlayRequest,
      MediaCommand,
      MediaTrackSnapshot,
      MessageAlertPolicy,
      MusicRpcSnapshot,
      NavRoute,
      NavigateStatus,
      PresenceFilterPolicy,
      TelemetryPolicy,
      UserStatus,
   },
   types_v2_ui::{
      MenuKind,
      UiTarget,
   },
};
use phencord_themes::{
   Color,
   color::parse_css_color,
};
use phencord_wasm_host::HostBackend;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
use phencord_wasm_host::MAX_TEXT_BYTES;

#[cfg(any(target_os = "macos", target_os = "windows", test))]
use super::host_ui::validate_opt_id;
#[cfg(test)]
pub(crate) use super::host_ui::{
   reset_theme_notify_count_for_tests,
   theme_notify_count_for_tests,
   wasm_theme_key,
};
use super::{
   host_ui::{
      ThemeOwners,
      UiDescriptors,
   },
   store,
   v2_backend_policy,
   voice_hooks,
};

static MONOTONIC_START: OnceLock<Instant> = OnceLock::new();

/// Returns monotonic host elapsed milliseconds since first bridge clock access.
pub(crate) fn monotonic_now_ms() -> u64 {
   let start = MONOTONIC_START.get_or_init(Instant::now);
   Instant::now()
      .saturating_duration_since(*start)
      .as_millis()
      .min(u128::from(u64::MAX)) as u64
}

fn unix_now_ms() -> u64 {
   SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap_or_default()
      .as_millis()
      .min(u128::from(u64::MAX)) as u64
}

type StoreCacheEntry = Result<BTreeMap<String, String>, HostError>;
type StoreCacheMap = BTreeMap<String, StoreCacheEntry>;

/// Trusted loader backend implementing [`HostBackend`] for all active WASM
/// plugins.
///
/// Per-plugin KV stores are preloaded into `store_cache` strictly off hot hooks
/// so `store_load` performs zero synchronous disk I/O during message, voice, or
/// gateway callbacks.
pub(crate) struct LoaderHostBackend {
   config:         Arc<RwLock<Arc<PhencordConfig>>>,
   store_paths:    RwLock<Option<PhencordPaths>>,
   store_cache:    Mutex<StoreCacheMap>,
   ui_descriptors: Mutex<UiDescriptors>,
   theme_owners:   ThemeOwners,
   narrator_users: Mutex<BTreeSet<String>>,
}

impl LoaderHostBackend {
   pub(crate) fn new(config: Arc<RwLock<Arc<PhencordConfig>>>) -> Self {
      Self {
         config,
         store_paths: RwLock::new(None),
         store_cache: Mutex::new(BTreeMap::new()),
         ui_descriptors: Mutex::new(UiDescriptors::default()),
         theme_owners: ThemeOwners::default(),
         narrator_users: Mutex::new(BTreeSet::new()),
      }
   }

   pub(crate) fn set_paths(&self, paths: &PhencordPaths) {
      if let Ok(mut guard) = self.store_paths.write() {
         *guard = Some(paths.clone());
      }
   }

   /// Preloads KV stores from disk off hot hooks for plugins holding
   /// `Grant::LocalStore`.
   ///
   /// Active instances and plugins with pending debounced writes keep their
   /// in-memory cache so live writes are never clobbered by stale disk
   /// contents.
   pub(crate) fn preload_stores(
      &self,
      store_ids: &BTreeSet<String>,
      active_ids: &BTreeSet<String>,
   ) {
      let Some(paths) = self.store_paths.read().ok().and_then(|g| g.clone()) else {
         return;
      };
      for id in store_ids {
         let keep_ram = {
            let cache = self
               .store_cache
               .lock()
               .unwrap_or_else(PoisonError::into_inner);
            cache.contains_key(id)
               && (active_ids.contains(id) || store::has_pending_write(&paths, id))
         };
         if keep_ram {
            continue;
         }
         let loaded = store::load_store_file_from(&paths, id);
         if let Err(ref err) = loaded {
            log::warn!("wasm_plugins: store preload failed for `{id}`: {err}");
         }
         self
            .store_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone(), loaded);
      }
   }

   #[cfg(test)]
   pub(crate) fn preload_store_for_tests(&self, paths: &PhencordPaths, plugin_id: &str) {
      self.set_paths(paths);
      let loaded = store::load_store_file_from(paths, plugin_id);
      self
         .store_cache
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .insert(plugin_id.to_owned(), loaded);
   }

   #[cfg(test)]
   pub(crate) fn descriptor_counts(&self, plugin_id: &str) -> (usize, usize, usize) {
      self
         .ui_descriptors
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .counts(plugin_id)
   }

   fn read_setting<T>(&self, f: impl FnOnce(&PhencordConfig) -> Option<T>) -> Option<T> {
      let cfg = self.config.read().ok()?;
      f(&cfg)
   }
}

impl HostBackend for LoaderHostBackend {
   fn log(&self, plugin_id: &str, level: LogLevel, message: &str) {
      match level {
         LogLevel::Trace => log::trace!("wasm[{plugin_id}]: {message}"),
         LogLevel::Debug => log::debug!("wasm[{plugin_id}]: {message}"),
         LogLevel::Info => log::info!("wasm[{plugin_id}]: {message}"),
         LogLevel::Warn => log::warn!("wasm[{plugin_id}]: {message}"),
         LogLevel::Error => log::error!("wasm[{plugin_id}]: {message}"),
      }
   }

   fn now_ms(&self) -> u64 {
      monotonic_now_ms()
   }

   fn unix_ms(&self) -> u64 {
      unix_now_ms()
   }

   fn get_setting_bool(&self, plugin_id: &str, key: &str) -> Option<bool> {
      self.read_setting(|cfg| cfg.plugin_setting_value(plugin_id, key)?.as_bool())
   }

   fn get_setting_string(&self, plugin_id: &str, key: &str) -> Option<String> {
      self.read_setting(|cfg| {
         let val = cfg.plugin_setting_value(plugin_id, key)?;
         match val {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Object(_) | serde_json::Value::Array(_) => {
               super::settings_diff::serialize_setting_json_bounded(val)
            },
            _ => None,
         }
      })
   }

   fn get_setting_number(&self, plugin_id: &str, key: &str) -> Option<f64> {
      self.read_setting(|cfg| {
         cfg.plugin_setting_value(plugin_id, key)?
            .as_f64()
            .filter(|v| v.is_finite())
      })
   }

   fn store_load(&self, plugin_id: &str) -> Result<BTreeMap<String, String>, HostError> {
      // Strictly RAM-only: zero filesystem I/O allowed during hot hooks.
      self
         .store_cache
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .get(plugin_id)
         .cloned()
         .unwrap_or(Err(HostError::Unavailable))
   }

   fn store_save_async(
      &self,
      plugin_id: &str,
      entries: BTreeMap<String, String>,
   ) -> Result<(), HostError> {
      store::validate_store_entries(&entries)?;
      {
         let cache = self
            .store_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
         if let Some(Err(err)) = cache.get(plugin_id) {
            return Err(*err);
         }
      }
      let Some(paths) = self.store_paths.read().ok().and_then(|g| g.clone()) else {
         return Err(HostError::Unavailable);
      };
      store::enqueue_async_store_write(&paths, plugin_id, entries.clone())?;
      self
         .store_cache
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .insert(plugin_id.to_owned(), Ok(entries));
      Ok(())
   }

   fn current_user_id(&self) -> Result<Option<String>, HostError> {
      Ok(crate::plugins::api::current_user_id().map(|id| id.to_string()))
   }

   fn is_own_account(&self, user_id: &str) -> Result<bool, HostError> {
      let Some(id) = user_id.trim().parse::<u64>().ok() else {
         return Ok(false);
      };
      Ok(crate::plugins::api::is_own_account(id))
   }

   fn is_foreign_user(&self, user_id: &str) -> Result<bool, HostError> {
      let Some(id) = user_id.trim().parse::<u64>().ok() else {
         return Ok(false);
      };
      Ok(crate::plugins::api::is_foreign_user(id))
   }

   fn active_channel_id(&self) -> Result<Option<String>, HostError> {
      Ok(None)
   }

   fn active_guild_id(&self) -> Result<Option<String>, HostError> {
      Ok(None)
   }

   fn emit_local_notice(
      &self,
      _plugin_id: &str,
      _channel_id: &str,
      _body: &str,
   ) -> Result<(), HostError> {
      Err(HostError::Unavailable)
   }

   fn set_call_idle_policy(
      &self,
      plugin_id: &str,
      suppress_dm_disconnect: bool,
      suppress_afk_move: bool,
   ) -> Result<(), HostError> {
      voice_hooks::set_call_idle_policy(plugin_id, suppress_dm_disconnect, suppress_afk_move);
      Ok(())
   }

   fn set_notification_volume_scale(
      &self,
      plugin_id: &str,
      scale: Option<f32>,
   ) -> Result<(), HostError> {
      voice_hooks::set_notification_volume_scale(plugin_id, scale);
      v2_backend_policy::mark_notif_sync_dirty();
      Ok(())
   }

   fn set_volume_boost(&self, plugin_id: &str, multiplier: Option<f64>) -> Result<(), HostError> {
      voice_hooks::set_volume_boost(plugin_id, multiplier);
      Ok(())
   }

   fn os_double_click_ms(&self) -> Result<Option<u64>, HostError> {
      Ok(voice_hooks::os_double_click_ms())
   }

   fn request_streamer_mode(&self, plugin_id: &str, enable: bool) -> Result<(), HostError> {
      voice_hooks::request_streamer_mode(plugin_id, enable);
      Ok(())
   }

   fn narrator_speak(
      &self,
      plugin_id: &str,
      utterance: &NarratorUtterance,
   ) -> Result<(), HostError> {
      #[cfg(all(not(any(target_os = "macos", target_os = "windows")), not(test)))]
      {
         let _ = (plugin_id, utterance);
         Err(HostError::Unavailable)
      }
      #[cfg(any(target_os = "macos", target_os = "windows", test))]
      {
         if utterance.text.is_empty() || utterance.text.len() > MAX_TEXT_BYTES {
            return Err(HostError::LimitExceeded);
         }
         validate_opt_id(utterance.voice.as_deref())?;
         if !utterance.volume.is_finite() || !utterance.rate.is_finite() {
            return Err(HostError::InvalidArgument);
         }
         self
            .narrator_users
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(plugin_id.to_owned());
         crate::narrator::speak(crate::plugins::voice_audio::NarratorUtterance {
            text:   utterance.text.clone(),
            voice:  utterance.voice.clone(),
            volume: utterance.volume,
            rate:   utterance.rate,
         });
         Ok(())
      }
   }

   fn narrator_stop(&self, plugin_id: &str) -> Result<(), HostError> {
      #[cfg(all(not(any(target_os = "macos", target_os = "windows")), not(test)))]
      {
         let _ = plugin_id;
         Err(HostError::Unavailable)
      }
      #[cfg(any(target_os = "macos", target_os = "windows", test))]
      {
         let _ = plugin_id;
         crate::narrator::stop();
         Ok(())
      }
   }

   fn show_toast(&self, _plugin_id: &str, title: &str, body: &str) -> Result<(), HostError> {
      #[cfg(not(test))]
      phencord_backdrop::toast::show_update_toast(title, body);
      #[cfg(test)]
      let _ = (title, body);
      Ok(())
   }

   fn upsert_badge(&self, plugin_id: &str, badge: &UiBadge) -> Result<(), HostError> {
      self
         .ui_descriptors
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .upsert_badge(plugin_id, badge)
   }

   fn remove_badge(&self, plugin_id: &str, id: &str) -> Result<(), HostError> {
      self
         .ui_descriptors
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .remove_badge(plugin_id, id);
      Ok(())
   }

   fn upsert_panel_item(&self, plugin_id: &str, item: &UiPanelItem) -> Result<(), HostError> {
      self
         .ui_descriptors
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .upsert_panel_item(plugin_id, item)
   }

   fn remove_panel_item(&self, plugin_id: &str, id: &str) -> Result<(), HostError> {
      self
         .ui_descriptors
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .remove_panel_item(plugin_id, id);
      Ok(())
   }

   fn register_menu_item(&self, plugin_id: &str, item: &UiMenuItem) -> Result<(), HostError> {
      self
         .ui_descriptors
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .register_menu_item(plugin_id, item)
   }

   fn unregister_menu_item(&self, plugin_id: &str, id: &str) -> Result<(), HostError> {
      self
         .ui_descriptors
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .unregister_menu_item(plugin_id, id);
      Ok(())
   }

   fn set_css(&self, plugin_id: &str, css: &str) -> Result<(), HostError> {
      self.theme_owners.set_css(plugin_id, css);
      Ok(())
   }

   fn clear_css(&self, plugin_id: &str) -> Result<(), HostError> {
      self.theme_owners.clear_css(plugin_id);
      Ok(())
   }

   fn set_semantic_tokens(&self, plugin_id: &str, tokens: &[ThemeToken]) -> Result<(), HostError> {
      let mut parsed: BTreeMap<String, Color> = BTreeMap::new();
      for tok in tokens {
         let color = parse_css_color(&tok.rgba_hex).ok_or(HostError::InvalidArgument)?;
         parsed.insert(tok.name.clone(), color);
      }
      self.theme_owners.set_tokens(plugin_id, parsed);
      Ok(())
   }

   fn clear_semantic_tokens(&self, plugin_id: &str) -> Result<(), HostError> {
      self.theme_owners.clear_tokens(plugin_id);
      Ok(())
   }

   fn request_refresh(&self, _plugin_id: &str) -> Result<(), HostError> {
      #[cfg(not(test))]
      crate::ui_tap::request_refresh();
      Ok(())
   }

   fn revoke_plugin_resources(&self, plugin_id: &str) {
      self.theme_owners.revoke(plugin_id);
      voice_hooks::clear_voice_policies_for(plugin_id);

      let used_narrator = self
         .narrator_users
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .remove(plugin_id);
      if used_narrator {
         crate::narrator::stop();
      }

      self
         .ui_descriptors
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .remove_plugin(plugin_id);
   }

   // ---- ABI v2 host methods (Stage 0C-1
   // policy/presence/system/timers/media/RPC) ----

   fn set_url_intercept_enabled(&self, p: &str, en: bool) -> Result<(), HostError> {
      v2_backend_policy::set_url_intercept_enabled(p, en)
   }
   fn set_url_confirm_policy(
      &self,
      p: &str,
      pol: Option<&UrlConfirmPolicy>,
   ) -> Result<(), HostError> {
      v2_backend_policy::set_url_confirm_policy(p, pol)
   }
   fn publish_panel_snapshot(&self, p: &str, id: &str, json: &str) -> Result<(), HostError> {
      v2_backend_policy::publish_panel_snapshot(p, id, json)
   }
   fn clear_panel_snapshot(&self, p: &str, id: &str) -> Result<(), HostError> {
      v2_backend_policy::clear_panel_snapshot(p, id)
   }
   fn set_typing_suppression(&self, p: &str, en: bool, ex: &[String]) -> Result<(), HostError> {
      v2_backend_policy::set_typing_suppression(p, en, ex)
   }
   fn set_message_alert_mute(
      &self,
      p: &str,
      pol: Option<&MessageAlertPolicy>,
   ) -> Result<(), HostError> {
      v2_backend_policy::set_message_alert_mute(p, pol)
   }
   fn set_custom_idle_policy(
      &self,
      p: &str,
      pol: Option<&CustomIdlePolicy>,
   ) -> Result<(), HostError> {
      v2_backend_policy::set_custom_idle_policy(p, pol)
   }
   fn set_presence_filter(
      &self,
      p: &str,
      pol: Option<&PresenceFilterPolicy>,
   ) -> Result<(), HostError> {
      v2_backend_policy::set_presence_filter(p, pol)
   }
   fn set_auto_dnd_policy(&self, p: &str, pol: Option<&AutoDndPolicy>) -> Result<(), HostError> {
      v2_backend_policy::set_auto_dnd_policy(p, pol)
   }
   fn set_status(&self, p: &str, st: UserStatus, dur: Option<u64>) -> Result<(), HostError> {
      v2_backend_policy::set_status(p, st, dur)
   }
   fn restore_status_on_disable(&self, p: &str, st: Option<UserStatus>) -> Result<(), HostError> {
      v2_backend_policy::restore_status_on_disable(p, st)
   }
   fn request_presence_publish(&self, p: &str) -> Result<(), HostError> {
      v2_backend_policy::request_presence_publish(p)
   }
   fn own_rpc_app_ids(&self, p: &str) -> Result<Vec<String>, HostError> {
      v2_backend_policy::own_rpc_app_ids(p)
   }
   fn set_client_ui_policy(&self, p: &str, patch: &ClientUiPolicyPatch) -> Result<(), HostError> {
      v2_backend_policy::set_client_ui_policy(p, patch)
   }
   fn set_experiments_enabled(&self, p: &str, en: bool) -> Result<(), HostError> {
      v2_backend_policy::set_experiments_enabled(p, en)
   }
   fn set_input_policy(
      &self,
      p: &str,
      f1: Option<bool>,
      mid: Option<bool>,
   ) -> Result<(), HostError> {
      v2_backend_policy::set_input_policy(p, f1, mid)
   }
   fn set_system_badge_suppressed(&self, p: &str, sup: bool) -> Result<(), HostError> {
      v2_backend_policy::set_system_badge_suppressed(p, sup)
   }
   fn show_typed_toast(&self, p: &str, body: &str, kind: ToastKind) -> Result<(), HostError> {
      v2_backend_policy::show_typed_toast(p, body, kind)
   }
   fn copy_text(&self, p: &str, text: &str) -> Result<bool, HostError> {
      v2_backend_policy::copy_text(p, text)
   }
   fn navigate(&self, p: &str, route: &NavRoute) -> Result<NavigateStatus, HostError> {
      v2_backend_policy::navigate(p, route)
   }
   fn request_visible_channel(&self, p: &str) -> Result<u64, HostError> {
      v2_backend_policy::request_visible_channel(p)
   }
   fn local_utc_offset_at(&self, unix_secs: i64) -> Result<Option<i32>, HostError> {
      v2_backend_policy::local_utc_offset_at(unix_secs)
   }
   fn set_timer(&self, p: &str, ms: u64, rep: bool) -> Result<u64, HostError> {
      v2_backend_policy::set_timer(p, ms, rep)
   }
   fn cancel_timer(&self, p: &str, id: u64) -> Result<(), HostError> {
      v2_backend_policy::cancel_timer(p, id)
   }
   fn get_media_snapshot(&self, p: &str) -> Result<Option<MediaTrackSnapshot>, HostError> {
      v2_backend_policy::get_media_snapshot(p)
   }
   fn request_media_refresh(&self, p: &str) -> Result<(), HostError> {
      v2_backend_policy::request_media_refresh(p)
   }
   fn send_media_command(&self, p: &str, cmd: MediaCommand) -> Result<(), HostError> {
      v2_backend_policy::send_media_command(p, cmd)
   }
   fn update_custom_rpc(&self, p: &str, s: Option<&CustomRpcSnapshot>) -> Result<(), HostError> {
      v2_backend_policy::update_custom_rpc(p, s)
   }
   fn update_music_rpc(&self, p: &str, s: Option<&MusicRpcSnapshot>) -> Result<(), HostError> {
      v2_backend_policy::update_music_rpc(p, s)
   }
   fn validate_listenbrainz_base(&self, url: &str) -> Result<Option<String>, HostError> {
      v2_backend_policy::validate_listenbrainz_base(url)
   }
   fn send_local_overlay_notification(
      &self,
      p: &str,
      req: &LocalOverlayRequest,
   ) -> Result<(), HostError> {
      v2_backend_policy::send_local_overlay_notification(p, req)
   }
   fn set_telemetry_policy(&self, p: &str, pol: Option<&TelemetryPolicy>) -> Result<(), HostError> {
      v2_backend_policy::set_telemetry_policy(p, pol)
   }
   fn revoke_plugin_v2_resources(&self, p: &str) {
      v2_backend_policy::revoke_plugin_v2_resources(p);
   }

   // ---- Stage 0C-2 delegation (ui_tap / menus / composer / rest / store-read)
   // ----

   fn set_ui_targets(&self, p: &str, t: &[UiTarget]) -> Result<(), HostError> {
      crate::wasm_v2_io::set_ui_targets(p, t)
   }
   fn set_ui_text_scopes(&self, p: &str, s: &[UiTarget]) -> Result<(), HostError> {
      crate::wasm_v2_io::set_ui_text_scopes(p, s)
   }
   fn notify_view(&self, _p: &str, v: u64) -> Result<(), HostError> {
      if crate::actions::notify_view(v) {
         Ok(())
      } else {
         Err(HostError::Unavailable)
      }
   }
   fn register_menu_contributor(&self, p: &str, k: &[MenuKind]) -> Result<(), HostError> {
      crate::wasm_v2_io::register_menu_contributor(p, k)
   }
   fn unregister_menu_contributors(&self, p: &str) -> Result<(), HostError> {
      crate::wasm_v2_io::unregister_menu_contributors(p)
   }
   fn request_composer_text(&self, p: &str) -> Result<u64, HostError> {
      crate::wasm_v2_io::request_composer_text(p)
   }
   fn composer_insert(&self, p: &str, t: &str, f: bool) -> Result<(), HostError> {
      crate::wasm_v2_io::composer_insert(p, t, f)
   }
   fn composer_mention(&self, p: &str, c: &str, u: &str) -> Result<(), HostError> {
      crate::wasm_v2_io::composer_mention(p, c, u)
   }
   fn composer_replace(&self, p: &str, t: &str) -> Result<(), HostError> {
      crate::wasm_v2_io::actions_bridge::composer_replace(p, t)
   }
   fn set_picker_send_policy(&self, p: &str, g: bool, s: bool) -> Result<(), HostError> {
      crate::wasm_v2_io::set_picker_send_policy(p, g, s)
   }
   fn set_upload_filename_policy(
      &self,
      p: &str,
      pol: Option<&UploadFilenamePolicy>,
   ) -> Result<(), HostError> {
      crate::wasm_v2_io::set_upload_filename_policy(p, pol)
   }
   fn set_upload_filename_callback(&self, p: &str, en: bool) -> Result<(), HostError> {
      crate::wasm_v2_io::set_upload_filename_callback(p, en)
   }
   fn rest_send(&self, p: &str, r: &RestRoute) -> Result<u64, HostError> {
      crate::wasm_v2_io::rest_send(p, r)
   }
   fn cancel_request(&self, p: &str, id: u64) -> Result<(), HostError> {
      crate::wasm_v2_io::cancel_request(p, id)
   }
   fn subscribe_rest_responses(&self, p: &str, c: &[RestInterceptClass]) -> Result<(), HostError> {
      crate::wasm_v2_io::subscribe_rest_responses(p, c)
   }
   fn is_valid_attachment_url(&self, u: &str) -> bool {
      crate::wasm_v2_io::is_valid_attachment_url(u)
   }
   fn fetch_attachment(&self, p: &str, u: &str) -> Result<u64, HostError> {
      crate::wasm_v2_io::fetch_attachment(p, u)
   }
   fn store_read(&self, p: &str, q: &[StoreQuery]) -> Result<u64, HostError> {
      crate::wasm_v2_io::store_read(p, q)
   }
   fn open_url(&self, p: &str, u: &str) -> Result<(), HostError> {
      crate::wasm_v2_io::actions_bridge::open_url(p, u)
   }
   fn http_fetch(
      &self,
      p: &str,
      r: &phencord_sdk::types_v2_wave3::HttpRequest,
   ) -> Result<u64, HostError> {
      crate::wasm_v2_io::actions_bridge::http_fetch_submit(p, r)
   }
   fn cancel_http(&self, p: &str, id: u64) -> Result<(), HostError> {
      crate::wasm_v2_io::actions_bridge::http_fetch_cancel(p, id)
   }
   fn send_message(
      &self,
      p: &str,
      c: &str,
      t: &str,
      r: Option<&str>,
      g: Option<u64>,
   ) -> Result<u64, HostError> {
      crate::wasm_v2_io::actions_bridge::send_message(p, c, t, r, g)
   }
   fn edit_message(&self, p: &str, c: &str, m: &str, t: &str, g: u64) -> Result<u64, HostError> {
      crate::wasm_v2_io::actions_bridge::edit_message(p, c, m, t, g)
   }
   fn delete_message(&self, p: &str, c: &str, m: &str, g: u64) -> Result<u64, HostError> {
      crate::wasm_v2_io::actions_bridge::delete_message(p, c, m, g)
   }
   fn set_reaction(
      &self,
      p: &str,
      c: &str,
      m: &str,
      e: &str,
      add: bool,
      g: Option<u64>,
   ) -> Result<u64, HostError> {
      crate::wasm_v2_io::actions_bridge::set_reaction(p, c, m, e, add, g)
   }
   fn mark_channel_read(&self, p: &str, c: &str) -> Result<(), HostError> {
      crate::wasm_v2_io::actions_bridge::mark_channel_read(p, c)
   }
   fn mark_guilds_read(&self, p: &str, gs: &[String]) -> Result<(), HostError> {
      crate::wasm_v2_io::actions_bridge::mark_guilds_read(p, gs)
   }
   fn save_bytes_to_downloads(&self, p: &str, name: &str, d: &[u8]) -> Result<bool, HostError> {
      crate::wasm_v2_io::actions_bridge::save_bytes_to_downloads(p, name, d)
   }
   fn save_attachment_to_downloads(
      &self,
      p: &str,
      u: &str,
      h: Option<&str>,
   ) -> Result<u64, HostError> {
      crate::wasm_v2_io::actions_bridge::save_attachment_to_downloads(p, u, h)
   }
   fn set_keybinds(
      &self,
      p: &str,
      c: &[phencord_sdk::types_v2_wave3::KeyChord],
   ) -> Result<(), HostError> {
      super::v2_backend_wave3::set_keybinds(p, c)
   }
   fn is_action_key_held(
      &self,
      p: &str,
      k: phencord_sdk::types_v2_wave3::HeldActionKey,
   ) -> Result<bool, HostError> {
      super::v2_backend_wave3::is_action_key_held(p, k)
   }
   fn set_wave3_client_policy(
      &self,
      p: &str,
      b: u32,
      z: Option<u32>,
      s: Option<u8>,
   ) -> Result<(), HostError> {
      super::v2_policy_wave3::set_wave3_client_policy(p, b, z, s)
   }
   fn set_oneko_config(&self, p: &str, e: bool, sp: f32) -> Result<(), HostError> {
      super::v2_policy_wave3::set_oneko_config(p, e, sp)
   }
}
