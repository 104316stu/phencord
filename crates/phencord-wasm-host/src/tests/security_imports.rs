//! Host-import bounds, rate-limit, empty-CSS/token, and error-rollback
//! regression tests.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   sync::{
      Arc,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
};

use phencord_sdk::types::{
   Grant,
   HostError,
   LogLevel,
   NarratorUtterance,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};

use crate::{
   backend::HostBackend,
   bindings::phencord::plugin::{
      host_gateway,
      host_messages,
      host_settings,
      host_store,
      host_ui,
      host_voice,
      types as wt,
   },
   limits::{
      MAX_ID_BYTES,
      MAX_NARRATOR_OPS_PER_WINDOW,
      MAX_NARRATOR_RATE,
      MAX_NARRATOR_VOLUME,
      MAX_NOTICES_PER_WINDOW,
      MAX_REFRESHES_PER_WINDOW,
      MAX_STORE_MUTATIONS_PER_WINDOW,
      MAX_STREAMER_MODE_OPS_PER_WINDOW,
      MAX_TEXT_BYTES,
      MIN_NARRATOR_RATE,
      NARRATOR_WINDOW_MS,
      NOTICE_WINDOW_MS,
      REFRESH_WINDOW_MS,
      STORE_MUTATION_WINDOW_MS,
      STREAMER_MODE_WINDOW_MS,
   },
   manifest::{
      GrantSet,
      MAX_SETTING_KEY_LEN,
   },
   mock_backend::MockHostBackend,
   store_state::PluginStoreState,
};

struct FailingBackend {
   fail_remove: AtomicBool,
   fail_save:   AtomicBool,
}

impl FailingBackend {
   fn new() -> Self {
      Self {
         fail_remove: AtomicBool::new(true),
         fail_save:   AtomicBool::new(true),
      }
   }
}

