use super::*;

const STOCK: u64 = 600_000;
const MIN: u64 = 60_000;

#[test]
fn chosen_timeout_is_used_as_is_up_to_the_stock_period() {
   assert_eq!(
      effective_idle_threshold(Some(3 * MIN), STOCK, Some(0)),
      3 * MIN
   );
   assert_eq!(
      effective_idle_threshold(Some(3 * MIN), STOCK, None),
      3 * MIN
   );
   assert_eq!(
      effective_idle_threshold(Some(10 * MIN), STOCK, Some(0)),
      STOCK
   );
}

#[test]
fn long_timeout_is_reached_while_the_task_keeps_the_stock_cadence() {
   // Away for 0, 11 and 25 minutes with a 30 minute timeout: Discord's idle
   // time stays below the value, the task wakes at most one stock period later,
   // and at 30 minutes it goes idle.
   assert_eq!(
      effective_idle_threshold(Some(30 * MIN), STOCK, Some(0)),
      10 * MIN
   );
   assert_eq!(
      effective_idle_threshold(Some(30 * MIN), STOCK, Some(11 * MIN)),
      21 * MIN
   );
   assert_eq!(
      effective_idle_threshold(Some(30 * MIN), STOCK, Some(25 * MIN)),
      30 * MIN
   );
   assert_eq!(
      effective_idle_threshold(Some(30 * MIN), STOCK, None),
      30 * MIN
   );
}

#[test]
fn never_idle_stays_ahead_of_the_idle_time() {
   assert_eq!(effective_idle_threshold(None, STOCK, Some(0)), STOCK);
   assert_eq!(
      effective_idle_threshold(None, STOCK, Some(45 * MIN)),
      55 * MIN
   );
   assert_eq!(
      effective_idle_threshold(None, STOCK, Some(u64::MAX)),
      u64::MAX
   );
   assert_eq!(effective_idle_threshold(None, STOCK, None), NEVER_IDLE_MS);
}

#[test]
fn threshold_is_written_only_into_a_validated_layout() {
   // First sight must hold the stock value, otherwise the field is not the
   // threshold.
   assert_eq!(
      idle_threshold_write(0x1234_5678_9ABC, STOCK, false, Some(MIN)),
      None
   );
   assert_eq!(
      idle_threshold_write(STOCK + 1, STOCK, false, Some(MIN)),
      None
   );
   assert_eq!(
      idle_threshold_write(STOCK, STOCK, false, Some(MIN)),
      Some(MIN)
   );
   assert_eq!(idle_threshold_write(STOCK, 0, true, Some(MIN)), None);
   // Validated: our own earlier value is replaced, nothing is written when it
   // already matches.
   assert_eq!(
      idle_threshold_write(MIN, STOCK, true, Some(5 * MIN)),
      Some(5 * MIN)
   );
   assert_eq!(
      idle_threshold_write(5 * MIN, STOCK, true, Some(5 * MIN)),
      None
   );
}

#[test]
fn disabling_restores_the_stock_threshold() {
   assert_eq!(idle_threshold_write(MIN, STOCK, true, None), Some(STOCK));
   assert_eq!(idle_threshold_write(STOCK, STOCK, true, None), None);
   assert_eq!(idle_threshold_write(STOCK, STOCK, false, None), None);
}

#[test]
fn every_account_publishes_once_per_change() {
   let mut tracked = Vec::new();
   assert!(claim_publish(&mut tracked, 0xA000, 1));
   assert!(!claim_publish(&mut tracked, 0xA000, 1));
   assert!(claim_publish(&mut tracked, 0xB000, 1));
   assert!(!claim_publish(&mut tracked, 0xB000, 1));
   assert!(claim_publish(&mut tracked, 0xA000, 2));
   assert!(!claim_publish(&mut tracked, 0xA000, 2));
   assert!(claim_publish(&mut tracked, 0xB000, 3));
}

#[test]
fn tracked_accounts_stay_bounded() {
   let mut tracked = Vec::new();
   for client in 0..(MAX_TRACKED_CLIENTS + 4) {
      assert!(claim_publish(&mut tracked, 0x1000 + client, 1));
   }
   assert_eq!(tracked.len(), MAX_TRACKED_CLIENTS);
   assert!(!claim_publish(
      &mut tracked,
      0x1000 + MAX_TRACKED_CLIENTS + 3,
      1
   ));
}

#[test]
fn custom_idle_never_rewrites_a_presence_packet() {
   let _guard = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   for minutes in [0u64, 1, 10, 30] {
      let policy = phencord_sdk::types_v2_system::CustomIdlePolicy {
         disable_auto_idle: minutes == 0,
         timeout_ms:        minutes.saturating_mul(60_000),
      };
      crate::wasm_bridge::set_custom_idle_policy("customIdle", Some(&policy)).unwrap();
      for status in 0..=5 {
         assert_eq!(
            super::super::transform_outbound_presence_status(status, false, false),
            status
         );
      }
      crate::wasm_bridge::set_custom_idle_policy("customIdle", None).unwrap();
   }
   crate::wasm_bridge::revoke_plugin_v2_resources("customIdle");
}

#[test]
fn threshold_is_changed_where_the_state_keeps_it_and_put_back() {
   let _guard = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let choose = |minutes: Option<u64>| {
      let policy = minutes.map(|minutes| {
         phencord_sdk::types_v2_system::CustomIdlePolicy {
            disable_auto_idle: false,
            timeout_ms:        minutes * MIN,
         }
      });
      crate::wasm_bridge::set_custom_idle_policy("customIdle", policy.as_ref()).unwrap();
   };
   // `2.0.102043` keeps a flag and 30 seconds in front, older builds nothing.
   for (offset, fresh) in [
      (0x20, [1, 30_000, 0xAAAA, 0xBBBB, STOCK, 0xCCCC]),
      (0, [STOCK, 30_000, 0xAAAA, 0xBBBB, 1, 0xCCCC]),
   ] {
      reset_for_tests();
      STOCK_IDLE_MS.store(STOCK, Ordering::Release);
      IDLE_THRESHOLD_OFF.store(offset, Ordering::Release);
      let mut state = fresh;
      let with = |ms: u64| {
         let mut expected = fresh;
         expected[offset / 8] = ms;
         expected
      };
      adjust_idle_threshold(state.as_mut_ptr());
      assert_eq!(state, fresh, "the plugin is off");
      choose(Some(1));
      adjust_idle_threshold(state.as_mut_ptr());
      assert_eq!(state, with(MIN));
      choose(None);
      adjust_idle_threshold(state.as_mut_ptr());
      assert_eq!(state, fresh);

      // A state without the stock value in that place is left alone.
      reset_for_tests();
      STOCK_IDLE_MS.store(STOCK, Ordering::Release);
      IDLE_THRESHOLD_OFF.store(offset, Ordering::Release);
      choose(Some(1));
      let mut other = with(STOCK + 1);
      adjust_idle_threshold(other.as_mut_ptr());
      assert_eq!(other, with(STOCK + 1));
      choose(None);
   }
   reset_for_tests();
   crate::wasm_bridge::revoke_plugin_v2_resources("customIdle");
}
