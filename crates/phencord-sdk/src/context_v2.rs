//! Capability-scoped ABI v2 plugin context and typed host handles.

#![forbid(unsafe_code)]

use crate::{
   context::{
      Cx,
      GatewayHandle,
      LogHandle,
      MessagesHandle,
      StoreHandle,
      TimeHandle,
      UiHandle,
      VoiceHandle,
   },
   context_v2_wave3::{
      ActionsHandle,
      HttpHandle,
      KeybindsHandle,
      PolicyHandle,
   },
   plugin_v2::HostApiV2,
   settings::Settings,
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

/// Context passed into ABI v2 callbacks with access to both v0.1 and v0.2 host
/// handles.
pub struct CxV2<'a, S: Settings> {
   host:     &'a mut dyn HostApiV2,
   settings: Option<S>,
}

impl<'a, S: Settings> CxV2<'a, S> {
   pub fn new(host: &'a mut dyn HostApiV2) -> Self {
      let settings = S::load(host);
      Self {
         host,
         settings: Some(settings),
      }
   }

   pub fn with_settings(host: &'a mut dyn HostApiV2, settings: S) -> Self {
      Self {
         host,
         settings: Some(settings),
      }
   }

   pub fn settings(&self) -> &S {
      match self.settings.as_ref() {
         Some(settings) => settings,
         None => unreachable!("CxV2 settings always present outside with_v1"),
      }
   }

   pub fn settings_mut(&mut self) -> &mut S {
      self.settings.get_or_insert_with(|| S::load(self.host))
   }

   pub fn reload_settings(&mut self) {
      self.settings = Some(S::load(self.host));
   }

   pub fn into_settings(self) -> S {
      self.settings.unwrap_or_else(|| S::load(self.host))
   }

   /// Temporarily lends `self` as a v0.1 [`Cx`] so default `*_v2` methods can
   /// forward safely without reloading settings.
   pub fn with_v1<R>(&mut self, f: impl FnOnce(&mut Cx<'_, S>) -> R) -> R {
      let settings = self.settings.take().unwrap_or_else(|| S::load(self.host));
      let mut v1 = Cx::with_settings(self.host, settings);
      let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut v1)));
      self.settings = Some(v1.into_settings());
      match out {
         Ok(val) => val,
         Err(payload) => std::panic::resume_unwind(payload),
      }
   }

   pub fn log(&mut self) -> LogHandle<'_> {
      LogHandle::from_host(self.host)
   }

   pub fn time(&mut self) -> TimeHandle<'_> {
      TimeHandle::from_host(self.host)
   }

   pub fn store(&mut self) -> StoreHandle<'_> {
      StoreHandle::from_host(self.host)
   }

   pub fn gateway(&mut self) -> GatewayHandle<'_> {
      GatewayHandle::from_host(self.host)
   }

   pub fn messages(&mut self) -> MessagesHandle<'_> {
      MessagesHandle::from_host(self.host)
   }

   pub fn voice(&mut self) -> VoiceHandle<'_> {
      VoiceHandle::from_host(self.host)
   }

   pub fn ui(&mut self) -> UiHandle<'_> {
      UiHandle::from_host(self.host)
   }

   pub fn urls(&mut self) -> UrlsHandle<'_> {
      UrlsHandle { host: self.host }
   }

   pub fn ui_tap(&mut self) -> UiTapHandle<'_> {
      UiTapHandle { host: self.host }
   }

   pub fn composer(&mut self) -> ComposerHandle<'_> {
      ComposerHandle { host: self.host }
   }

   pub fn rest(&mut self) -> RestHandle<'_> {
      RestHandle { host: self.host }
   }

   pub fn presence(&mut self) -> PresenceHandle<'_> {
      PresenceHandle { host: self.host }
   }

   pub fn system(&mut self) -> SystemHandle<'_> {
      SystemHandle { host: self.host }
   }

   pub fn http(&mut self) -> HttpHandle<'_> {
      HttpHandle { host: self.host }
   }

   pub fn actions(&mut self) -> ActionsHandle<'_> {
      ActionsHandle { host: self.host }
   }

   pub fn keybinds(&mut self) -> KeybindsHandle<'_> {
      KeybindsHandle { host: self.host }
   }

   pub fn policy(&mut self) -> PolicyHandle<'_> {
      PolicyHandle { host: self.host }
   }
}

