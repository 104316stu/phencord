//! Unit tests for Wave 4 owner-gated bridges (`betterUploadButton`).

#![forbid(unsafe_code)]

use std::sync::PoisonError;

use phencord_sdk::{
   types_v2::GrantV2,
   types_v2_ui::{
      DispatchPhase,
      MouseButton,
      UiMouseEvent,
      UiMouseVerdict,
   },
};
use phencord_wasm_host::GrantSet;

use super::{
   registry,
   v2_wave4_bridge::{
      ACTION_UPLOAD_LEFT,
      ANCHOR_COMPOSER_ATTACH,
      BETTER_UPLOAD_BUTTON_ID,
      after_ui_mouse_action,
   },
};
use crate::actions::upload_file::test_hook as upload_hook;

fn upload_ev(
   action_id: &str,
   target_id: Option<&str>,
   button: MouseButton,
   phase: DispatchPhase,
) -> UiMouseEvent {
   UiMouseEvent {
      action_id: action_id.to_owned(),
      target_id: target_id.map(str::to_owned),
      button,
      phase,
      shift: false,
      ctrl: false,
      alt: false,
      meta: false,
      payload_json: None,
      clicks: 1,
   }
}

fn set_mouse_grants(ids: &[&str], grants: GrantSet) {
   registry::publish_active_snapshot(
      ids.iter().map(|&s| s.to_owned()).collect(),
      ids.iter().map(|&s| s.to_owned()).collect(),
      grants,
   );
}

#[test]
fn better_upload_button_bridge_enforces_owner_grant_target_and_verdict() {
   let _g = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _ag = crate::actions::tests::ACTIONS_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   registry::reset_snapshots_for_tests();
   upload_hook::set_override(Some(true));

   let stop = UiMouseVerdict {
      stop_propagation: true,
   };
   let pass = UiMouseVerdict {
      stop_propagation: false,
   };
   let good_ev = upload_ev(
      ACTION_UPLOAD_LEFT,
      Some(ANCHOR_COMPOSER_ATTACH),
      MouseButton::Left,
      DispatchPhase::Capture,
   );

   // Without grant -> denied.
   assert_eq!(
      after_ui_mouse_action(BETTER_UPLOAD_BUTTON_ID, &good_ev, stop),
      None
   );
   assert_eq!(upload_hook::calls(), 0);

   // Granted for another plugin -> denied for both wrong owner and
   // impersonator.
   set_mouse_grants(
      &["otherPlugin", BETTER_UPLOAD_BUTTON_ID],
      GrantSet::from_grants_v2(&[GrantV2::UiTapMouse]),
   );
   assert_eq!(after_ui_mouse_action("otherPlugin", &good_ev, stop), None);
   assert_eq!(upload_hook::calls(), 0);

   // Wrong anchor (`channel-attach` popup ID), button, phase, action, or pass
   // verdict.
   let bad_cases = [
      (
         upload_ev(
            ACTION_UPLOAD_LEFT,
            Some("channel-attach"),
            MouseButton::Left,
            DispatchPhase::Capture,
         ),
         stop,
      ),
      (
         upload_ev(
            ACTION_UPLOAD_LEFT,
            Some(ANCHOR_COMPOSER_ATTACH),
            MouseButton::Right,
            DispatchPhase::Capture,
         ),
         stop,
      ),
      (
         upload_ev(
            ACTION_UPLOAD_LEFT,
            Some(ANCHOR_COMPOSER_ATTACH),
            MouseButton::Left,
            DispatchPhase::Bubble,
         ),
         stop,
      ),
      (
         upload_ev(
            "better-upload-button-menu",
            Some(ANCHOR_COMPOSER_ATTACH),
            MouseButton::Left,
            DispatchPhase::Capture,
         ),
         stop,
      ),
      (good_ev.clone(), pass),
   ];
   for (ev, v) in bad_cases {
      assert_eq!(after_ui_mouse_action(BETTER_UPLOAD_BUTTON_ID, &ev, v), None);
   }
   assert_eq!(upload_hook::calls(), 0);

   // Valid owner + grant + composer-attach + left + capture + stop -> triggers.
   assert_eq!(
      after_ui_mouse_action(BETTER_UPLOAD_BUTTON_ID, &good_ev, stop),
      Some(true)
   );
   assert_eq!(upload_hook::calls(), 1);

   // Fail-closed host return propagates `Some(false)` so click isn't swallowed.
   upload_hook::set_override(Some(false));
   assert_eq!(
      after_ui_mouse_action(BETTER_UPLOAD_BUTTON_ID, &good_ev, stop),
      Some(false)
   );
   assert_eq!(upload_hook::calls(), 1);

   upload_hook::set_override(None);
   registry::reset_snapshots_for_tests();
}
