//! The Gateway observer for incoming plugins and for those switched on later:
//! it is attached for them and keeps what Discord says about the accounts,
//! against a fake trampoline.

use std::{
   cell::Cell,
   ffi::c_void,
   fs,
   ptr,
   sync::{
      MutexGuard,
      PoisonError,
      atomic::Ordering,
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_hook::memory::TrampolinePage;
use phencord_sigscan::FakeNitroSigs;

use super::{
   ACTIVE_ACCOUNTS,
   ACTIVE_GATEWAY,
   ATTACHED_CAPS,
   KEEPS_MESSAGES,
   ORIG_FROM_STR_MESSAGE,
   ORIG_GATEWAY_DISPATCH,
   TARGETS,
   install::{
      attach_caps_for,
      ensure_caps,
      hooks_for,
      tests::RELOCATABLE_BUSY_STUB,
   },
   messages::detour_from_str_message,
   presence::{
      detour_gateway_dispatch,
      ready_account,
   },
};
use crate::plugins::api::HookCaps;

thread_local! {
    static FORWARDED: Cell<u32> = const { Cell::new(0) };
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn fake_dispatch(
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
   FORWARDED.with(|n| n.set(n.get() + 1));
}

/// Holds the lock of every test that changes plugin and account state, and
/// resets both ways.
struct Env {
   _lock: MutexGuard<'static, ()>,
}

impl Env {
   fn acquire() -> Self {
      let lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      crate::plugins::reset_for_tests();
      Self { _lock: lock }
   }
}

impl Drop for Env {
   fn drop(&mut self) {
      ORIG_GATEWAY_DISPATCH.store(0, Ordering::Release);
      super::set_active_caps(HookCaps::NONE);
      ACTIVE_ACCOUNTS.store(false, Ordering::Release);
      crate::plugins::apply_config(&PhencordConfig::default());
      crate::plugins::reset_for_tests();
   }
}

struct ForgetTargets;

impl Drop for ForgetTargets {
   fn drop(&mut self) {
      *TARGETS.lock().unwrap_or_else(PoisonError::into_inner) = None;
      ORIG_FROM_STR_MESSAGE.store(0, Ordering::Release);
      ATTACHED_CAPS.store(0, Ordering::Release);
   }
}

/// Shows an event of `connection` to the Gateway observer as Discord would,
/// with the flags `ensure_caps` raises for the plugins that are on. The caller
/// holds the plugin test lock.
pub fn observe_for_tests(connection: usize, event: &str, payload: &str) {
   let gateway_plugins = crate::plugins::has_active_cap(HookCaps::GATEWAY);
   ensure_caps(if gateway_plugins {
      HookCaps::GATEWAY
   } else {
      HookCaps::NONE
   });
   ORIG_GATEWAY_DISPATCH.store(fake_dispatch as *const () as usize, Ordering::Release);
   deliver(connection, event, payload);
   ORIG_GATEWAY_DISPATCH.store(0, Ordering::Release);
   super::set_active_caps(HookCaps::NONE);
   ACTIVE_ACCOUNTS.store(false, Ordering::Release);
}

fn deliver(state: usize, event: &str, payload: &str) {
   // SAFETY: `ORIG_GATEWAY_DISPATCH` holds `fake_dispatch`; the slices live
   // across the call.
   unsafe {
      detour_gateway_dispatch(
         0,
         0,
         state,
         event.as_ptr(),
         event.len(),
         payload.as_ptr(),
         payload.len(),
         0,
         0,
      );
   }
}

/// Has Discord read a message as it would while no plugin that is on listens to
/// messages. The caller holds the plugin test lock.
pub fn read_message_for_tests(payload: &str) {
   unsafe extern "C" fn fake_from_str(
      sret: *mut c_void,
      _: *const u8,
      _: usize,
      _: usize,
      _: usize,
      _: usize,
   ) -> *mut c_void {
      sret
   }
   ensure_caps(HookCaps::NONE);
   ORIG_FROM_STR_MESSAGE.store(fake_from_str as *const () as usize, Ordering::Release);
   // SAFETY: `payload` outlives the call, and the fake original touches
   // nothing.
   unsafe {
      detour_from_str_message(ptr::null_mut(), payload.as_ptr(), payload.len(), 0, 0, 0);
   }
   ORIG_FROM_STR_MESSAGE.store(0, Ordering::Release);
}

#[test]
fn incoming_plugins_get_the_gateway_observer_but_fakenitro_alone_does_not() {
   let _env = Env::acquire();
   let fakenitro = HookCaps::OUTGOING_MESSAGE
      .union(HookCaps::EDIT_MESSAGE)
      .union(HookCaps::INCOMING_MESSAGE);
   assert!(!hooks_for(fakenitro, false).contains(HookCaps::GATEWAY));
   assert!(hooks_for(HookCaps::INCOMING_MESSAGE, true).contains(HookCaps::GATEWAY));

   // `FakeNitro` asks for the message hooks while no native plugin is on: no
   // account is needed.
   ensure_caps(fakenitro);
   assert!(!ACTIVE_ACCOUNTS.load(Ordering::Acquire));

   // A WASM incoming plugin activates `ACTIVE_ACCOUNTS` while leaving
   // `ACTIVE_GATEWAY` false when no gateway grant is active.
   crate::wasm_bridge::set_active_grants_for_tests(phencord_wasm_host::GrantSet::from_grants(&[
      phencord_sdk::types::Grant::IncomingMessage,
   ]));
   ensure_caps(fakenitro);
   assert!(ACTIVE_ACCOUNTS.load(Ordering::Acquire));
   assert!(
      !ACTIVE_GATEWAY.load(Ordering::Acquire),
      "no gateway plugin is on"
   );
   crate::wasm_bridge::set_active_grants_for_tests(phencord_wasm_host::GrantSet::EMPTY);
}

#[test]
fn observer_is_attached_at_boot_once_plugins_may_be_switched_on() {
   let _env = Env::acquire();
   let mut cfg = PhencordConfig::default();
   cfg.fake_nitro.enabled = false;
   crate::plugins::init_at_boot(&cfg);
   assert!(!ACTIVE_ACCOUNTS.load(Ordering::Acquire));
   assert!(!KEEPS_MESSAGES.load(Ordering::Acquire));

   // Stands for the function with which Discord reads a message.
   let reads_message = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
   let sigs = FakeNitroSigs {
      from_str_message_rva: Some(reads_message.as_ptr() as u64),
      ..FakeNitroSigs::default()
   };
   // SAFETY: the only address is the one of a live function.
   unsafe { super::init(0, &sigs) };
   let _reset = ForgetTargets;
   crate::plugins::init_at_boot(&cfg);
   assert_eq!(ORIG_FROM_STR_MESSAGE.load(Ordering::Acquire), 0);

   let root = std::env::temp_dir().join(format!("phencord-observer-{}", std::process::id()));
   fs::create_dir_all(root.join("plugins")).unwrap();
   fs::write(root.join("plugins/some.wasm"), b"").unwrap();
   crate::wasm_bridge::pre_scan_for_boot(&PhencordPaths::from_root(root.clone()));
   fs::remove_dir_all(&root).unwrap();
   crate::plugins::init_at_boot(&cfg);
   assert!(ACTIVE_ACCOUNTS.load(Ordering::Acquire));
   assert!(KEEPS_MESSAGES.load(Ordering::Acquire));
   assert_eq!(
      attach_caps_for(HookCaps::NONE, true, true),
      HookCaps::GATEWAY.union(HookCaps::INCOMING_MESSAGE),
      "these are the hooks it needs"
   );
   assert_ne!(
      ORIG_FROM_STR_MESSAGE.load(Ordering::Acquire),
      0,
      "messages are heard while every plugin is off"
   );
   assert!(
      !ACTIVE_GATEWAY.load(Ordering::Acquire),
      "no plugin listens yet"
   );
}

#[test]
fn reveal_all_spoilers_requests_gateway_and_incoming_without_account_scraping() {
   let _env = Env::acquire();
   assert_eq!(
      attach_caps_for(HookCaps::NONE, false, false),
      HookCaps::NONE
   );
   let spoiler_caps = attach_caps_for(HookCaps::NONE, false, true);
   assert!(spoiler_caps.contains(HookCaps::GATEWAY));
   assert!(spoiler_caps.contains(HookCaps::INCOMING_MESSAGE));

   // Enabling revealAllSpoilers standalone must not flip `ACTIVE_ACCOUNTS` or
   // `ACTIVE_GATEWAY` (only `spoiler_reveal` reads Gateway/REST payloads).
   super::set_policy_state(super::POLICY_REVEAL_ALL_SPOILERS, 200, 0);
   ensure_caps(HookCaps::NONE);
   assert!(!ACTIVE_ACCOUNTS.load(Ordering::Acquire));
   assert!(!ACTIVE_GATEWAY.load(Ordering::Acquire));
   super::set_policy_state(0, 200, 0);
}

#[test]
fn gateway_observer_keeps_only_ready_accounts_while_only_incoming_plugins_are_on() {
   let _env = Env::acquire();
   ORIG_GATEWAY_DISPATCH.store(fake_dispatch as *const () as usize, Ordering::Release);
   FORWARDED.with(|n| n.set(0));
   ACTIVE_GATEWAY.store(false, Ordering::Release);
   ACTIVE_ACCOUNTS.store(false, Ordering::Release);

   // Nothing is read while no incoming plugin is on.
   deliver(0x10, "READY", r#"{"user":{"id":"41"}}"#);
   assert!(crate::plugins::signed_in_accounts().is_empty());

   ACTIVE_ACCOUNTS.store(true, Ordering::Release);
   deliver(
      0x10,
      "MESSAGE_CREATE",
      r#"{"user":{"id":"99"},"author":{"id":"99"}}"#,
   );
   deliver(0x10, "READY_SUPPLEMENTAL", r#"{"user":{"id":"98"}}"#);
   assert!(crate::plugins::signed_in_accounts().is_empty());

   deliver(
      0x10,
      "READY",
      r#"{"v":9,"user":{"id":"42","username":"me"},"guilds":[{"id":"1","members":[{"user":{"id":"7"}}]}]}"#,
   );
   assert_eq!(crate::plugins::signed_in_accounts(), [42]);
   assert_eq!(crate::plugins::api::current_user_id(), Some(42));

   // A second account on its own connection is own too; the first `READY` stays
   // the default.
   deliver(0x20, "READY", r#"{"user":{"id":"43"}}"#);
   let mut accounts = crate::plugins::signed_in_accounts();
   accounts.sort_unstable();
   assert_eq!(accounts, [42, 43]);
   assert_eq!(crate::plugins::api::current_user_id(), Some(42));

   // Discord's own observers always run.
   assert_eq!(FORWARDED.with(Cell::get), 5);
}

#[test]
fn gateway_observer_skips_a_ready_over_16_mib() {
   let _env = Env::acquire();
   ORIG_GATEWAY_DISPATCH.store(fake_dispatch as *const () as usize, Ordering::Release);
   FORWARDED.with(|n| n.set(0));
   ACTIVE_GATEWAY.store(false, Ordering::Release);
   ACTIVE_ACCOUNTS.store(true, Ordering::Release);
   let pad = "x".repeat(16 * 1024 * 1024);
   deliver(
      0x10,
      "READY",
      &format!(r#"{{"user":{{"id":"42"}},"pad":"{pad}"}}"#),
   );
   assert!(crate::plugins::signed_in_accounts().is_empty());
   assert_eq!(
      FORWARDED.with(Cell::get),
      1,
      "Discord's own observers still run"
   );
}

#[test]
fn ready_account_reads_the_user_id_and_nothing_else() {
   assert_eq!(
      ready_account(br#"{"user":{"id":"42"},"users":[{"id":"7"}]}"#),
      Some(42)
   );
   assert_eq!(
      ready_account(br#"{"guilds":[],"user":{"id":42}}"#),
      Some(42)
   );
   assert_eq!(ready_account(br#"{"user":{"id":"0"}}"#), None);
   assert_eq!(ready_account(br#"{"users":[{"id":"7"}]}"#), None);
   assert_eq!(ready_account(br#"{"user":{"id":"42"}"#), None);
}
