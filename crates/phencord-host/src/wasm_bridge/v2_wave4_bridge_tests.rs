//! Unit tests for Wave 4 owner-gated bridges (`betterUploadButton` and
//! `messageClickActions`) and trusted-pointer `GestureToken` minting.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   Mutex,
   PoisonError,
};

use phencord_sdk::{
   types::HostError,
   types_v2::GrantV2,
   types_v2_ui::{
      DispatchPhase,
      MouseButton,
      UiMouseEvent,
      UiMouseVerdict,
   },
};
use phencord_wasm_host::GrantSet;
use serde_json::{
   Value,
   json,
};

use super::{
   registry,
   v2_backend_wave3,
   v2_wave4_bridge::{
      self,
      ACTION_UPLOAD_LEFT,
      ANCHOR_COMPOSER_ATTACH,
      BETTER_UPLOAD_BUTTON_ID,
      CHAT_OP_PANEL_ID,
      MESSAGE_CLICK_ACTIONS_ID,
      after_ui_mouse_action,
      flush_deferred_chat_ops,
      intercept_chat_op,
   },
};
use crate::{
   actions::{
      chat_ops::test_hook as chat_hook,
      upload_file::test_hook as upload_hook,
   },
   native_input::keybinds,
   plugins::api::UiAction,
   wasm_v2_io::{
      self,
      ActionKind,
      IoCallbacks,
      WASM_UI_ACTION_KEY_TAG,
      state::{
         self,
         BoundMouseAction,
      },
   },
};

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
      std::collections::HashSet::new(),
      grants,
   );
}

#[test]
fn better_upload_button_bridge_enforces_owner_grant_target_and_verdict() {
   let _in = crate::native_input::INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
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

   // Granted for another plugin -> denied for wrong owner.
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
   assert_eq!(upload_hook::last_owner(), Some(BETTER_UPLOAD_BUTTON_ID));

   // Fail-closed host return propagates `Some(false)` so click isn't swallowed.
   upload_hook::set_override(Some(false));
   assert_eq!(
      after_ui_mouse_action(BETTER_UPLOAD_BUTTON_ID, &good_ev, stop),
      Some(false)
   );
   assert_eq!(upload_hook::calls(), 1);
   assert_eq!(upload_hook::last_owner(), Some(BETTER_UPLOAD_BUTTON_ID));

   upload_hook::set_override(None);
   registry::reset_snapshots_for_tests();
}

