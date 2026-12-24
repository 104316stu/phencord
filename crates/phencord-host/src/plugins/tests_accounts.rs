//! Host-level gateway connection account tracking and `waiting_for_ready` tests
//! after Stage 6 native cutover (retired native gateway/incoming plugins live
//! in WASM).

use std::sync::{
   MutexGuard,
   PoisonError,
};

use serde_json::json;

use super::{
   tests_lifecycle::{
      TestEnvGuard,
      base_config_matching_boot_fakenitro,
   },
   *,
};

fn global_lock() -> MutexGuard<'static, ()> {
   super::notifications_state::GLOBAL_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
}

#[test]
fn gateway_connections_track_signed_in_accounts_without_retired_native_plugins() {
   let _env = TestEnvGuard::acquire();
   let _global = global_lock();
   let cfg = base_config_matching_boot_fakenitro();
   init_at_boot(&cfg);

   dispatch_gateway_event_from(1, "READY", &json!({ "user": { "id": "11" } }));
   dispatch_gateway_event_from(2, "READY", &json!({ "user": { "id": "22" } }));
   assert_eq!(api::current_user_id(), Some(11));
   assert_eq!(signed_in_accounts(), [11, 22]);
   assert_eq!([1, 2, 3].map(account_of_state), [Some(11), Some(22), None]);
   assert!(api::is_own_account(11) && api::is_own_account(22));
   assert!(api::is_foreign_user(33) && !api::is_own_account(33));
}

#[test]
fn non_native_catalog_plugins_never_wait_for_ready_or_activate() {
   let _env = TestEnvGuard::acquire();
   let _global = global_lock();
   let mut cfg = base_config_matching_boot_fakenitro();
   init_at_boot(&cfg);
   assert!(!dispatch::waiting_for_ready());

   cfg.plugins.insert("callTimer".to_owned(), true);
   apply_config(&cfg);
   assert!(!is_active("callTimer"));
   assert!(!dispatch::waiting_for_ready());

   note_ready_account(7, 11);
   assert!(!dispatch::waiting_for_ready());
   assert!(!has_active_cap(api::HookCaps::GATEWAY));
}