pub struct UrlsHandle<'a> {
   host: &'a mut dyn HostApiV2,
}

impl UrlsHandle<'_> {
   pub fn set_url_intercept_enabled(&mut self, enabled: bool) -> Result<(), HostError> {
      self.host.set_url_intercept_enabled(enabled)
   }

   pub fn set_url_confirm_policy(
      &mut self,
      policy: Option<&UrlConfirmPolicy>,
   ) -> Result<(), HostError> {
      self.host.set_url_confirm_policy(policy)
   }
}

pub struct UiTapHandle<'a> {
   host: &'a mut dyn HostApiV2,
}

impl UiTapHandle<'_> {
   pub fn set_ui_targets(&mut self, targets: &[UiTarget]) -> Result<(), HostError> {
      self.host.set_ui_targets(targets)
   }

   pub fn set_sidebar_collapsed(&mut self, collapsed: bool) -> Result<(), HostError> {
      self.host.set_sidebar_collapsed(collapsed)
   }

   pub fn set_ui_text_scopes(&mut self, scopes: &[UiTarget]) -> Result<(), HostError> {
      self.host.set_ui_text_scopes(scopes)
   }

   pub fn notify_view(&mut self, view_id: u64) -> Result<(), HostError> {
      self.host.notify_view(view_id)
   }

   pub fn register_menu_contributor(&mut self, kinds: &[MenuKind]) -> Result<(), HostError> {
      self.host.register_menu_contributor(kinds)
   }

   pub fn unregister_menu_contributors(&mut self) -> Result<(), HostError> {
      self.host.unregister_menu_contributors()
   }

   pub fn publish_panel_snapshot(
      &mut self,
      panel_id: &str,
      snapshot_json: &str,
   ) -> Result<(), HostError> {
      self.host.publish_panel_snapshot(panel_id, snapshot_json)
   }

   pub fn clear_panel_snapshot(&mut self, panel_id: &str) -> Result<(), HostError> {
      self.host.clear_panel_snapshot(panel_id)
   }
}

pub struct ComposerHandle<'a> {
   host: &'a mut dyn HostApiV2,
}

impl ComposerHandle<'_> {
   pub fn request_composer_text(&mut self) -> Result<u64, HostError> {
      self.host.request_composer_text()
   }

   pub fn composer_insert(&mut self, text: &str, focus: bool) -> Result<(), HostError> {
      self.host.composer_insert(text, focus)
   }

   pub fn composer_mention(&mut self, channel_id: &str, user_id: &str) -> Result<(), HostError> {
      self.host.composer_mention(channel_id, user_id)
   }

   pub fn composer_replace(&mut self, text: &str) -> Result<(), HostError> {
      self.host.composer_replace(text)
   }

   pub fn set_picker_send_policy(
      &mut self,
      intercept_gif: bool,
      intercept_sticker: bool,
   ) -> Result<(), HostError> {
      self
         .host
         .set_picker_send_policy(intercept_gif, intercept_sticker)
   }

   pub fn set_upload_filename_policy(
      &mut self,
      policy: Option<&UploadFilenamePolicy>,
   ) -> Result<(), HostError> {
      self.host.set_upload_filename_policy(policy)
   }

   pub fn set_upload_filename_callback(&mut self, enabled: bool) -> Result<(), HostError> {
      self.host.set_upload_filename_callback(enabled)
   }
}

pub struct RestHandle<'a> {
   host: &'a mut dyn HostApiV2,
}

