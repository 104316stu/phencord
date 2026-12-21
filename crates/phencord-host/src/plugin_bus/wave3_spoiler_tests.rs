//! Tests for per-message and per-channel `revealAllSpoilers` detours,
//! disable cleanup, and Gateway/message JSON tracking.

use std::{
   ffi::c_void,
   sync::{
      PoisonError,
      atomic::Ordering,
   },
};

use serde_json::json;

use super::{
   ACTIVE_GATEWAY,
   ORIG_GATEWAY_DISPATCH,
   presence::{
      detour_gateway_dispatch,
      is_observed_gateway_event,
   },
   spoiler_reveal::{
      MAX_SPOILER_EVENT_LEN,
      global_counts,
      is_spoiler_revealed,
      record_gateway_message_bytes,
      record_gateway_message_value,
      record_message_channel,
      record_message_json_bytes,
      reveal_channel,
      reveal_message,
   },
   wave3_hooks::{
      ORIG_SPOILER_APP,
      ORIG_SPOILER_INLINE,
      ORIG_SPOILER_STATE,
      detour_spoiler_app_revealed,
      detour_spoiler_inline_revealed,
      detour_spoiler_state_revealed,
   },
   wave3_policy::{
      POLICY_REVEAL_ALL_SPOILERS,
      reset_policy_state,
      set_policy_state,
   },
};

unsafe extern "C" fn orig_inline_false(_ctx: *const c_void, _msg_id: u64, _idx: u16) -> u8 {
   0
}

unsafe extern "C" fn orig_item_false(
   _owner: *const c_void,
   _msg_id: u64,
   _item_id: u64,
   _kind: u8,
   _pref: u8,
) -> u8 {
   0
}

fn check_all_three_detours(msg_id: u64, kind: u8) -> (u8, u8, u8) {
   let null = std::ptr::null();
   // SAFETY: Trampoline slots are initialized to `orig_*_false` while holding
   // `THEME_TEST_LOCK`.
   unsafe {
      (
         detour_spoiler_inline_revealed(null, msg_id, 0),
         detour_spoiler_app_revealed(null, msg_id, 9, kind, 0),
         detour_spoiler_state_revealed(null, msg_id, 9, kind, 0),
      )
   }
}

#[test]
fn spoiler_detours_reveal_only_clicked_message_or_channel_and_clear_on_disable() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let prev_in =
      ORIG_SPOILER_INLINE.swap(orig_inline_false as *const () as usize, Ordering::AcqRel);
   let prev_app = ORIG_SPOILER_APP.swap(orig_item_false as *const () as usize, Ordering::AcqRel);
   let prev_st = ORIG_SPOILER_STATE.swap(orig_item_false as *const () as usize, Ordering::AcqRel);
   reset_policy_state();

   // 1. Enabling without clicking reveals NOTHING.
   set_policy_state(POLICY_REVEAL_ALL_SPOILERS, 200, 0);
   assert!(!is_spoiler_revealed(100));
   assert_eq!(check_all_three_detours(100, 4), (0, 0, 0));
   assert_eq!(check_all_three_detours(200, 4), (0, 0, 0));

   // 2. Clicking one message reveals ONLY that message's user spoilers (`kind
   //    == 4`).
   assert!(reveal_message(100));
   assert!(is_spoiler_revealed(100));
   assert!(!is_spoiler_revealed(200));
   assert_eq!(check_all_three_detours(100, 4), (1, 1, 1));
   assert_eq!(check_all_three_detours(100, 2), (1, 0, 0)); // non-user spoiler preserved on app/state
   assert_eq!(check_all_three_detours(200, 4), (0, 0, 0));
   assert_eq!(check_all_three_detours(0, 4), (0, 0, 0));

   // 3. Ctrl+Shift+click reveals ONLY tracked messages in that channel.
   record_message_channel(301, 77);
   record_message_channel(302, 77);
   record_message_channel(401, 88);
   assert!(reveal_channel(77));
   assert_eq!(check_all_three_detours(301, 4), (1, 1, 1));
   assert_eq!(check_all_three_detours(302, 4), (1, 1, 1));
   assert_eq!(check_all_three_detours(401, 4), (0, 0, 0));
   assert_eq!(check_all_three_detours(999, 4), (0, 0, 0));

   // 4. Disabling clears all revealed sets and mappings, even after re-enable.
   set_policy_state(0, 200, 0);
   assert_eq!(global_counts(), (0, 0, 0));
   assert_eq!(check_all_three_detours(100, 4), (0, 0, 0));
   assert_eq!(check_all_three_detours(301, 4), (0, 0, 0));

   // Calls while disabled must not stage stale reveals.
   assert!(!reveal_message(100));
   assert!(!reveal_channel(77));
   record_message_channel(301, 77);
   assert_eq!(global_counts(), (0, 0, 0));

   set_policy_state(POLICY_REVEAL_ALL_SPOILERS, 200, 0);
   assert_eq!(check_all_three_detours(100, 4), (0, 0, 0));
   assert_eq!(check_all_three_detours(301, 4), (0, 0, 0));

   reset_policy_state();
   ORIG_SPOILER_INLINE.store(prev_in, Ordering::Release);
   ORIG_SPOILER_APP.store(prev_app, Ordering::Release);
   ORIG_SPOILER_STATE.store(prev_st, Ordering::Release);
}

