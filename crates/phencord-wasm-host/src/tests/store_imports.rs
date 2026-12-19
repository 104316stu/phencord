//! Unit tests for `PluginStoreState`, WIT import grant checks, caps, and
//! resource cleanup.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::{
      AtomicU64,
      Ordering,
   },
};

use phencord_sdk::types::Grant;

use crate::{
   bindings::phencord::plugin::{
      host_gateway,
      host_log,
      host_messages,
      host_store,
      host_time,
      host_ui,
      host_voice,
      types as wt,
   },
   limits::{
      MAX_BADGES,
      MAX_CSS_BYTES,
      MAX_LOG_BYTES,
      MAX_MENU_ITEMS,
      MAX_PANEL_ITEMS,
      MAX_STORE_KEY_BYTES,
      MAX_STORE_KEYS,
      MAX_STORE_MUTATIONS_PER_WINDOW,
      MAX_STORE_TOTAL_BYTES,
      MAX_STORE_VALUE_BYTES,
      MAX_THEME_TOKENS,
      MAX_TOASTS_PER_WINDOW,
      STORE_MUTATION_WINDOW_MS,
      TOAST_WINDOW_MS,
   },
   manifest::GrantSet,
   mock_backend::MockHostBackend,
   store_state::PluginStoreState,
};

fn make_state(
   id: &str,
   grants: &[Grant],
) -> (PluginStoreState, Arc<MockHostBackend>, Arc<AtomicU64>) {
   let backend = Arc::new(MockHostBackend::new());
   let denials = Arc::new(AtomicU64::new(0));
   let state = PluginStoreState::new(
      id.to_owned(),
      GrantSet::from_grants(grants),
      Arc::clone(&backend) as Arc<_>,
      Arc::clone(&denials),
   );
   (state, backend, denials)
}

