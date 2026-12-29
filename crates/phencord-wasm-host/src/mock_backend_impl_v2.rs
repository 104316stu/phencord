//! ABI v2 [`MockHostBackend`] helper implementations backing `HostBackend`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use phencord_sdk::{
   types::HostError,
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

use crate::mock_backend::MockHostBackend;

impl MockHostBackend {
   pub(super) fn v2_set_url_intercept_enabled(&self, p: &str, en: bool) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.url_intercept.insert(p.to_owned(), en);
      });
      Ok(())
   }
   pub(super) fn v2_set_url_confirm_policy(
      &self,
      p: &str,
      pol: Option<&UrlConfirmPolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.url_confirm_policies, p, pol));
      Ok(())
   }
   pub(super) fn v2_set_ui_targets(&self, p: &str, t: &[UiTarget]) -> Result<(), HostError> {
      self.with_state_mut(|s| slice_insert(&mut s.v2.ui_targets, p, t));
      Ok(())
   }
   pub(super) fn v2_set_sidebar_collapsed(
      &self,
      p: &str,
      collapsed: bool,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.sidebar_collapse_calls.push((p.to_owned(), collapsed));
         s.v2.sidebar_collapsed.insert(p.to_owned(), collapsed);
      });
      Ok(())
   }
   pub(super) fn v2_set_ui_text_scopes(&self, p: &str, sc: &[UiTarget]) -> Result<(), HostError> {
      self.with_state_mut(|s| slice_insert(&mut s.v2.ui_text_scopes, p, sc));
      Ok(())
   }
   pub(super) fn v2_notify_view(&self, p: &str, v: u64) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.notified_views.push((p.to_owned(), v)));
      Ok(())
   }
   pub(super) fn v2_register_menu_contributor(
      &self,
      p: &str,
      k: &[MenuKind],
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.menu_contributors.insert(p.to_owned(), k.to_vec());
      });
      Ok(())
   }
   pub(super) fn v2_unregister_menu_contributors(&self, p: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.menu_contributors.remove(p);
      });
      Ok(())
   }
   pub(super) fn v2_publish_panel_snapshot(
      &self,
      p: &str,
      id: &str,
      j: &str,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .panel_snapshots
            .entry(p.to_owned())
            .or_default()
            .insert(id.to_owned(), j.to_owned());
      });
      Ok(())
   }
   pub(super) fn v2_clear_panel_snapshot(&self, p: &str, id: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| remove_nested(&mut s.v2.panel_snapshots, p, id));
      Ok(())
   }
   pub(super) fn v2_request_composer_text(&self) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| s.v2.alloc_req_id()))
   }
   pub(super) fn v2_composer_insert(
      &self,
      p: &str,
      text: &str,
      focus: bool,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .composer_inserts
            .push((p.to_owned(), text.to_owned(), focus))
      });
      Ok(())
   }
   pub(super) fn v2_composer_mention(&self, p: &str, ch: &str, u: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .composer_mentions
            .push((p.to_owned(), ch.to_owned(), u.to_owned()))
      });
      Ok(())
   }
   pub(super) fn v2_composer_replace(&self, p: &str, text: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.composer_replaces.push((p.to_owned(), text.to_owned())));
      Ok(())
   }
   pub(super) fn v2_set_picker_send_policy(
      &self,
      p: &str,
      g: bool,
      st: bool,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         opt_insert(&mut s.v2.picker_policies, p, (g || st).then_some(&(g, st)))
      });
      Ok(())
   }
   pub(super) fn v2_set_upload_filename_policy(
      &self,
      p: &str,
      pol: Option<&UploadFilenamePolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.upload_policies, p, pol));
      Ok(())
   }
   pub(super) fn v2_set_upload_filename_callback(
      &self,
      p: &str,
      en: bool,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2.upload_callbacks.insert(p.to_owned(), en);
      });
      Ok(())
   }
   pub(super) fn v2_rest_send(&self, p: &str, route: &RestRoute) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| {
         let id = s.v2.alloc_req_id();
         s.v2.rest_requests.push((p.to_owned(), id, route.clone()));
         id
      }))
   }
   pub(super) fn v2_cancel_request(&self, p: &str, req_id: u64) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.cancelled_requests.push((p.to_owned(), req_id)));
      Ok(())
   }
   pub(super) fn v2_subscribe_rest_responses(
      &self,
      p: &str,
      c: &[RestInterceptClass],
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| slice_insert(&mut s.v2.rest_intercept_subs, p, c));
      Ok(())
   }
   pub(super) fn v2_fetch_attachment(&self, p: &str, url: &str) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| {
         let id = s.v2.alloc_req_id();
         s.v2
            .attachment_fetches
            .push((p.to_owned(), id, url.to_owned()));
         id
      }))
   }
   pub(super) fn v2_store_read(&self, p: &str, q: &[StoreQuery]) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| {
         let id = s.v2.alloc_req_id();
         s.v2.store_reads.push((p.to_owned(), id, q.to_vec()));
         id
      }))
   }
   pub(super) fn v2_set_typing_suppression(
      &self,
      p: &str,
      en: bool,
      ex: &[String],
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         if !en && ex.is_empty() {
            s.v2.typing_policies.remove(p);
         } else {
            s.v2.typing_policies.insert(p.to_owned(), (en, ex.to_vec()));
         }
      });
      Ok(())
   }
   pub(super) fn v2_set_message_alert_mute(
      &self,
      p: &str,
      pol: Option<&MessageAlertPolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.message_alert_policies, p, pol));
      Ok(())
   }
   pub(super) fn v2_set_custom_idle_policy(
      &self,
      p: &str,
      pol: Option<&CustomIdlePolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.custom_idle_policies, p, pol));
      Ok(())
   }
   pub(super) fn v2_set_presence_filter(
      &self,
      p: &str,
      pol: Option<&PresenceFilterPolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.presence_filters, p, pol));
      Ok(())
   }
   pub(super) fn v2_set_auto_dnd_policy(
      &self,
      p: &str,
      pol: Option<&AutoDndPolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.auto_dnd_policies, p, pol));
      Ok(())
   }
   pub(super) fn v2_set_status(
      &self,
      p: &str,
      st: UserStatus,
      ms: Option<u64>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.status_updates.push((p.to_owned(), st, ms)));
      Ok(())
   }
   pub(super) fn v2_restore_status_on_disable(
      &self,
      p: &str,
      st: Option<UserStatus>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.restore_statuses, p, st.as_ref()));
      Ok(())
   }
   pub(super) fn v2_request_presence_publish(&self, p: &str) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.presence_publishes.push(p.to_owned()));
      Ok(())
   }
   pub(super) fn v2_set_client_ui_policy(
      &self,
      p: &str,
      patch: &ClientUiPolicyPatch,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .client_ui_policies
            .entry(p.to_owned())
            .or_default()
            .insert(patch.key_name(), patch.clone());
      });
      Ok(())
   }
   pub(super) fn v2_set_input_policy(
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
   pub(super) fn v2_show_typed_toast(
      &self,
      p: &str,
      body: &str,
      kind: ToastKind,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         s.v2
            .typed_toasts
            .push((p.to_owned(), body.to_owned(), kind))
      });
      Ok(())
   }
   pub(super) fn v2_navigate(
      &self,
      p: &str,
      route: &NavRoute,
   ) -> Result<NavigateStatus, HostError> {
      self.with_state_mut(|s| s.v2.navigations.push((p.to_owned(), route.clone())));
      Ok(NavigateStatus::Navigated)
   }
   pub(super) fn v2_set_timer(&self, p: &str, ms: u64, rep: bool) -> Result<u64, HostError> {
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
   pub(super) fn v2_cancel_timer(&self, p: &str, timer_id: u64) -> Result<(), HostError> {
      self.with_state_mut(|s| {
         if let Some(m) = s.v2.active_timers.get_mut(p) {
            m.remove(&timer_id);
         }
         s.v2.cancelled_timers.push((p.to_owned(), timer_id));
      });
      Ok(())
   }
   pub(super) fn v2_update_custom_rpc(
      &self,
      p: &str,
      snap: Option<&CustomRpcSnapshot>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.custom_rpcs, p, snap));
      Ok(())
   }
   pub(super) fn v2_update_music_rpc(
      &self,
      p: &str,
      snap: Option<&MusicRpcSnapshot>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.music_rpcs, p, snap));
      Ok(())
   }
   pub(super) fn v2_send_local_overlay_notification(
      &self,
      p: &str,
      req: &LocalOverlayRequest,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| s.v2.overlay_notifications.push((p.to_owned(), req.clone())));
      Ok(())
   }
   pub(super) fn v2_set_telemetry_policy(
      &self,
      p: &str,
      pol: Option<&TelemetryPolicy>,
   ) -> Result<(), HostError> {
      self.with_state_mut(|s| opt_insert(&mut s.v2.telemetry_policies, p, pol));
      Ok(())
   }
   pub(super) fn v2_http_fetch(&self, p: &str, req: &HttpRequest) -> Result<u64, HostError> {
      Ok(self.with_state_mut(|s| s.v2.record_http_fetch(p, req)))
   }
   pub(super) fn v2_set_keybinds(&self, p: &str, c: &[KeyChord]) -> Result<(), HostError> {
      self.with_state_mut(|s| slice_insert(&mut s.v2.keybinds, p, c));
      Ok(())
   }
   pub(super) fn v2_is_action_key_held(&self, k: HeldActionKey) -> Result<bool, HostError> {
      Ok(self.with_state_mut(|s| s.v2.held_action_keys.contains(&k)))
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
