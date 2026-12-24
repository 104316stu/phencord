//! [`HostBackend`] implementation bridging granted WASM imports to Phencord
//! loader services.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   sync::PoisonError,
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

#[path = "host_impl_core.rs"] mod core;
use core::unix_now_ms;
pub(crate) use core::{
   LoaderHostBackend,
   monotonic_now_ms,
};

#[cfg(any(target_os = "macos", target_os = "windows", test))]
use super::host_ui::validate_opt_id;
#[cfg(test)]
pub(crate) use super::host_ui::{
   reset_theme_notify_count_for_tests,
   theme_notify_count_for_tests,
   wasm_theme_key,
};
use super::{
   store,
   v2_backend_policy,
   voice_hooks,
};

macro_rules! fwd {
   ($($fn_name:ident ( $($arg:ident : $ty:ty),* ) -> $ret:ty => $target:path);* $(;)?) => {
      $(
         fn $fn_name(&self, $($arg: $ty),*) -> $ret {
            $target($($arg),*)
         }
      )*
   };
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

   fn publish_panel_snapshot(&self, p: &str, id: &str, json: &str) -> Result<(), HostError> {
      if let Some(valid) = crate::gpui::publish_permissions(p, id, json) {
         return if valid {
            Ok(())
         } else {
            Err(HostError::InvalidArgument)
         };
      }
      let opened = crate::gpui::publish_history(
         p,
         id,
         json,
         || self.store_load(p).unwrap_or_default(),
         |secs| {
            let offset = v2_backend_policy::local_utc_offset_at(secs);
            offset.ok().flatten().map_or(0, i64::from)
         },
      );
      match opened {
         Some(true) if id == crate::gpui::HISTORY_OPEN && !crate::actions::open_history_page() => {
            Err(HostError::Unavailable)
         },
         Some(true) => Ok(()),
         Some(false) => Err(HostError::InvalidArgument),
         None => v2_backend_policy::publish_panel_snapshot(p, id, json),
      }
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
      crate::actions::request_active_channel_refresh_if_stale();
      Ok(crate::actions::active_channel_id().map(|id| id.to_string()))
   }

   fn active_guild_id(&self) -> Result<Option<String>, HostError> {
      crate::actions::request_active_channel_refresh_if_stale();
      Ok(crate::actions::active_guild_id().map(|id| id.to_string()))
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
      crate::gpui::popups::show(crate::gpui::popups::Popup {
         title: title.to_owned(),
         body: body.to_owned(),
         ..crate::gpui::popups::Popup::default()
      });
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
      if let Some(res) = super::v2_spoiler_bridge::handle_upsert_panel_item(plugin_id, item)
         .or_else(|| super::own_ui_bridge::handle_upsert_panel_item(plugin_id, item))
      {
         return res;
      }
      self
         .ui_descriptors
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .upsert_panel_item(plugin_id, item)
   }

   fn remove_panel_item(&self, plugin_id: &str, id: &str) -> Result<(), HostError> {
      if super::v2_spoiler_bridge::handle_remove_panel_item(plugin_id, id)
         || super::own_ui_bridge::handle_remove_panel_item(plugin_id, id)
      {
         return Ok(());
      }
      v2_backend_policy::clear_mention_avatars_panel(plugin_id, id);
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

   fn run_as_account(&self, user_id: Option<&str>, call: &mut dyn FnMut()) {
      let account = user_id.and_then(|id| id.parse().ok()).unwrap_or(0);
      // The same surroundings as inside the gateway hook.
      let _hook = crate::actions::enter_hook_scope();
      crate::plugins::api::with_dispatch_user_id(account, call);
   }

   fn revoke_plugin_resources(&self, plugin_id: &str) {
      self.theme_owners.revoke(plugin_id);
      voice_hooks::clear_voice_policies_for(plugin_id);
      super::v2_spoiler_bridge::revoke_plugin(plugin_id);
      super::own_ui_bridge::revoke_plugin(plugin_id);
      v2_backend_policy::clear_mention_avatars_owner(plugin_id);
      if super::toolbox::is_toolbox_plugin(plugin_id) {
         crate::settings::clear_pending_open();
      }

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

   fwd! {
      set_url_intercept_enabled(p: &str, en: bool) -> Result<(), HostError> => v2_backend_policy::set_url_intercept_enabled;
      set_url_confirm_policy(p: &str, pol: Option<&UrlConfirmPolicy>) -> Result<(), HostError> => v2_backend_policy::set_url_confirm_policy;
      clear_panel_snapshot(p: &str, id: &str) -> Result<(), HostError> => v2_backend_policy::clear_panel_snapshot;
      set_typing_suppression(p: &str, en: bool, ex: &[String]) -> Result<(), HostError> => v2_backend_policy::set_typing_suppression;
      set_message_alert_mute(p: &str, pol: Option<&MessageAlertPolicy>) -> Result<(), HostError> => v2_backend_policy::set_message_alert_mute;
      set_custom_idle_policy(p: &str, pol: Option<&CustomIdlePolicy>) -> Result<(), HostError> => v2_backend_policy::set_custom_idle_policy;
      set_presence_filter(p: &str, pol: Option<&PresenceFilterPolicy>) -> Result<(), HostError> => v2_backend_policy::set_presence_filter;
      set_auto_dnd_policy(p: &str, pol: Option<&AutoDndPolicy>) -> Result<(), HostError> => v2_backend_policy::set_auto_dnd_policy;
      set_status(p: &str, st: UserStatus, dur: Option<u64>) -> Result<(), HostError> => v2_backend_policy::set_status;
      restore_status_on_disable(p: &str, st: Option<UserStatus>) -> Result<(), HostError> => v2_backend_policy::restore_status_on_disable;
      request_presence_publish(p: &str) -> Result<(), HostError> => v2_backend_policy::request_presence_publish;
      own_rpc_app_ids(p: &str) -> Result<Vec<String>, HostError> => v2_backend_policy::own_rpc_app_ids;
      set_client_ui_policy(p: &str, patch: &ClientUiPolicyPatch) -> Result<(), HostError> => v2_backend_policy::set_client_ui_policy;
      set_experiments_enabled(p: &str, en: bool) -> Result<(), HostError> => v2_backend_policy::set_experiments_enabled;
      set_input_policy(p: &str, f1: Option<bool>, mid: Option<bool>) -> Result<(), HostError> => v2_backend_policy::set_input_policy;
      set_system_badge_suppressed(p: &str, sup: bool) -> Result<(), HostError> => v2_backend_policy::set_system_badge_suppressed;
      show_typed_toast(p: &str, body: &str, kind: ToastKind) -> Result<(), HostError> => v2_backend_policy::show_typed_toast;
      copy_text(p: &str, text: &str) -> Result<bool, HostError> => v2_backend_policy::copy_text;
      navigate(p: &str, route: &NavRoute) -> Result<NavigateStatus, HostError> => v2_backend_policy::navigate;
      request_visible_channel(p: &str) -> Result<u64, HostError> => v2_backend_policy::request_visible_channel;
      set_timer(p: &str, ms: u64, rep: bool) -> Result<u64, HostError> => v2_backend_policy::set_timer;
      cancel_timer(p: &str, id: u64) -> Result<(), HostError> => v2_backend_policy::cancel_timer;
      get_media_snapshot(p: &str) -> Result<Option<MediaTrackSnapshot>, HostError> => v2_backend_policy::get_media_snapshot;
      request_media_refresh(p: &str) -> Result<(), HostError> => v2_backend_policy::request_media_refresh;
      send_media_command(p: &str, cmd: MediaCommand) -> Result<(), HostError> => v2_backend_policy::send_media_command;
      update_custom_rpc(p: &str, s: Option<&CustomRpcSnapshot>) -> Result<(), HostError> => v2_backend_policy::update_custom_rpc;
      update_music_rpc(p: &str, s: Option<&MusicRpcSnapshot>) -> Result<(), HostError> => v2_backend_policy::update_music_rpc;
      send_local_overlay_notification(p: &str, req: &LocalOverlayRequest) -> Result<(), HostError> => v2_backend_policy::send_local_overlay_notification;
      set_telemetry_policy(p: &str, pol: Option<&TelemetryPolicy>) -> Result<(), HostError> => v2_backend_policy::set_telemetry_policy;
      revoke_plugin_v2_resources(p: &str) -> () => v2_backend_policy::revoke_plugin_v2_resources;
      set_ui_targets(p: &str, t: &[UiTarget]) -> Result<(), HostError> => crate::wasm_v2_io::set_ui_targets;
      set_ui_text_scopes(p: &str, s: &[UiTarget]) -> Result<(), HostError> => crate::wasm_v2_io::set_ui_text_scopes;
      register_menu_contributor(p: &str, k: &[MenuKind]) -> Result<(), HostError> => crate::wasm_v2_io::register_menu_contributor;
      unregister_menu_contributors(p: &str) -> Result<(), HostError> => crate::wasm_v2_io::unregister_menu_contributors;
      request_composer_text(p: &str) -> Result<u64, HostError> => crate::wasm_v2_io::request_composer_text;
      composer_insert(p: &str, t: &str, f: bool) -> Result<(), HostError> => crate::wasm_v2_io::composer_insert;
      composer_mention(p: &str, c: &str, u: &str) -> Result<(), HostError> => crate::wasm_v2_io::composer_mention;
      composer_replace(p: &str, t: &str) -> Result<(), HostError> => crate::wasm_v2_io::actions_bridge::composer_replace;
      set_picker_send_policy(p: &str, g: bool, s: bool) -> Result<(), HostError> => crate::wasm_v2_io::set_picker_send_policy;
      set_upload_filename_policy(p: &str, pol: Option<&UploadFilenamePolicy>) -> Result<(), HostError> => crate::wasm_v2_io::set_upload_filename_policy;
      set_upload_filename_callback(p: &str, en: bool) -> Result<(), HostError> => crate::wasm_v2_io::set_upload_filename_callback;
      rest_send(p: &str, r: &RestRoute) -> Result<u64, HostError> => crate::wasm_v2_io::rest_send;
      cancel_request(p: &str, id: u64) -> Result<(), HostError> => crate::wasm_v2_io::cancel_request;
      subscribe_rest_responses(p: &str, c: &[RestInterceptClass]) -> Result<(), HostError> => crate::wasm_v2_io::subscribe_rest_responses;
      fetch_attachment(p: &str, u: &str) -> Result<u64, HostError> => crate::wasm_v2_io::fetch_attachment;
      store_read(p: &str, q: &[StoreQuery]) -> Result<u64, HostError> => crate::wasm_v2_io::store_read;
      open_url(p: &str, u: &str) -> Result<(), HostError> => crate::wasm_v2_io::actions_bridge::open_url;
      http_fetch(p: &str, r: &phencord_sdk::types_v2_wave3::HttpRequest) -> Result<u64, HostError> => crate::wasm_v2_io::actions_bridge::http_fetch_submit;
      cancel_http(p: &str, id: u64) -> Result<(), HostError> => crate::wasm_v2_io::actions_bridge::http_fetch_cancel;
      send_message(p: &str, c: &str, t: &str, r: Option<&str>, g: Option<u64>) -> Result<u64, HostError> => crate::wasm_v2_io::actions_bridge::send_message;
      edit_message(p: &str, c: &str, m: &str, t: &str, g: u64) -> Result<u64, HostError> => crate::wasm_v2_io::actions_bridge::edit_message;
      delete_message(p: &str, c: &str, m: &str, g: u64) -> Result<u64, HostError> => crate::wasm_v2_io::actions_bridge::delete_message;
      set_reaction(p: &str, c: &str, m: &str, e: &str, add: bool, g: Option<u64>) -> Result<u64, HostError> => crate::wasm_v2_io::actions_bridge::set_reaction;
      mark_channel_read(p: &str, c: &str) -> Result<(), HostError> => crate::wasm_v2_io::actions_bridge::mark_channel_read;
      mark_guilds_read(p: &str, gs: &[String]) -> Result<(), HostError> => crate::wasm_v2_io::actions_bridge::mark_guilds_read;
      save_bytes_to_downloads(p: &str, name: &str, d: &[u8]) -> Result<bool, HostError> => crate::wasm_v2_io::actions_bridge::save_bytes_to_downloads;
      save_attachment_to_downloads(p: &str, u: &str, h: Option<&str>) -> Result<u64, HostError> => crate::wasm_v2_io::actions_bridge::save_attachment_to_downloads;
      set_keybinds(p: &str, c: &[phencord_sdk::types_v2_wave3::KeyChord]) -> Result<(), HostError> => super::v2_backend_wave3::set_keybinds;
      is_action_key_held(p: &str, k: phencord_sdk::types_v2_wave3::HeldActionKey) -> Result<bool, HostError> => super::v2_backend_wave3::is_action_key_held;
      set_wave3_client_policy(p: &str, b: u32, z: Option<u32>, s: Option<u8>) -> Result<(), HostError> => super::v2_policy_wave3::set_wave3_client_policy;
      set_oneko_config(p: &str, e: bool, sp: f32) -> Result<(), HostError> => super::v2_policy_wave3::set_oneko_config;
   }
   fn local_utc_offset_at(&self, unix_secs: i64) -> Result<Option<i32>, HostError> {
      v2_backend_policy::local_utc_offset_at(unix_secs)
   }
   fn validate_listenbrainz_base(&self, url: &str) -> Result<Option<String>, HostError> {
      v2_backend_policy::validate_listenbrainz_base(url)
   }
   fn notify_view(&self, _p: &str, v: u64) -> Result<(), HostError> {
      if crate::actions::notify_view(v) {
         Ok(())
      } else {
         Err(HostError::Unavailable)
      }
   }
   fn is_valid_attachment_url(&self, u: &str) -> bool {
      crate::wasm_v2_io::is_valid_attachment_url(u)
   }
}