impl RestHandle<'_> {
   pub fn rest_send(&mut self, route: &RestRoute) -> Result<u64, HostError> {
      self.host.rest_send(route)
   }

   pub fn cancel_request(&mut self, req_id: u64) -> Result<(), HostError> {
      self.host.cancel_request(req_id)
   }

   pub fn subscribe_rest_responses(
      &mut self,
      classes: &[RestInterceptClass],
   ) -> Result<(), HostError> {
      self.host.subscribe_rest_responses(classes)
   }

   pub fn is_valid_attachment_url(&mut self, url: &str) -> bool {
      self.host.is_valid_attachment_url(url)
   }

   pub fn fetch_attachment(&mut self, url: &str) -> Result<u64, HostError> {
      self.host.fetch_attachment(url)
   }

   pub fn store_read(&mut self, queries: &[StoreQuery]) -> Result<u64, HostError> {
      self.host.store_read(queries)
   }
}

pub struct PresenceHandle<'a> {
   host: &'a mut dyn HostApiV2,
}

impl PresenceHandle<'_> {
   pub fn set_typing_suppression(
      &mut self,
      enabled: bool,
      excluded_channel_ids: &[String],
   ) -> Result<(), HostError> {
      self
         .host
         .set_typing_suppression(enabled, excluded_channel_ids)
   }

   pub fn set_message_alert_mute(
      &mut self,
      policy: Option<&MessageAlertPolicy>,
   ) -> Result<(), HostError> {
      self.host.set_message_alert_mute(policy)
   }

   pub fn set_custom_idle_policy(
      &mut self,
      policy: Option<CustomIdlePolicy>,
   ) -> Result<(), HostError> {
      self.host.set_custom_idle_policy(policy)
   }

   pub fn set_presence_filter(
      &mut self,
      policy: Option<&PresenceFilterPolicy>,
   ) -> Result<(), HostError> {
      self.host.set_presence_filter(policy)
   }

   pub fn set_auto_dnd_policy(&mut self, policy: Option<&AutoDndPolicy>) -> Result<(), HostError> {
      self.host.set_auto_dnd_policy(policy)
   }

   pub fn set_status(
      &mut self,
      status: UserStatus,
      duration_ms: Option<u64>,
   ) -> Result<(), HostError> {
      self.host.set_status(status, duration_ms)
   }

   pub fn restore_status_on_disable(
      &mut self,
      status: Option<UserStatus>,
   ) -> Result<(), HostError> {
      self.host.restore_status_on_disable(status)
   }

   pub fn request_presence_publish(&mut self) -> Result<(), HostError> {
      self.host.request_presence_publish()
   }

   pub fn own_rpc_app_ids(&mut self) -> Result<Vec<String>, HostError> {
      self.host.own_rpc_app_ids()
   }
}

pub struct SystemHandle<'a> {
   host: &'a mut dyn HostApiV2,
}