#[test]
fn ungranted_imports_return_permission_denied_and_count_denials() {
   let (mut state, _backend, denials) = make_state("ungranted", &[]);

   assert_eq!(
      host_time::Host::now_ms(&mut state),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_time::Host::unix_ms(&mut state),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_store::Host::get(&mut state, "k".into()),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_store::Host::set(&mut state, "k".into(), "v".into()),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_gateway::Host::current_user_id(&mut state),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_messages::Host::active_channel_id(&mut state),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_voice::Host::set_call_idle_policy(&mut state, true, true),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_voice::Host::narrator_speak(&mut state, wt::NarratorUtterance {
         text:   "hi".into(),
         voice:  None,
         volume: 1.0,
         rate:   1.0,
      }),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_ui::Host::show_toast(&mut state, "t".into(), "b".into()),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_ui::Host::set_css(&mut state, "body{}".into()),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(
      host_ui::Host::request_refresh(&mut state),
      Err(wt::HostError::PermissionDenied)
   );
   assert_eq!(denials.load(Ordering::Relaxed), 11);
}

#[test]
fn store_caps_and_log_truncation_are_enforced() {
   let (mut state, backend, _) = make_state("storePlugin", &[Grant::LocalStore]);

   assert_eq!(
      host_store::Host::set(&mut state, "".into(), "v".into()),
      Err(wt::HostError::InvalidArgument)
   );
   assert_eq!(
      host_store::Host::set(&mut state, "k".repeat(MAX_STORE_KEY_BYTES + 1), "v".into()),
      Err(wt::HostError::LimitExceeded)
   );
   assert_eq!(
      host_store::Host::set(
         &mut state,
         "k".into(),
         "v".repeat(MAX_STORE_VALUE_BYTES + 1)
      ),
      Err(wt::HostError::LimitExceeded)
   );

   for i in 0..MAX_STORE_KEYS {
      if i > 0 && i % (MAX_STORE_MUTATIONS_PER_WINDOW as usize) == 0 {
         backend.advance_ms(STORE_MUTATION_WINDOW_MS);
      }
      host_store::Host::set(&mut state, format!("k{i}"), "ok".into()).unwrap();
   }
   backend.advance_ms(STORE_MUTATION_WINDOW_MS);
   assert_eq!(
      host_store::Host::set(&mut state, "overflow".into(), "ok".into()),
      Err(wt::HostError::LimitExceeded)
   );
   // Updating an existing key still succeeds while within total-byte limit.
   host_store::Host::set(&mut state, "k0".into(), "updated".into()).unwrap();
   assert_eq!(
      host_store::Host::get(&mut state, "k0".into()).unwrap(),
      Some("updated".to_owned())
   );

   backend.advance_ms(STORE_MUTATION_WINDOW_MS);
   host_store::Host::clear(&mut state).unwrap();
   let chunk = "a".repeat(MAX_STORE_VALUE_BYTES - 2);
   for i in 0..8 {
      host_store::Host::set(&mut state, format!("b{i}"), chunk.clone()).unwrap();
   }
   assert!(
      backend
         .store_snapshot("storePlugin")
         .iter()
         .map(|(k, v)| k.len() + v.len())
         .sum::<usize>()
         <= MAX_STORE_TOTAL_BYTES
   );
   assert_eq!(
      host_store::Host::set(&mut state, "b8".into(), "exceeds-total".into()),
      Err(wt::HostError::LimitExceeded)
   );

   // Log is always available and truncated at MAX_LOG_BYTES.
   host_log::Host::log(
      &mut state,
      wt::LogLevel::Info,
      "x".repeat(MAX_LOG_BYTES + 50),
   );
   let snap = backend.snapshot();
   assert_eq!(snap.logs.len(), 1);
   assert_eq!(snap.logs[0].2.len(), MAX_LOG_BYTES);
}

#[test]
fn ui_caps_toast_rate_limit_and_cleanup_revoke_all_resources() {
   let (mut state, backend, _) = make_state("uiPlugin", &[
      Grant::Notifications,
      Grant::UiSurface,
      Grant::DynamicTheme,
      Grant::VoiceCallIdle,
      Grant::Sound,
      Grant::VoiceVolume,
      Grant::Narrator,
   ]);

   for _ in 0..MAX_TOASTS_PER_WINDOW {
      host_ui::Host::show_toast(&mut state, "t".into(), "b".into()).unwrap();
   }
   assert_eq!(
      host_ui::Host::show_toast(&mut state, "t".into(), "b".into()),
      Err(wt::HostError::LimitExceeded)
   );
   backend.advance_ms(TOAST_WINDOW_MS);
   host_ui::Host::show_toast(&mut state, "t".into(), "after-window".into()).unwrap();

   for i in 0..MAX_BADGES {
      host_ui::Host::upsert_badge(&mut state, wt::UiBadge {
         id:        format!("b{i}"),
         target_id: "u1".into(),
         surface:   wt::UiSurfaceKind::MemberList,
         text:      "v".into(),
         tooltip:   None,
         color_hex: None,
      })
      .unwrap();
   }
   assert_eq!(
      host_ui::Host::upsert_badge(&mut state, wt::UiBadge {
         id:        "overflow".into(),
         target_id: "u1".into(),
         surface:   wt::UiSurfaceKind::MemberList,
         text:      "v".into(),
         tooltip:   None,
         color_hex: None,
      },),
      Err(wt::HostError::LimitExceeded)
   );

   for i in 0..MAX_PANEL_ITEMS {
      host_ui::Host::upsert_panel_item(&mut state, wt::UiPanelItem {
         id:        format!("p{i}"),
         title:     "Call".into(),
         subtitle:  None,
         action_id: None,
      })
      .unwrap();
   }
   assert_eq!(
      host_ui::Host::upsert_panel_item(&mut state, wt::UiPanelItem {
         id:        "overflow".into(),
         title:     "Call".into(),
         subtitle:  None,
         action_id: None,
      },),
      Err(wt::HostError::LimitExceeded)
   );

   for i in 0..MAX_MENU_ITEMS {
      host_ui::Host::register_menu_item(&mut state, wt::UiMenuItem {
         id:        format!("m{i}"),
         menu_kind: "stream".into(),
         label:     "Enlarge".into(),
         action_id: "act".into(),
      })
      .unwrap();
   }
   assert_eq!(
      host_ui::Host::register_menu_item(&mut state, wt::UiMenuItem {
         id:        "overflow".into(),
         menu_kind: "stream".into(),
         label:     "Enlarge".into(),
         action_id: "act".into(),
      },),
      Err(wt::HostError::LimitExceeded)
   );

   assert_eq!(
      host_ui::Host::set_css(&mut state, "a".repeat(MAX_CSS_BYTES + 1)),
      Err(wt::HostError::LimitExceeded)
   );
   host_ui::Host::set_css(&mut state, "body{}".into()).unwrap();

   let too_many_tokens: Vec<wt::ThemeToken> = (0..=MAX_THEME_TOKENS)
      .map(|i| {
         wt::ThemeToken {
            name:     format!("tok-{i}"),
            rgba_hex: "#ffffffff".into(),
         }
      })
      .collect();
   assert_eq!(
      host_ui::Host::set_semantic_tokens(&mut state, too_many_tokens),
      Err(wt::HostError::LimitExceeded)
   );
   host_ui::Host::set_semantic_tokens(&mut state, vec![wt::ThemeToken {
      name:     "accent".into(),
      rgba_hex: "#112233ff".into(),
   }])
   .unwrap();

   host_voice::Host::set_call_idle_policy(&mut state, true, true).unwrap();
   host_voice::Host::set_notification_volume_scale(&mut state, Some(2.5)).unwrap();
   host_voice::Host::set_volume_boost(&mut state, Some(9.0)).unwrap();
   host_voice::Host::narrator_speak(&mut state, wt::NarratorUtterance {
      text:   "joined".into(),
      voice:  None,
      volume: 1.0,
      rate:   1.0,
   })
   .unwrap();

   let active = backend.snapshot();
   assert_eq!(
      active.notification_volume_scales.get("uiPlugin"),
      Some(&1.0)
   );
   assert_eq!(active.volume_boosts.get("uiPlugin"), Some(&5.0));

   state.cleanup_resources();
   // Second cleanup call is strictly idempotent.
   state.cleanup_resources();

   let after = backend.snapshot();
   assert!(after.badges.is_empty());
   assert!(after.panel_items.is_empty());
   assert!(after.menu_items.is_empty());
   assert!(after.css.is_empty());
   assert!(after.semantic_tokens.is_empty());
   assert!(after.call_idle_policies.is_empty());
   assert!(after.notification_volume_scales.is_empty());
   assert!(after.volume_boosts.is_empty());
   assert_eq!(after.narrator_stops, vec!["uiPlugin".to_owned()]);
   assert_eq!(after.revoked_plugins, vec!["uiPlugin".to_owned()]);
}