#[test]
fn gateway_and_message_json_feed_channel_map_only_when_enabled() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_policy_state();

   // Disabled: ignores everything.
   record_gateway_message_bytes(b"MESSAGE_CREATE", br#"{"id":"11","channel_id":"5"}"#);
   assert_eq!(global_counts(), (0, 0, 0));

   set_policy_state(POLICY_REVEAL_ALL_SPOILERS, 200, 0);
   // Unrelated gateway event ignored.
   record_gateway_message_bytes(b"TYPING_START", br#"{"id":"12","channel_id":"5"}"#);
   assert_eq!(global_counts().2, 0);

   // String and integer snowflakes accepted from MESSAGE_CREATE,
   // MESSAGE_UPDATE, and raw message JSON.
   record_gateway_message_bytes(
      b"MESSAGE_CREATE",
      br#"{"id":"11","channel_id":"5","content":"||secret||"}"#,
   );
   record_gateway_message_bytes(b"MESSAGE_UPDATE", br#"{"id":12,"channel_id":5}"#);
   record_gateway_message_value("MESSAGE_CREATE", &json!({"id": "13", "channel_id": "6"}));
   record_message_json_bytes(br#"{"id":"14","channel_id":"5","extra":{"nested":true}}"#);
   // Zero / malformed ignored.
   record_message_json_bytes(br#"{"id":"0","channel_id":"5"}"#);
   record_message_json_bytes(br#"{"id":"bad","channel_id":"5"}"#);
   record_message_json_bytes(b"not json");
   assert_eq!(global_counts().2, 4);

   assert!(reveal_channel(5));
   assert!(is_spoiler_revealed(11));
   assert!(is_spoiler_revealed(12));
   assert!(is_spoiler_revealed(14));
   assert!(!is_spoiler_revealed(13));

   reset_policy_state();
   assert_eq!(global_counts(), (0, 0, 0));
}

#[test]
fn gateway_dispatch_tracks_spoiler_ids_without_broadcasting_message_events() {
   #[allow(clippy::too_many_arguments)]
   unsafe extern "C" fn noop_dispatch(
      _observers: usize,
      _len: usize,
      _state: usize,
      _event: *const u8,
      _event_len: usize,
      _payload: *const u8,
      _payload_len: usize,
      _extra0: usize,
      _extra1: usize,
   ) {
   }

   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let prev_orig =
      ORIG_GATEWAY_DISPATCH.swap(noop_dispatch as *const () as usize, Ordering::AcqRel);
   let prev_gw = ACTIVE_GATEWAY.swap(true, Ordering::AcqRel);
   crate::plugins::reset_for_tests();
   crate::wasm_bridge::reset_for_tests();
   reset_policy_state();
   set_policy_state(POLICY_REVEAL_ALL_SPOILERS, 200, 0);

   assert!(
      !is_observed_gateway_event("MESSAGE_CREATE"),
      "POLICY_REVEAL_ALL_SPOILERS must not mark MESSAGE_CREATE observed for all gateway plugins"
   );
   assert!(
      !is_observed_gateway_event("MESSAGE_UPDATE"),
      "POLICY_REVEAL_ALL_SPOILERS must not mark MESSAGE_UPDATE observed for all gateway plugins"
   );

   for (ev, body) in [
      ("MESSAGE_CREATE", r#"{"id":"501","channel_id":"55"}"#),
      ("MESSAGE_UPDATE", r#"{"id":"502","channel_id":"55"}"#),
   ] {
      // SAFETY: `ORIG_GATEWAY_DISPATCH` holds `noop_dispatch`; slices remain
      // live across the call.
      unsafe {
         detour_gateway_dispatch(
            0,
            0,
            0,
            ev.as_ptr(),
            ev.len(),
            body.as_ptr(),
            body.len(),
            0,
            0,
         );
      }
   }

   // Oversized unobserved MESSAGE_CREATE payload is skipped safely.
   let pad = "x".repeat(MAX_SPOILER_EVENT_LEN);
   let oversized = format!(r#"{{"id":"503","channel_id":"55","pad":"{pad}"}}"#);
   // SAFETY: `ORIG_GATEWAY_DISPATCH` holds `noop_dispatch`; slices remain
   // live across the call.
   unsafe {
      detour_gateway_dispatch(
         0,
         0,
         0,
         b"MESSAGE_CREATE".as_ptr(),
         b"MESSAGE_CREATE".len(),
         oversized.as_ptr(),
         oversized.len(),
         0,
         0,
      );
   }

   assert_eq!(global_counts().2, 2);
   assert!(reveal_channel(55));
   assert!(is_spoiler_revealed(501));
   assert!(is_spoiler_revealed(502));
   assert!(!is_spoiler_revealed(503));

   reset_policy_state();
   ACTIVE_GATEWAY.store(prev_gw, Ordering::Release);
   ORIG_GATEWAY_DISPATCH.store(prev_orig, Ordering::Release);
}
