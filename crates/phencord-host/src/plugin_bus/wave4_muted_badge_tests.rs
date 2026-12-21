//! Pure-safe unit tests for `mutedServersActivityBadge` policy gating, TLS
//! RAII guard discipline, and 4-arg ABI forwarding detours.

#![forbid(unsafe_code)]

use std::{
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::{
      Mutex,
      PoisonError,
   },
};

use super::{
   wave3_policy::{
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
      POLICY_MUTED_SERVERS_BADGE,
      reset_policy_state,
      set_policy_state,
   },
   wave4_muted_badge_hooks::{
      NO_ACTIVITY_BADGE,
      call_detour_activity_for_tests,
      call_detour_muted_for_tests,
      call_detours_with_zero_trampolines_for_tests,
      can_attach_muted_badge_pair,
      eval_is_guild_muted,
      invoke_detour_is_guild_muted_for_tests,
      is_in_guild_activity_badge,
      run_with_activity_badge_guard,
      should_suppress_guild_mute,
      with_mock_trampolines_for_tests,
   },
};

#[derive(Default)]
struct MockCapture {
   last_args:     Option<(usize, u64, u64, u64)>,
   muted_inside:  Option<u8>,
   muted_calls:   usize,
   badge_to_emit: u64,
}

static MOCK_CAPTURE: Mutex<MockCapture> = Mutex::new(MockCapture {
   last_args:     None,
   muted_inside:  None,
   muted_calls:   0,
   badge_to_emit: 0x0400_0000_0000_0001,
});

extern "C" fn mock_is_guild_muted(_state: *const c_void, _guild_id: u64) -> u8 {
   let mut cap = MOCK_CAPTURE.lock().unwrap_or_else(PoisonError::into_inner);
   cap.muted_calls += 1;
   1
}

extern "C" fn mock_guild_activity_badge(
   state: *const c_void,
   guild_id: u64,
   voice_ch_tag: u64,
   voice_ch_val: u64,
) -> u64 {
   let muted = invoke_detour_is_guild_muted_for_tests(state, guild_id);
   let mut cap = MOCK_CAPTURE.lock().unwrap_or_else(PoisonError::into_inner);
   cap.last_args = Some((state as usize, guild_id, voice_ch_tag, voice_ch_val));
   cap.muted_inside = Some(muted);
   if muted != 0 {
      NO_ACTIVITY_BADGE
   } else {
      cap.badge_to_emit
   }
}

#[test]
fn muted_badge_pair_requires_both_rvas() {
   assert!(!can_attach_muted_badge_pair(None, None));
   assert!(!can_attach_muted_badge_pair(Some(0x1000), None));
   assert!(!can_attach_muted_badge_pair(None, Some(0x2000)));
   assert!(can_attach_muted_badge_pair(Some(0x1000), Some(0x2000)));
}

#[test]
fn suppress_guild_mute_truth_table_requires_both_flags() {
   assert!(!should_suppress_guild_mute(false, false));
   assert!(!should_suppress_guild_mute(true, false));
   assert!(!should_suppress_guild_mute(false, true));
   assert!(should_suppress_guild_mute(true, true));

   let mut orig_calls = 0usize;
   assert_eq!(
      eval_is_guild_muted(false, false, || {
         orig_calls += 1;
         1
      }),
      1
   );
   assert_eq!(
      eval_is_guild_muted(true, false, || {
         orig_calls += 1;
         1
      }),
      1
   );
   assert_eq!(
      eval_is_guild_muted(false, true, || {
         orig_calls += 1;
         1
      }),
      1
   );
   assert_eq!(orig_calls, 3);
   assert_eq!(
      eval_is_guild_muted(true, true, || {
         orig_calls += 1;
         1
      }),
      0
   );
   assert_eq!(orig_calls, 3);
}

