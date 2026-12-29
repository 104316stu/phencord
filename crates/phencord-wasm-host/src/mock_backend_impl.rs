//! [`HostBackend`] trait implementation for [`MockHostBackend`].

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   time::Duration,
};

use phencord_sdk::{
   types::{
      HostError,
      LogLevel,
      NarratorUtterance,
      SettingValue,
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
   types_v2_wave3::{
      HeldActionKey,
      HttpRequest,
      KeyChord,
   },
};

#[path = "mock_backend_impl_v2.rs"] mod v2;

use crate::{
   backend::HostBackend,
   engine::EPOCH_TICK_INTERVAL,
   mock_backend::MockHostBackend,
};

macro_rules! fwd {
   ($($fn_name:ident ( $($arg:ident : $ty:ty),* ) -> $ret:ty => $target:ident);* $(;)?) => {
      $(
         fn $fn_name(&self, $($arg: $ty),*) -> $ret {
            self.$target($($arg),*)
         }
      )*
   };
}

impl HostBackend for MockHostBackend {
   fn log(&self, p: &str, level: LogLevel, msg: &str) {
      self.with_state_mut(|s| s.logs.push((p.to_owned(), level, msg.to_owned())));
   }
   fn now_ms(&self) -> u64 {
      self.with_state_mut(|s| s.now_ms)
   }
   fn unix_ms(&self) -> u64 {
      self.with_state_mut(|s| s.unix_ms)
   }
   /// A frame has two ticks. A machine that runs tests is often so busy that
   /// 20 ms go by before the plugin gets to run at all.
   fn clock_tick(&self) -> Duration {
      EPOCH_TICK_INTERVAL * 20
   }
   fn get_setting_bool(&self, p: &str, k: &str) -> Option<bool> {
      self.with_state_mut(|s| {
         match s.settings.get(p)?.get(k) {
            Some(SettingValue::Bool(v)) => Some(*v),
            _ => None,
         }
      })
   }
   fn get_setting_string(&self, p: &str, k: &str) -> Option<String> {
      self.with_state_mut(|s| {
         match s.settings.get(p)?.get(k) {
            Some(SettingValue::String(v)) => Some(v.clone()),
            _ => None,
         }
      })
   }
   fn get_setting_number(&self, p: &str, k: &str) -> Option<f64> {
      self.with_state_mut(|s| {
         match s.settings.get(p)?.get(k) {
            Some(SettingValue::Number(v)) => Some(*v),
            _ => None,
         }
      })
   }
   fn store_load(&self, p: &str) -> Result<BTreeMap<String, String>, HostError> {
      Ok(self.store_snapshot(p))
   }
   fn store_save_async(&self, p: &str, e: BTreeMap<String, String>) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.stores.insert(p.to_owned(), e);
      });
      Ok(())
   }
   fn current_user_id(&self) -> Result<Option<String>, HostError> {
      Ok(self.with_state_mut(|s| s.current_user_id.clone()))
   }
   fn is_own_account(&self, u: &str) -> Result<bool, HostError> {
      Ok(self
         .with_state_mut(|s| s.own_accounts.contains(u) || s.current_user_id.as_deref() == Some(u)))
   }
   fn is_foreign_user(&self, u: &str) -> Result<bool, HostError> {
      Ok(self.with_state_mut(|s| {
         let known = s.current_user_id.is_some() || !s.own_accounts.is_empty();
         let own = s.own_accounts.contains(u) || s.current_user_id.as_deref() == Some(u);
         known && !own
      }))
   }
   fn active_channel_id(&self) -> Result<Option<String>, HostError> {
      Ok(self.with_state_mut(|s| s.active_channel_id.clone()))
   }
   fn active_guild_id(&self) -> Result<Option<String>, HostError> {
      Ok(self.with_state_mut(|s| s.active_guild_id.clone()))
   }
   fn emit_local_notice(&self, p: &str, ch: &str, body: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.notices
            .push((p.to_owned(), ch.to_owned(), body.to_owned()))
      });
      Ok(())
   }
   fn set_call_idle_policy(&self, p: &str, dm: bool, afk: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         if !dm && !afk {
            s.call_idle_policies.remove(p);
         } else {
            s.call_idle_policies.insert(p.to_owned(), (dm, afk));
         }
      });
      Ok(())
   }
   fn set_notification_volume_scale(&self, p: &str, scale: Option<f32>) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         match scale {
            Some(v) => {
               s.notification_volume_scales.insert(p.to_owned(), v);
            },
            None => {
               s.notification_volume_scales.remove(p);
            },
         }
      });
      Ok(())
   }
   fn set_volume_boost(&self, p: &str, mult: Option<f64>) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         match mult {
            Some(v) => {
               s.volume_boosts.insert(p.to_owned(), v);
            },
            None => {
               s.volume_boosts.remove(p);
            },
         }
      });
      Ok(())
   }
   fn os_double_click_ms(&self) -> Result<Option<u64>, HostError> {
      Ok(self.with_state_mut(|s| s.os_double_click_ms))
   }
   fn request_streamer_mode(&self, p: &str, enable: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.streamer_mode_requests.push((p.to_owned(), enable));
         if enable {
            s.streamer_mode_owners.insert(p.to_owned());
         } else {
            s.streamer_mode_owners.remove(p);
         }
      });
      Ok(())
   }
   fn narrator_speak(&self, p: &str, u: &NarratorUtterance) -> Result<(), HostError> {
      self.with_state_mut(|s| s.narrator_utterances.push((p.to_owned(), u.clone())));
      Ok(())
   }
   fn narrator_stop(&self, p: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| s.narrator_stops.push(p.to_owned()));
      Ok(())
   }
   fn show_toast(&self, p: &str, t: &str, b: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| s.toasts.push((p.to_owned(), t.to_owned(), b.to_owned())));
      Ok(())
   }
   fn upsert_badge(&self, p: &str, badge: &UiBadge) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.badges
            .entry(p.to_owned())
            .or_default()
            .insert(badge.id.clone(), badge.clone());
      });
      Ok(())
   }
   fn remove_badge(&self, p: &str, id: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         if let Some(m) = s.badges.get_mut(p) {
            m.remove(id);
            if m.is_empty() {
               s.badges.remove(p);
            }
         }
      });
      Ok(())
   }
   fn upsert_panel_item(&self, p: &str, item: &UiPanelItem) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.panel_items
            .entry(p.to_owned())
            .or_default()
            .insert(item.id.clone(), item.clone());
      });
      Ok(())
   }
   fn remove_panel_item(&self, p: &str, id: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         if let Some(m) = s.panel_items.get_mut(p) {
            m.remove(id);
            if m.is_empty() {
               s.panel_items.remove(p);
            }
         }
      });
      Ok(())
   }
   fn register_menu_item(&self, p: &str, item: &UiMenuItem) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.menu_items
            .entry(p.to_owned())
            .or_default()
            .insert(item.id.clone(), item.clone());
      });
      Ok(())
   }
   fn unregister_menu_item(&self, p: &str, id: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         if let Some(m) = s.menu_items.get_mut(p) {
            m.remove(id);
            if m.is_empty() {
               s.menu_items.remove(p);
            }
         }
      });
      Ok(())
   }
   fn set_css(&self, p: &str, css: &str) -> Result<(), HostError> {
      self.held_css.wait();
      self.with_state_mut(|s| {
         s.css.insert(p.to_owned(), css.to_owned());
      });
      Ok(())
   }
   fn clear_css(&self, p: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.css.remove(p);
      });
      Ok(())
   }
   fn set_semantic_tokens(&self, p: &str, t: &[ThemeToken]) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.semantic_tokens.insert(p.to_owned(), t.to_vec());
      });
      Ok(())
   }
   fn clear_semantic_tokens(&self, p: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.semantic_tokens.remove(p);
      });
      Ok(())
   }
   fn request_refresh(&self, p: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| s.refreshes.push(p.to_owned()));
      Ok(())
   }
   fn run_as_account(&self, user_id: Option<&str>, call: &mut dyn FnMut()) {
      self.with_state_mut(|s| s.event_accounts.push(user_id.map(str::to_owned)));
      self.held_event.wait();
      call();
   }
   fn revoke_plugin_resources(&self, p: &str) {
      self.with_state_mut(|s| {
         s.call_idle_policies.remove(p);
         s.notification_volume_scales.remove(p);
         s.volume_boosts.remove(p);
         s.badges.remove(p);
         s.panel_items.remove(p);
         s.menu_items.remove(p);
         s.css.remove(p);
         s.semantic_tokens.remove(p);
         if s.streamer_mode_owners.remove(p) {
            s.streamer_mode_requests.push((p.to_owned(), false));
         }
         s.revoked_plugins.push(p.to_owned());
      });
   }

   fwd! {
      set_url_intercept_enabled(p: &str, en: bool) -> Result<(), HostError> => v2_set_url_intercept_enabled;
      set_url_confirm_policy(p: &str, pol: Option<&UrlConfirmPolicy>) -> Result<(), HostError> => v2_set_url_confirm_policy;
      set_ui_targets(p: &str, t: &[UiTarget]) -> Result<(), HostError> => v2_set_ui_targets;
      set_sidebar_collapsed(p: &str, collapsed: bool) -> Result<(), HostError> => v2_set_sidebar_collapsed;
      set_ui_text_scopes(p: &str, sc: &[UiTarget]) -> Result<(), HostError> => v2_set_ui_text_scopes;
      notify_view(p: &str, v: u64) -> Result<(), HostError> => v2_notify_view;
      register_menu_contributor(p: &str, k: &[MenuKind]) -> Result<(), HostError> => v2_register_menu_contributor;
      unregister_menu_contributors(p: &str) -> Result<(), HostError> => v2_unregister_menu_contributors;
      publish_panel_snapshot(p: &str, id: &str, j: &str) -> Result<(), HostError> => v2_publish_panel_snapshot;
      clear_panel_snapshot(p: &str, id: &str) -> Result<(), HostError> => v2_clear_panel_snapshot;
      composer_insert(p: &str, text: &str, focus: bool) -> Result<(), HostError> => v2_composer_insert;
      composer_mention(p: &str, ch: &str, u: &str) -> Result<(), HostError> => v2_composer_mention;
      composer_replace(p: &str, text: &str) -> Result<(), HostError> => v2_composer_replace;
      set_picker_send_policy(p: &str, g: bool, st: bool) -> Result<(), HostError> => v2_set_picker_send_policy;
      set_upload_filename_policy(p: &str, pol: Option<&UploadFilenamePolicy>) -> Result<(), HostError> => v2_set_upload_filename_policy;
      set_upload_filename_callback(p: &str, en: bool) -> Result<(), HostError> => v2_set_upload_filename_callback;
      rest_send(p: &str, route: &RestRoute) -> Result<u64, HostError> => v2_rest_send;
      cancel_request(p: &str, req_id: u64) -> Result<(), HostError> => v2_cancel_request;
      subscribe_rest_responses(p: &str, c: &[RestInterceptClass]) -> Result<(), HostError> => v2_subscribe_rest_responses;
      fetch_attachment(p: &str, url: &str) -> Result<u64, HostError> => v2_fetch_attachment;
      store_read(p: &str, q: &[StoreQuery]) -> Result<u64, HostError> => v2_store_read;
      set_typing_suppression(p: &str, en: bool, ex: &[String]) -> Result<(), HostError> => v2_set_typing_suppression;
      set_message_alert_mute(p: &str, pol: Option<&MessageAlertPolicy>) -> Result<(), HostError> => v2_set_message_alert_mute;
      set_custom_idle_policy(p: &str, pol: Option<&CustomIdlePolicy>) -> Result<(), HostError> => v2_set_custom_idle_policy;
      set_presence_filter(p: &str, pol: Option<&PresenceFilterPolicy>) -> Result<(), HostError> => v2_set_presence_filter;
      set_auto_dnd_policy(p: &str, pol: Option<&AutoDndPolicy>) -> Result<(), HostError> => v2_set_auto_dnd_policy;
      set_status(p: &str, st: UserStatus, ms: Option<u64>) -> Result<(), HostError> => v2_set_status;
      restore_status_on_disable(p: &str, st: Option<UserStatus>) -> Result<(), HostError> => v2_restore_status_on_disable;
      request_presence_publish(p: &str) -> Result<(), HostError> => v2_request_presence_publish;
      set_client_ui_policy(p: &str, patch: &ClientUiPolicyPatch) -> Result<(), HostError> => v2_set_client_ui_policy;
      set_input_policy(p: &str, f1: Option<bool>, mid: Option<bool>) -> Result<(), HostError> => v2_set_input_policy;
      show_typed_toast(p: &str, body: &str, kind: ToastKind) -> Result<(), HostError> => v2_show_typed_toast;
      navigate(p: &str, route: &NavRoute) -> Result<NavigateStatus, HostError> => v2_navigate;
      set_timer(p: &str, ms: u64, rep: bool) -> Result<u64, HostError> => v2_set_timer;
      cancel_timer(p: &str, timer_id: u64) -> Result<(), HostError> => v2_cancel_timer;
      update_custom_rpc(p: &str, snap: Option<&CustomRpcSnapshot>) -> Result<(), HostError> => v2_update_custom_rpc;
      update_music_rpc(p: &str, snap: Option<&MusicRpcSnapshot>) -> Result<(), HostError> => v2_update_music_rpc;
      send_local_overlay_notification(p: &str, req: &LocalOverlayRequest) -> Result<(), HostError> => v2_send_local_overlay_notification;
      set_telemetry_policy(p: &str, pol: Option<&TelemetryPolicy>) -> Result<(), HostError> => v2_set_telemetry_policy;
      http_fetch(p: &str, req: &HttpRequest) -> Result<u64, HostError> => v2_http_fetch;
      set_keybinds(p: &str, c: &[KeyChord]) -> Result<(), HostError> => v2_set_keybinds;
   }
   fn request_composer_text(&self, _p: &str) -> Result<u64, HostError> {
      self.v2_request_composer_text()
   }
   fn is_valid_attachment_url(&self, url: &str) -> bool {
      crate::security_v2::is_valid_attachment_url(url)
   }
   fn own_rpc_app_ids(&self, _p: &str) -> Result<Vec<String>, HostError> {
      Ok(self.with_state_mut(|s| s.v2.own_rpc_app_ids.clone()))
   }
   fn set_experiments_enabled(&self, p: &str, en: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.experiments_enabled.insert(p.to_owned(), en);
      });
      Ok(())
   }
   fn set_system_badge_suppressed(&self, p: &str, sup: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.system_badges_suppressed.insert(p.to_owned(), sup);
      });
      Ok(())
   }
   fn copy_text(&self, p: &str, text: &str) -> Result<bool, HostError> {
      self.with_state_mut(|s| s.v2.clipboard_writes.push((p.to_owned(), text.to_owned())));
      Ok(true)
   }
   fn request_visible_channel(&self, _p: &str) -> Result<u64, HostError> {
      self.v2_request_composer_text()
   }
   fn local_utc_offset_at(&self, _unix_secs: i64) -> Result<Option<i32>, HostError> {
      Ok(self.with_state_mut(|s| s.v2.local_utc_offset_secs))
   }
   fn get_media_snapshot(&self, _p: &str) -> Result<Option<MediaTrackSnapshot>, HostError> {
      Ok(self.with_state_mut(|s| s.v2.media_snapshot.clone()))
   }
   fn request_media_refresh(&self, p: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.media_refreshes.push(p.to_owned()));
      Ok(())
   }
   fn send_media_command(&self, p: &str, cmd: MediaCommand) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.media_commands.push((p.to_owned(), cmd)));
      Ok(())
   }
   fn validate_listenbrainz_base(&self, url: &str) -> Result<Option<String>, HostError> {
      crate::security_v2::validate_listenbrainz_base(url)
   }
   fn open_url(&self, p: &str, url: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.open_urls.push((p.to_owned(), url.to_owned())));
      Ok(())
   }
   fn cancel_http(&self, p: &str, req_id: u64) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.cancelled_http.push((p.to_owned(), req_id)));
      Ok(())
   }
   fn send_message(
      &self,
      p: &str,
      ch: &str,
      c: &str,
      r: Option<&str>,
      t: Option<u64>,
   ) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| s.v2.record_send_message(p, ch, c, r, t)))
   }
   fn edit_message(&self, p: &str, ch: &str, m: &str, c: &str, t: u64) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| s.v2.record_edit_message(p, ch, m, c, t)))
   }
   fn delete_message(&self, p: &str, ch: &str, m: &str, t: u64) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| s.v2.record_delete_message(p, ch, m, t)))
   }
   fn set_reaction(
      &self,
      p: &str,
      ch: &str,
      m: &str,
      e: &str,
      a: bool,
      t: Option<u64>,
   ) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| s.v2.record_reaction(p, ch, m, e, a, t)))
   }
   fn mark_channel_read(&self, p: &str, ch: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .marked_channels_read
            .push((p.to_owned(), ch.to_owned()))
      });
      Ok(())
   }
   fn mark_guilds_read(&self, p: &str, gids: &[String]) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.marked_guilds_read.push((p.to_owned(), gids.to_vec())));
      Ok(())
   }
   fn save_bytes_to_downloads(&self, p: &str, name: &str, d: &[u8]) -> Result<bool, HostError> {
      self.with_state_mut(|s| {
         s.v2
            .saved_bytes
            .push((p.to_owned(), name.to_owned(), d.to_vec()))
      });
      Ok(true)
   }
   fn save_attachment_to_downloads(
      &self,
      p: &str,
      u: &str,
      h: Option<&str>,
   ) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| s.v2.record_save_attachment(p, u, h)))
   }
   fn is_action_key_held(&self, _p: &str, k: HeldActionKey) -> Result<bool, HostError> {
      self.v2_is_action_key_held(k)
   }
   fn set_wave3_client_policy(
      &self,
      p: &str,
      b: u32,
      z: Option<u32>,
      s_: Option<u8>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.set_wave3_policy(p, b, z, s_));
      Ok(())
   }
   fn set_oneko_config(&self, p: &str, e: bool, sp: f32) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.set_oneko(p, e, sp));
      Ok(())
   }
   fn revoke_plugin_v2_resources(&self, p: &str) {
      self.with_state_mut(|s| s.v2.revoke(p));
   }
}