impl SystemHandle<'_> {
   pub fn set_client_ui_policy(&mut self, patch: &ClientUiPolicyPatch) -> Result<(), HostError> {
      self.host.set_client_ui_policy(patch)
   }

   pub fn set_experiments_enabled(&mut self, enabled: bool) -> Result<(), HostError> {
      self.host.set_experiments_enabled(enabled)
   }

   pub fn set_input_policy(
      &mut self,
      no_f1: Option<bool>,
      no_middle_click_paste: Option<bool>,
   ) -> Result<(), HostError> {
      self.host.set_input_policy(no_f1, no_middle_click_paste)
   }

   pub fn set_system_badge_suppressed(&mut self, suppressed: bool) -> Result<(), HostError> {
      self.host.set_system_badge_suppressed(suppressed)
   }

   pub fn show_typed_toast(&mut self, body: &str, kind: ToastKind) -> Result<(), HostError> {
      self.host.show_typed_toast(body, kind)
   }

   pub fn copy_text(&mut self, text: &str) -> Result<bool, HostError> {
      self.host.copy_text(text)
   }

   pub fn navigate(&mut self, route: &NavRoute) -> Result<NavigateStatus, HostError> {
      self.host.navigate(route)
   }

   pub fn request_visible_channel(&mut self) -> Result<u64, HostError> {
      self.host.request_visible_channel()
   }

   pub fn local_utc_offset_at(&mut self, unix_secs: i64) -> Result<Option<i32>, HostError> {
      self.host.local_utc_offset_at(unix_secs)
   }

   pub fn set_timer(&mut self, interval_ms: u64, repeating: bool) -> Result<u64, HostError> {
      self.host.set_timer(interval_ms, repeating)
   }

   pub fn cancel_timer(&mut self, timer_id: u64) -> Result<(), HostError> {
      self.host.cancel_timer(timer_id)
   }

   pub fn get_media_snapshot(&mut self) -> Result<Option<MediaTrackSnapshot>, HostError> {
      self.host.get_media_snapshot()
   }

   pub fn request_media_refresh(&mut self) -> Result<(), HostError> {
      self.host.request_media_refresh()
   }

   pub fn send_media_command(&mut self, cmd: MediaCommand) -> Result<(), HostError> {
      self.host.send_media_command(cmd)
   }

   pub fn update_custom_rpc(
      &mut self,
      snapshot: Option<&CustomRpcSnapshot>,
   ) -> Result<(), HostError> {
      self.host.update_custom_rpc(snapshot)
   }

   pub fn update_music_rpc(
      &mut self,
      snapshot: Option<&MusicRpcSnapshot>,
   ) -> Result<(), HostError> {
      self.host.update_music_rpc(snapshot)
   }

   pub fn validate_listenbrainz_base(&mut self, url: &str) -> Result<Option<String>, HostError> {
      self.host.validate_listenbrainz_base(url)
   }

   pub fn send_local_overlay_notification(
      &mut self,
      req: &LocalOverlayRequest,
   ) -> Result<(), HostError> {
      self.host.send_local_overlay_notification(req)
   }

   pub fn set_telemetry_policy(
      &mut self,
      policy: Option<TelemetryPolicy>,
   ) -> Result<(), HostError> {
      self.host.set_telemetry_policy(policy)
   }

   pub fn open_url(&mut self, url: &str) -> Result<(), HostError> {
      self.host.open_url(url)
   }
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::{
      settings::{
         SettingReader,
         read_bool,
      },
      testing::MockHostV2,
      types::SettingDef,
   };

   #[derive(Debug, PartialEq, Eq)]
   struct TestSettings {
      flag: bool,
   }

   impl Settings for TestSettings {
      fn schema() -> Vec<SettingDef> {
         Vec::new()
      }

      fn load(reader: &dyn SettingReader) -> Self {
         Self {
            flag: read_bool(reader, "flag", false),
         }
      }
   }

   #[test]
   fn with_v1_restores_settings_on_unwind() {
      let mut host = MockHostV2::default();
      let mut cx = CxV2::with_settings(&mut host, TestSettings { flag: true });

      let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
         cx.with_v1(|v1| {
            assert!(v1.settings().flag);
            panic!("simulated callback panic");
         });
      }));
      assert!(res.is_err());

      assert!(cx.settings().flag);
      cx.settings_mut().flag = false;
      assert!(!cx.with_v1(|v1| v1.settings().flag));
      assert_eq!(cx.into_settings(), TestSettings { flag: false });
   }

   #[test]
   fn with_v1_does_not_reload_settings() {
      struct CountingSettings {
         flag: bool,
      }
      thread_local! {
         static LOAD_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
      }
      impl Settings for CountingSettings {
         fn schema() -> Vec<SettingDef> {
            Vec::new()
         }

         fn load(reader: &dyn SettingReader) -> Self {
            LOAD_CALLS.with(|c| c.set(c.get() + 1));
            Self {
               flag: read_bool(reader, "flag", false),
            }
         }
      }

      LOAD_CALLS.with(|c| c.set(0));
      let mut host = MockHostV2::default();
      let mut cx = CxV2::with_settings(&mut host, CountingSettings { flag: true });
      assert!(cx.with_v1(|v1| v1.settings().flag));
      assert!(cx.settings().flag);
      assert_eq!(LOAD_CALLS.with(std::cell::Cell::get), 0);

      let mut cx2 = CxV2::<CountingSettings>::new(&mut host);
      assert_eq!(LOAD_CALLS.with(std::cell::Cell::get), 1);
      assert!(!cx2.with_v1(|v1| v1.settings().flag));
      assert_eq!(LOAD_CALLS.with(std::cell::Cell::get), 1);
   }
}