#[test]
fn activity_badge_guard_handles_policy_off_nesting_and_panic_unwind() {
   assert!(!is_in_guild_activity_badge());

   // Policy OFF leaves the TLS guard untouched.
   run_with_activity_badge_guard(false, || {
      assert!(!is_in_guild_activity_badge());
   });
   assert!(!is_in_guild_activity_badge());

   // Re-entrant nesting preserves the outer `true` state until the outer drops.
   run_with_activity_badge_guard(true, || {
      assert!(is_in_guild_activity_badge());
      run_with_activity_badge_guard(true, || {
         assert!(is_in_guild_activity_badge());
      });
      assert!(is_in_guild_activity_badge());
      run_with_activity_badge_guard(false, || {
         assert!(is_in_guild_activity_badge());
      });
      assert!(is_in_guild_activity_badge());
   });
   assert!(!is_in_guild_activity_badge());

   // Panic unwind still restores the TLS guard to `false`.
   let res = panic::catch_unwind(AssertUnwindSafe(|| {
      run_with_activity_badge_guard(true, || {
         assert!(is_in_guild_activity_badge());
         panic!("simulated unwind");
      });
   }));
   assert!(res.is_err());
   assert!(!is_in_guild_activity_badge());
}

#[test]
fn detours_forward_all_four_args_and_scope_mute_suppression_to_badge() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_policy_state();

   {
      let mut cap = MOCK_CAPTURE.lock().unwrap_or_else(PoisonError::into_inner);
      *cap = MockCapture {
         last_args:     None,
         muted_inside:  None,
         muted_calls:   0,
         badge_to_emit: 0x0400_0000_0000_0001,
      };
   }

   with_mock_trampolines_for_tests(
      mock_guild_activity_badge,
      mock_is_guild_muted,
      |d_badge, d_muted| {
         // Policy OFF: guild stays muted inside and outside activity badge.
         let badge_off = call_detour_activity_for_tests(d_badge, 0x1234_5678, 999, 1, 777);
         assert_eq!(badge_off, NO_ACTIVITY_BADGE);
         assert_eq!(call_detour_muted_for_tests(d_muted, 0x1234_5678, 999), 1);
         {
            let cap = MOCK_CAPTURE.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!(cap.last_args, Some((0x1234_5678, 999, 1, 777)));
            assert_eq!(cap.muted_inside, Some(1));
            assert_eq!(cap.muted_calls, 2);
         }

         // Policy ON: badge sees unmuted (0), while outside callers still see
         // muted (1) for notifications, context menus, and dimming.
         set_policy_state(
            POLICY_MUTED_SERVERS_BADGE,
            DEFAULT_AVATAR_ZOOM_X100,
            FRIEND_SORT_DEFAULT,
         );
         assert_eq!(call_detour_muted_for_tests(d_muted, 0xABCD, 42), 1);
         let badge_on = call_detour_activity_for_tests(d_badge, 0xDEAD_BEEF, 555, 0, 888);
         assert_eq!(badge_on, 0x0400_0000_0000_0001);
         assert!(!is_in_guild_activity_badge());
         assert_eq!(call_detour_muted_for_tests(d_muted, 0xDEAD_BEEF, 555), 1);
         {
            let cap = MOCK_CAPTURE.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!(cap.last_args, Some((0xDEAD_BEEF, 555, 0, 888)));
            assert_eq!(cap.muted_inside, Some(0));
            assert_eq!(cap.muted_calls, 4);
         }

         // Toggling policy back OFF restores suppression immediately.
         reset_policy_state();
         let badge_off_again = call_detour_activity_for_tests(d_badge, 0x1000, 1, 1, 2);
         assert_eq!(badge_off_again, NO_ACTIVITY_BADGE);
         assert!(!is_in_guild_activity_badge());
      },
   );
}

#[test]
fn detours_with_zero_trampolines_return_safe_sentinels() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_policy_state();
   assert_eq!(
      call_detours_with_zero_trampolines_for_tests(),
      (NO_ACTIVITY_BADGE, 0)
   );
}