impl HostBackend for FailingBackend {
   fn log(&self, _: &str, _: LogLevel, _: &str) {}
   fn now_ms(&self) -> u64 {
      100
   }
   fn unix_ms(&self) -> u64 {
      100
   }
   fn get_setting_bool(&self, _: &str, _: &str) -> Option<bool> {
      None
   }
   fn get_setting_string(&self, _: &str, _: &str) -> Option<String> {
      None
   }
   fn get_setting_number(&self, _: &str, _: &str) -> Option<f64> {
      None
   }
   fn store_load(&self, _: &str) -> Result<BTreeMap<String, String>, HostError> {
      Ok(BTreeMap::new())
   }
   fn store_save_async(&self, _: &str, _: BTreeMap<String, String>) -> Result<(), HostError> {
      if self.fail_save.load(Ordering::Relaxed) {
         Err(HostError::Internal)
      } else {
         Ok(())
      }
   }
   fn current_user_id(&self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn is_own_account(&self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn is_foreign_user(&self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn active_channel_id(&self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn active_guild_id(&self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn emit_local_notice(&self, _: &str, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_call_idle_policy(&self, _: &str, _: bool, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn set_notification_volume_scale(&self, _: &str, _: Option<f32>) -> Result<(), HostError> {
      Ok(())
   }
   fn set_volume_boost(&self, _: &str, _: Option<f64>) -> Result<(), HostError> {
      Ok(())
   }
   fn os_double_click_ms(&self) -> Result<Option<u64>, HostError> {
      Ok(None)
   }
   fn request_streamer_mode(&self, _: &str, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_speak(&self, _: &str, _: &NarratorUtterance) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_stop(&self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn show_toast(&self, _: &str, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_badge(&self, _: &str, _: &UiBadge) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_badge(&self, _: &str, _: &str) -> Result<(), HostError> {
      if self.fail_remove.load(Ordering::Relaxed) {
         Err(HostError::Internal)
      } else {
         Ok(())
      }
   }
   fn upsert_panel_item(&self, _: &str, _: &UiPanelItem) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_panel_item(&self, _: &str, _: &str) -> Result<(), HostError> {
      if self.fail_remove.load(Ordering::Relaxed) {
         Err(HostError::Internal)
      } else {
         Ok(())
      }
   }
   fn register_menu_item(&self, _: &str, _: &UiMenuItem) -> Result<(), HostError> {
      Ok(())
   }
   fn unregister_menu_item(&self, _: &str, _: &str) -> Result<(), HostError> {
      if self.fail_remove.load(Ordering::Relaxed) {
         Err(HostError::Internal)
      } else {
         Ok(())
      }
   }
   fn set_css(&self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_css(&self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_semantic_tokens(&self, _: &str, _: &[ThemeToken]) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_semantic_tokens(&self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn request_refresh(&self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn revoke_plugin_resources(&self, _: &str) {}
}

fn make_state(grants: &[Grant]) -> (PluginStoreState, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let state = PluginStoreState::new(
      "secPlugin".to_owned(),
      GrantSet::from_grants(grants),
      Arc::clone(&backend) as Arc<_>,
      Arc::new(AtomicU64::new(0)),
   );
   (state, backend)
}

#[test]
fn blocker2_ui_voice_and_settings_bounds_are_enforced() {
   let (mut state, backend) = make_state(&[Grant::UiSurface, Grant::Narrator, Grant::Gateway]);

   assert_eq!(
      host_gateway::Host::is_own_account(&mut state, "x".repeat(MAX_ID_BYTES + 1)),
      Err(wt::HostError::InvalidArgument)
   );
   assert_eq!(
      host_ui::Host::upsert_badge(&mut state, wt::UiBadge {
         id:        "b1".into(),
         target_id: "".into(),
         surface:   wt::UiSurfaceKind::MemberList,
         text:      "ok".into(),
         tooltip:   None,
         color_hex: None,
      }),
      Err(wt::HostError::InvalidArgument)
   );
   assert_eq!(
      host_ui::Host::upsert_badge(&mut state, wt::UiBadge {
         id:        "b1".into(),
         target_id: "u1".into(),
         surface:   wt::UiSurfaceKind::MemberList,
         text:      "t".repeat(MAX_TEXT_BYTES + 1),
         tooltip:   None,
         color_hex: None,
      }),
      Err(wt::HostError::LimitExceeded)
   );
   assert_eq!(
      host_ui::Host::upsert_badge(&mut state, wt::UiBadge {
         id:        "b1".into(),
         target_id: "u1".into(),
         surface:   wt::UiSurfaceKind::MemberList,
         text:      "ok".into(),
         tooltip:   None,
         color_hex: Some("red".into()),
      }),
      Err(wt::HostError::InvalidArgument)
   );
   assert_eq!(
      host_ui::Host::upsert_panel_item(&mut state, wt::UiPanelItem {
         id:        "p1".into(),
         title:     "t".repeat(MAX_TEXT_BYTES + 1),
         subtitle:  None,
         action_id: None,
      }),
      Err(wt::HostError::LimitExceeded)
   );
   assert_eq!(
      host_ui::Host::register_menu_item(&mut state, wt::UiMenuItem {
         id:        "m1".into(),
         menu_kind: "stream".into(),
         label:     "".into(),
         action_id: "act".into(),
      }),
      Err(wt::HostError::InvalidArgument)
   );
   assert_eq!(
      host_voice::Host::narrator_speak(&mut state, wt::NarratorUtterance {
         text:   "hello".into(),
         voice:  Some("v".repeat(MAX_ID_BYTES + 1)),
         volume: 1.0,
         rate:   1.0,
      }),
      Err(wt::HostError::LimitExceeded)
   );
   assert_eq!(
      host_voice::Host::narrator_speak(&mut state, wt::NarratorUtterance {
         text:   "hello".into(),
         voice:  Some("bad\0voice".into()),
         volume: 1.0,
         rate:   1.0,
      }),
      Err(wt::HostError::InvalidArgument)
   );
   host_voice::Host::narrator_speak(&mut state, wt::NarratorUtterance {
      text:   "clamped".into(),
      voice:  None,
      volume: 1.0e30,
      rate:   -5.0,
   })
   .unwrap();
   let utt = &backend.snapshot().narrator_utterances[0].1;
   assert_eq!(utt.volume, MAX_NARRATOR_VOLUME);
   assert_eq!(utt.rate, MIN_NARRATOR_RATE);
   const {
      assert!(MIN_NARRATOR_RATE < MAX_NARRATOR_RATE);
   }
   backend.set_number("secPlugin", "ok", 1.0);
   assert!(
      host_settings::Host::get_number(&mut state, "k".repeat(MAX_SETTING_KEY_LEN + 1)).is_none()
   );
}

#[test]
fn major5_and_minor5_rate_limits_empty_css_and_error_rollback() {
   let (mut state, backend) = make_state(&[
      Grant::IncomingMessage,
      Grant::Narrator,
      Grant::StreamerMode,
      Grant::UiSurface,
      Grant::DynamicTheme,
      Grant::LocalStore,
   ]);

   for _ in 0..MAX_NOTICES_PER_WINDOW {
      host_messages::Host::emit_local_notice(&mut state, "c1".into(), "msg".into()).unwrap();
   }
   assert_eq!(
      host_messages::Host::emit_local_notice(&mut state, "c1".into(), "msg".into()),
      Err(wt::HostError::LimitExceeded)
   );
   backend.advance_ms(NOTICE_WINDOW_MS);
   host_messages::Host::emit_local_notice(&mut state, "c1".into(), "ok".into()).unwrap();

   for _ in 0..MAX_NARRATOR_OPS_PER_WINDOW {
      host_voice::Host::narrator_stop(&mut state).unwrap();
   }
   assert_eq!(
      host_voice::Host::narrator_stop(&mut state),
      Err(wt::HostError::LimitExceeded)
   );
   backend.advance_ms(NARRATOR_WINDOW_MS);
   host_voice::Host::narrator_stop(&mut state).unwrap();

   for _ in 0..MAX_STREAMER_MODE_OPS_PER_WINDOW {
      host_voice::Host::request_streamer_mode(&mut state, false).unwrap();
   }
   assert_eq!(
      host_voice::Host::request_streamer_mode(&mut state, true),
      Err(wt::HostError::LimitExceeded)
   );
   backend.advance_ms(STREAMER_MODE_WINDOW_MS);
   host_voice::Host::request_streamer_mode(&mut state, false).unwrap();

   for _ in 0..MAX_REFRESHES_PER_WINDOW {
      host_ui::Host::request_refresh(&mut state).unwrap();
   }
   assert_eq!(
      host_ui::Host::request_refresh(&mut state),
      Err(wt::HostError::LimitExceeded)
   );
   backend.advance_ms(REFRESH_WINDOW_MS);
   host_ui::Host::request_refresh(&mut state).unwrap();

   for i in 0..MAX_STORE_MUTATIONS_PER_WINDOW {
      host_store::Host::set(&mut state, "k".into(), format!("{i}")).unwrap();
   }
   assert_eq!(
      host_store::Host::set(&mut state, "k".into(), "overflow".into()),
      Err(wt::HostError::LimitExceeded)
   );
   backend.advance_ms(STORE_MUTATION_WINDOW_MS);

   host_ui::Host::set_css(&mut state, "body{}".into()).unwrap();
   host_ui::Host::set_css(&mut state, "".into()).unwrap();
   assert!(!state.owned.has_css);
   assert!(backend.snapshot().css.is_empty());

   host_ui::Host::set_semantic_tokens(&mut state, vec![wt::ThemeToken {
      name:     "accent".into(),
      rgba_hex: "#112233ff".into(),
   }])
   .unwrap();
   host_ui::Host::set_semantic_tokens(&mut state, vec![]).unwrap();
   assert!(!state.owned.has_semantic_tokens);
   assert!(backend.snapshot().semantic_tokens.is_empty());

   let failing = Arc::new(FailingBackend::new());
   let mut fstate = PluginStoreState::new(
      "failPlugin".to_owned(),
      GrantSet::from_grants(&[Grant::UiSurface, Grant::LocalStore]),
      failing,
      Arc::new(AtomicU64::new(0)),
   );
   host_ui::Host::upsert_badge(&mut fstate, wt::UiBadge {
      id:        "b1".into(),
      target_id: "u1".into(),
      surface:   wt::UiSurfaceKind::MemberList,
      text:      "x".into(),
      tooltip:   None,
      color_hex: None,
   })
   .unwrap();
   assert_eq!(
      host_ui::Host::remove_badge(&mut fstate, "b1".into()),
      Err(wt::HostError::Internal)
   );
   assert!(fstate.owned.badges.contains("b1"));
   assert_eq!(
      host_store::Host::set(&mut fstate, "k".into(), "v".into()),
      Err(wt::HostError::Internal)
   );
   assert_eq!(host_store::Host::get(&mut fstate, "k".into()), Ok(None));
}