#[test]
fn ui_mouse_mints_gesture_token_only_for_trusted_pointer_with_message_actions_grant() {
   let _in = crate::native_input::INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _g = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   wasm_v2_io::reset_for_tests();
   registry::reset_snapshots_for_tests();

   let seen: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
   let seen_cb = Arc::clone(&seen);
   let consumed_in_cb: Arc<Mutex<Vec<(bool, bool, bool)>>> = Arc::new(Mutex::new(Vec::new()));
   let consumed_cb = Arc::clone(&consumed_in_cb);
   wasm_v2_io::set_callbacks(IoCallbacks {
      on_ui_mouse_action: Some(Arc::new(move |pid, ev| {
         if let Some(raw) = ev.payload_json.as_deref() {
            if let Ok(parsed) = serde_json::from_str::<Value>(raw) {
               if let Some(tok) = parsed.get("gesture_token").and_then(Value::as_u64) {
                  let wrong_owner = keybinds::consume_gesture_token("otherPlugin", tok);
                  let first = keybinds::consume_gesture_token(pid, tok);
                  let replay = keybinds::consume_gesture_token(pid, tok);
                  consumed_cb
                     .lock()
                     .unwrap_or_else(PoisonError::into_inner)
                     .push((wrong_owner, first, replay));
               }
            }
         }
         seen_cb
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ev.payload_json.clone());
         UiMouseVerdict::default()
      })),
      has_ui_mouse_grant: Some(Arc::new(registry::plugin_has_ui_mouse_grant)),
      has_message_actions_grant: Some(Arc::new(registry::plugin_has_message_actions_grant)),
      ..Default::default()
   });

   let slot_existing = state::register_mouse_action(BoundMouseAction {
      kind:         ActionKind::UiMouse,
      plugin_id:    MESSAGE_CLICK_ACTIONS_ID.to_owned(),
      action_id:    "message_click_action".to_owned(),
      target_id:    Some("200000000000000001".to_owned()),
      payload_json: Some(r#"{"custom":"keep"}"#.to_owned()),
      button:       phencord_sdk::types_v2_ui::MouseButton::Left,
      phase:        phencord_sdk::types_v2_ui::DispatchPhase::Bubble,
   });
   let slot_bad_json = state::register_mouse_action(BoundMouseAction {
      kind:         ActionKind::UiMouse,
      plugin_id:    MESSAGE_CLICK_ACTIONS_ID.to_owned(),
      action_id:    "message_click_action".to_owned(),
      target_id:    Some("200000000000000001".to_owned()),
      payload_json: Some("not-json".to_owned()),
      button:       phencord_sdk::types_v2_ui::MouseButton::Left,
      phase:        phencord_sdk::types_v2_ui::DispatchPhase::Bubble,
   });

   // 1. Trusted pointer WITHOUT MessageActions grant -> no token minted.
   set_mouse_grants(
      &[MESSAGE_CLICK_ACTIONS_ID],
      GrantSet::from_grants_v2(&[GrantV2::UiTapMouse]),
   );
   wasm_v2_io::dispatch_ui_action(UiAction {
      key:             WASM_UI_ACTION_KEY_TAG,
      arg:             slot_existing,
      clicks:          1,
      modifiers:       0,
      trusted_pointer: true,
   });

   // 2. Grant MessageActions, but untrusted/keyboard click -> no token minted.
   set_mouse_grants(
      &[MESSAGE_CLICK_ACTIONS_ID],
      GrantSet::from_grants_v2(&[GrantV2::UiTapMouse, GrantV2::MessageActions]),
   );
   registry::publish_message_actions_grant_ids([MESSAGE_CLICK_ACTIONS_ID.to_owned()].into());
   wasm_v2_io::dispatch_ui_action(UiAction {
      key:             WASM_UI_ACTION_KEY_TAG,
      arg:             slot_existing,
      clicks:          1,
      modifiers:       0,
      trusted_pointer: false,
   });

   // 3. Trusted pointer WITH invalid non-object payload_json -> fail closed.
   wasm_v2_io::dispatch_ui_action(UiAction {
      key:             WASM_UI_ACTION_KEY_TAG,
      arg:             slot_bad_json,
      clicks:          1,
      modifiers:       0,
      trusted_pointer: true,
   });

   // 4. Trusted pointer WITH MessageActions grant -> single-use plugin-bound
   //    token injected alongside existing fields; consumable inside callback
   //    and revoked on return when unused.
   wasm_v2_io::dispatch_ui_action(UiAction {
      key:             WASM_UI_ACTION_KEY_TAG,
      arg:             slot_existing,
      clicks:          1,
      modifiers:       0,
      trusted_pointer: true,
   });

   let got = std::mem::take(&mut *seen.lock().unwrap_or_else(PoisonError::into_inner));
   assert_eq!(got.len(), 4);
   assert_eq!(got[0].as_deref(), Some(r#"{"custom":"keep"}"#));
   assert_eq!(got[1].as_deref(), Some(r#"{"custom":"keep"}"#));
   assert_eq!(got[2].as_deref(), Some("not-json"));

   let parsed: Value = serde_json::from_str(got[3].as_deref().expect("payload")).unwrap();
   assert_eq!(parsed["custom"], "keep");
   let token = parsed["gesture_token"].as_u64().expect("gesture_token");
   assert_ne!(token, 0);
   assert_eq!(
      *consumed_in_cb
         .lock()
         .unwrap_or_else(PoisonError::into_inner),
      vec![(false, true, false)]
   );

   // 5. Unused token minted for a callback that ignores it is immediately
   //    revoked once `dispatch_ui_action` returns.
   let leaked_tok: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
   let leaked_cb = Arc::clone(&leaked_tok);
   wasm_v2_io::set_callbacks(IoCallbacks {
      on_ui_mouse_action: Some(Arc::new(move |_pid, ev| {
         if let Some(tok) = ev
            .payload_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| v.get("gesture_token").and_then(Value::as_u64))
         {
            *leaked_cb.lock().unwrap_or_else(PoisonError::into_inner) = Some(tok);
         }
         UiMouseVerdict::default()
      })),
      has_ui_mouse_grant: Some(Arc::new(registry::plugin_has_ui_mouse_grant)),
      has_message_actions_grant: Some(Arc::new(registry::plugin_has_message_actions_grant)),
      ..Default::default()
   });
   wasm_v2_io::dispatch_ui_action(UiAction {
      key:             WASM_UI_ACTION_KEY_TAG,
      arg:             slot_existing,
      clicks:          1,
      modifiers:       0,
      trusted_pointer: true,
   });
   let unused_tok = leaked_tok
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .expect("minted unused token");
   assert_ne!(unused_tok, 0);
   assert!(!keybinds::consume_gesture_token(
      MESSAGE_CLICK_ACTIONS_ID,
      unused_tok
   ));

   wasm_v2_io::reset_for_tests();
   registry::reset_snapshots_for_tests();
}

#[test]
fn chat_op_bridge_gates_owner_scope_validation_and_reply_fallback() {
   let _in = crate::native_input::INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _g = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _ag = crate::actions::tests::ACTIONS_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   registry::reset_snapshots_for_tests();
   v2_backend_wave3::reset_for_tests();
   v2_wave4_bridge::reset_for_tests();
   chat_hook::set_overrides(Some(true), Some(true));
   v2_wave4_bridge::enable_fallback_capture_for_tests(true);

   // Non-chat-op panel IDs pass straight through to normal snapshot storage.
   assert_eq!(intercept_chat_op("otherPlugin", "normal-panel", "{}"), None);

   let edit_json = json!({
      "op": "edit",
      "channel_id": "130000000000000001",
      "message_id": "200000000000000001",
   })
   .to_string();
   let reply_json = json!({
      "op": "reply",
      "channel_id": "130000000000000001",
      "message_id": "200000000000000002",
      "author_id": "110000000000000003",
      "mention": true,
   })
   .to_string();

   // Missing grant / wrong owner / outside mouse scope -> PermissionDenied.
   assert_eq!(
      intercept_chat_op(MESSAGE_CLICK_ACTIONS_ID, CHAT_OP_PANEL_ID, &edit_json),
      Some(Err(HostError::PermissionDenied))
   );
   set_mouse_grants(
      &[MESSAGE_CLICK_ACTIONS_ID],
      GrantSet::from_grants_v2(&[GrantV2::UiTapMouse, GrantV2::MessageActions]),
   );
   registry::publish_message_actions_grant_ids([MESSAGE_CLICK_ACTIONS_ID.to_owned()].into());
   assert_eq!(
      intercept_chat_op("otherPlugin", CHAT_OP_PANEL_ID, &edit_json),
      Some(Err(HostError::PermissionDenied))
   );
   assert_eq!(
      intercept_chat_op(MESSAGE_CLICK_ACTIONS_ID, CHAT_OP_PANEL_ID, &edit_json),
      Some(Err(HostError::PermissionDenied))
   );

   // Inside mouse scope: reject bad snowflakes and extra fields.
   {
      let _scope = v2_backend_wave3::enter_mouse_action_scope();
      assert_eq!(
         intercept_chat_op(
            MESSAGE_CLICK_ACTIONS_ID,
            CHAT_OP_PANEL_ID,
            r#"{"op":"edit","channel_id":"bad","message_id":"200000000000000001"}"#,
         ),
         Some(Err(HostError::InvalidArgument))
      );
      assert_eq!(
         intercept_chat_op(
            MESSAGE_CLICK_ACTIONS_ID,
            CHAT_OP_PANEL_ID,
            r#"{"op":"edit","channel_id":"130000000000000001","message_id":"200000000000000001","extra":1}"#,
         ),
         Some(Err(HostError::InvalidArgument))
      );
      assert_eq!(
         intercept_chat_op(MESSAGE_CLICK_ACTIONS_ID, CHAT_OP_PANEL_ID, &edit_json),
         Some(Ok(()))
      );
   }
   flush_deferred_chat_ops();
   assert_eq!(chat_hook::take_edits(), vec![(
      130_000_000_000_000_001,
      200_000_000_000_000_001
   )]);
   assert!(v2_wave4_bridge::take_fallback_mentions_for_tests().is_empty());

   // Reply native success does NOT trigger composer_mention fallback.
   {
      let _scope = v2_backend_wave3::enter_mouse_action_scope();
      assert_eq!(
         intercept_chat_op(MESSAGE_CLICK_ACTIONS_ID, CHAT_OP_PANEL_ID, &reply_json),
         Some(Ok(()))
      );
   }
   flush_deferred_chat_ops();
   assert_eq!(chat_hook::take_replies(), vec![(
      130_000_000_000_000_001,
      200_000_000_000_000_002,
      true
   )]);
   assert!(v2_wave4_bridge::take_fallback_mentions_for_tests().is_empty());

   // Reply native fail-closed falls back to composer_mention(channel, author).
   chat_hook::set_overrides(Some(false), Some(false));
   {
      let _scope = v2_backend_wave3::enter_mouse_action_scope();
      assert_eq!(
         intercept_chat_op(MESSAGE_CLICK_ACTIONS_ID, CHAT_OP_PANEL_ID, &reply_json),
         Some(Ok(()))
      );
   }
   flush_deferred_chat_ops();
   assert_eq!(chat_hook::take_replies(), vec![(
      130_000_000_000_000_001,
      200_000_000_000_000_002,
      true
   )]);
   assert_eq!(v2_wave4_bridge::take_fallback_mentions_for_tests(), vec![(
      130_000_000_000_000_001,
      110_000_000_000_000_003
   )]);

   // Without a way to ask Discord the plugin is told at once, nothing waits.
   chat_hook::set_overrides(None, None);
   for op in [&edit_json, &reply_json] {
      let _scope = v2_backend_wave3::enter_mouse_action_scope();
      assert_eq!(
         intercept_chat_op(MESSAGE_CLICK_ACTIONS_ID, CHAT_OP_PANEL_ID, op),
         Some(Err(HostError::Unavailable))
      );
   }
   flush_deferred_chat_ops();
   assert!(v2_wave4_bridge::take_fallback_mentions_for_tests().is_empty());

   // Revoking `messageClickActions` drops a queued op before flush; revoking
   // another plugin preserves it.
   chat_hook::set_overrides(Some(true), Some(true));
   {
      let _scope = v2_backend_wave3::enter_mouse_action_scope();
      assert_eq!(
         intercept_chat_op(MESSAGE_CLICK_ACTIONS_ID, CHAT_OP_PANEL_ID, &edit_json),
         Some(Ok(()))
      );
   }
   v2_wave4_bridge::revoke_plugin("otherPlugin");
   super::v2_backend_policy::revoke_plugin_v2_resources(MESSAGE_CLICK_ACTIONS_ID);
   flush_deferred_chat_ops();
   assert!(chat_hook::take_edits().is_empty());
   assert!(chat_hook::take_replies().is_empty());

   v2_wave4_bridge::reset_for_tests();
   chat_hook::set_overrides(None, None);
   v2_backend_wave3::reset_for_tests();
   registry::reset_snapshots_for_tests();
}

#[test]
fn revoke_drops_queued_action_jobs_for_wave4_owners() {
   let _in = crate::native_input::INPUT_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _g = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _ag = crate::actions::tests::ACTIONS_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let env = crate::actions::tests::EnvGuard::full();
   registry::reset_snapshots_for_tests();
   v2_backend_wave3::reset_for_tests();
   v2_wave4_bridge::reset_for_tests();
   chat_hook::set_overrides(Some(false), Some(false));
   v2_wave4_bridge::enable_fallback_capture_for_tests(false);
   set_mouse_grants(
      &[MESSAGE_CLICK_ACTIONS_ID],
      GrantSet::from_grants_v2(&[GrantV2::UiTapMouse, GrantV2::MessageActions]),
   );
   registry::publish_message_actions_grant_ids([MESSAGE_CLICK_ACTIONS_ID.to_owned()].into());
   env.set_plugin_active(MESSAGE_CLICK_ACTIONS_ID, true);
   env.set_plugin_active(BETTER_UPLOAD_BUTTON_ID, true);
   env.set_plugin_active("otherPlugin", true);

   let reply_json = json!({
      "op": "reply",
      "channel_id": "130000000000000001",
      "message_id": "200000000000000002",
      "author_id": "110000000000000003",
      "mention": true,
   })
   .to_string();
   {
      let _scope = v2_backend_wave3::enter_mouse_action_scope();
      assert_eq!(
         intercept_chat_op(MESSAGE_CLICK_ACTIONS_ID, CHAT_OP_PANEL_ID, &reply_json),
         Some(Ok(()))
      );
   }
   // Native reply fails closed with fallback capture disabled, so
   // `flush_deferred_chat_ops` queues a real `composer_mention` job inside
   // `with_plugin_scope(MESSAGE_CLICK_ACTIONS_ID, ...)`.
   flush_deferred_chat_ops();

   assert!(crate::actions::with_plugin_scope(
      BETTER_UPLOAD_BUTTON_ID,
      || crate::actions::composer_mention(130_000_000_000_000_002, 110_000_000_000_000_004),
   ));
   assert!(crate::actions::with_plugin_scope("otherPlugin", || {
      crate::actions::composer_mention(130_000_000_000_000_099, 110_000_000_000_000_099)
   }));
   assert_eq!(crate::actions::tests::pending_jobs_for_tests(), 3);

   // Unrelated plugin revocation keeps all three jobs.
   v2_wave4_bridge::revoke_plugin("unrelatedPlugin");
   assert_eq!(crate::actions::tests::pending_jobs_for_tests(), 3);

   // Revoking each Wave 4 owner drops only its own queued jobs.
   v2_wave4_bridge::revoke_plugin(MESSAGE_CLICK_ACTIONS_ID);
   assert_eq!(crate::actions::tests::pending_jobs_for_tests(), 2);
   v2_wave4_bridge::revoke_plugin(BETTER_UPLOAD_BUTTON_ID);
   assert_eq!(crate::actions::tests::pending_jobs_for_tests(), 1);

   env.drain();
   assert_eq!(env.take_calls(), vec![(
      "composer_mention".to_owned(),
      "130000000000000099:<@110000000000000099>".to_owned(),
   )]);

   v2_wave4_bridge::reset_for_tests();
   chat_hook::set_overrides(None, None);
   v2_backend_wave3::reset_for_tests();
   registry::reset_snapshots_for_tests();
}
