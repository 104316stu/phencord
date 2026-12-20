//! [`HostBackend`] trait implementation for [`MockHostBackend`].

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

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
};

use crate::{
   backend::HostBackend,
   mock_backend::MockHostBackend,
};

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

   // ---- ABI v2 mock implementations ----
   fn set_url_intercept_enabled(&self, p: &str, en: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.url_intercept.insert(p.to_owned(), en);
      });
      Ok(())
   }
   fn set_url_confirm_policy(
      &self,
      p: &str,
      pol: Option<&UrlConfirmPolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.url_confirm_policies, p, pol));
      Ok(())
   }
   fn set_ui_targets(&self, p: &str, t: &[UiTarget]) -> Result<(), HostError> {
      self.with_state_mut(|s| slice_insert(&mut s.v2.ui_targets, p, t));
      Ok(())
   }
   fn set_ui_text_scopes(&self, p: &str, sc: &[UiTarget]) -> Result<(), HostError> {
      self.with_state_mut(|s| slice_insert(&mut s.v2.ui_text_scopes, p, sc));
      Ok(())
   }
   fn notify_view(&self, p: &str, v: u64) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.notified_views.push((p.to_owned(), v)));
      Ok(())
   }
   fn register_menu_contributor(&self, p: &str, k: &[MenuKind]) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.menu_contributors.insert(p.to_owned(), k.to_vec());
      });
      Ok(())
   }
   fn unregister_menu_contributors(&self, p: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.menu_contributors.remove(p);
      });
      Ok(())
   }
   fn publish_panel_snapshot(&self, p: &str, id: &str, j: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .panel_snapshots
            .entry(p.to_owned())
            .or_default()
            .insert(id.to_owned(), j.to_owned());
      });
      Ok(())
   }
   fn clear_panel_snapshot(&self, p: &str, id: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| remove_nested(&mut s.v2.panel_snapshots, p, id));
      Ok(())
   }
   fn request_composer_text(&self, _p: &str) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| s.v2.alloc_req_id()))
   }
   fn composer_insert(&self, p: &str, text: &str, focus: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .composer_inserts
            .push((p.to_owned(), text.to_owned(), focus))
      });
      Ok(())
   }
   fn composer_mention(&self, p: &str, ch: &str, u: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .composer_mentions
            .push((p.to_owned(), ch.to_owned(), u.to_owned()))
      });
      Ok(())
   }
   fn composer_replace(&self, p: &str, text: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.composer_replaces.push((p.to_owned(), text.to_owned())));
      Ok(())
   }
   fn set_picker_send_policy(&self, p: &str, g: bool, st: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         opt_insert(&mut s.v2.picker_policies, p, (g || st).then_some(&(g, st)))
      });
      Ok(())
   }
   fn set_upload_filename_policy(
      &self,
      p: &str,
      pol: Option<&UploadFilenamePolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.upload_policies, p, pol));
      Ok(())
   }
   fn set_upload_filename_callback(&self, p: &str, en: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.upload_callbacks.insert(p.to_owned(), en);
      });
      Ok(())
   }
   fn rest_send(&self, p: &str, route: &RestRoute) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| {
         let id = s.v2.alloc_req_id();
         s.v2.rest_requests.push((p.to_owned(), id, route.clone()));
         id
      }))
   }
   fn cancel_request(&self, p: &str, req_id: u64) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.cancelled_requests.push((p.to_owned(), req_id)));
      Ok(())
   }
   fn subscribe_rest_responses(&self, p: &str, c: &[RestInterceptClass]) -> Result<(), HostError> {
      self.with_state_mut(|s| slice_insert(&mut s.v2.rest_intercept_subs, p, c));
      Ok(())
   }
   fn is_valid_attachment_url(&self, url: &str) -> bool {
      crate::security_v2::is_valid_attachment_url(url)
   }
   fn fetch_attachment(&self, p: &str, url: &str) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| {
         let id = s.v2.alloc_req_id();
         s.v2
            .attachment_fetches
            .push((p.to_owned(), id, url.to_owned()));
         id
      }))
   }
   fn store_read(&self, p: &str, q: &[StoreQuery]) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| {
         let id = s.v2.alloc_req_id();
         s.v2.store_reads.push((p.to_owned(), id, q.to_vec()));
         id
      }))
   }
   fn set_typing_suppression(&self, p: &str, en: bool, ex: &[String]) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         if !en && ex.is_empty() {
            s.v2.typing_policies.remove(p);
         } else {
            s.v2.typing_policies.insert(p.to_owned(), (en, ex.to_vec()));
         }
      });
      Ok(())
   }
   fn set_message_alert_mute(
      &self,
      p: &str,
      pol: Option<&MessageAlertPolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.message_alert_policies, p, pol));
      Ok(())
   }
   fn set_custom_idle_policy(
      &self,
      p: &str,
      pol: Option<&CustomIdlePolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.custom_idle_policies, p, pol));
      Ok(())
   }
   fn set_presence_filter(
      &self,
      p: &str,
      pol: Option<&PresenceFilterPolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.presence_filters, p, pol));
      Ok(())
   }
   fn set_auto_dnd_policy(&self, p: &str, pol: Option<&AutoDndPolicy>) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.auto_dnd_policies, p, pol));
      Ok(())
   }
   fn set_status(&self, p: &str, st: UserStatus, ms: Option<u64>) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.status_updates.push((p.to_owned(), st, ms)));
      Ok(())
   }
   fn restore_status_on_disable(&self, p: &str, st: Option<UserStatus>) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.restore_statuses, p, st.as_ref()));
      Ok(())
   }
   fn request_presence_publish(&self, p: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.presence_publishes.push(p.to_owned()));
      Ok(())
   }
   fn own_rpc_app_ids(&self, _p: &str) -> Result<Vec<String>, HostError> {
      Ok(self.with_state_mut(|s| s.v2.own_rpc_app_ids.clone()))
   }
   fn set_client_ui_policy(&self, p: &str, patch: &ClientUiPolicyPatch) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .client_ui_policies
            .entry(p.to_owned())
            .or_default()
            .insert(patch.key_name(), patch.clone());
      });
      Ok(())
   }
   fn set_experiments_enabled(&self, p: &str, en: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.experiments_enabled.insert(p.to_owned(), en);
      });
      Ok(())
   }
   fn set_input_policy(
      &self,
      p: &str,
      f1: Option<bool>,
      mid: Option<bool>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         let entry = s
            .v2
            .input_policies
            .entry(p.to_owned())
            .or_insert((None, None));
         if let Some(v) = f1 {
            entry.0 = Some(v);
         }
         if let Some(v) = mid {
            entry.1 = Some(v);
         }
      });
      Ok(())
   }
   fn set_system_badge_suppressed(&self, p: &str, sup: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.system_badges_suppressed.insert(p.to_owned(), sup);
      });
      Ok(())
   }
   fn show_typed_toast(&self, p: &str, body: &str, kind: ToastKind) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .typed_toasts
            .push((p.to_owned(), body.to_owned(), kind))
      });
      Ok(())
   }
   fn copy_text(&self, p: &str, text: &str) -> Result<bool, HostError> {
      self.with_state_mut(|s| s.v2.clipboard_writes.push((p.to_owned(), text.to_owned())));
      Ok(true)
   }
   fn navigate(&self, p: &str, route: &NavRoute) -> Result<NavigateStatus, HostError> {
      self.with_state_mut(|s| s.v2.navigations.push((p.to_owned(), route.clone())));
      Ok(NavigateStatus::Navigated)
   }
   fn request_visible_channel(&self, _p: &str) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| s.v2.alloc_req_id()))
   }
   fn local_utc_offset_at(&self, _unix_secs: i64) -> Result<Option<i32>, HostError> {
      Ok(self.with_state_mut(|s| s.v2.local_utc_offset_secs))
   }
   fn set_timer(&self, p: &str, ms: u64, rep: bool) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| {
         let id = s.v2.alloc_timer_id();
         s.v2
            .active_timers
            .entry(p.to_owned())
            .or_default()
            .insert(id, (ms, rep));
         id
      }))
   }
   fn cancel_timer(&self, p: &str, timer_id: u64) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         if let Some(m) = s.v2.active_timers.get_mut(p) {
            m.remove(&timer_id);
         }
         s.v2.cancelled_timers.push((p.to_owned(), timer_id));
      });
      Ok(())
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
   fn update_custom_rpc(&self, p: &str, snap: Option<&CustomRpcSnapshot>) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.custom_rpcs, p, snap));
      Ok(())
   }
   fn update_music_rpc(&self, p: &str, snap: Option<&MusicRpcSnapshot>) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.music_rpcs, p, snap));
      Ok(())
   }
   fn validate_listenbrainz_base(&self, url: &str) -> Result<Option<String>, HostError> {
      crate::security_v2::validate_listenbrainz_base(url)
   }
   fn send_local_overlay_notification(
      &self,
      p: &str,
      req: &LocalOverlayRequest,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.overlay_notifications.push((p.to_owned(), req.clone())));
      Ok(())
   }
   fn set_telemetry_policy(&self, p: &str, pol: Option<&TelemetryPolicy>) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.telemetry_policies, p, pol));
      Ok(())
   }
   fn open_url(&self, p: &str, url: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.open_urls.push((p.to_owned(), url.to_owned())));
      Ok(())
   }
   fn http_fetch(
      &self,
      p: &str,
      req: &phencord_sdk::types_v2_wave3::HttpRequest,
   ) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| s.v2.record_http_fetch(p, req)))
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
   fn set_keybinds(
      &self,
      p: &str,
      c: &[phencord_sdk::types_v2_wave3::KeyChord],
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| slice_insert(&mut s.v2.keybinds, p, c));
      Ok(())
   }
   fn is_action_key_held(
      &self,
      _p: &str,
      k: phencord_sdk::types_v2_wave3::HeldActionKey,
   ) -> Result<bool, HostError> {
      Ok(self.with_state_mut(|s| s.v2.held_action_keys.contains(&k)))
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

fn opt_insert<T: Clone>(map: &mut BTreeMap<String, T>, key: &str, val: Option<&T>) {
   match val {
      Some(v) => {
         map.insert(key.to_owned(), v.clone());
      },
      None => {
         map.remove(key);
      },
   }
}

fn slice_insert<T: Clone>(map: &mut BTreeMap<String, Vec<T>>, key: &str, vals: &[T]) {
   if vals.is_empty() {
      map.remove(key);
   } else {
      map.insert(key.to_owned(), vals.to_vec());
   }
}

fn remove_nested<T>(map: &mut BTreeMap<String, BTreeMap<String, T>>, outer: &str, inner: &str) {
   if let Some(m) = map.get_mut(outer) {
      m.remove(inner);
      if m.is_empty() {
         map.remove(outer);
      }
   }
}
