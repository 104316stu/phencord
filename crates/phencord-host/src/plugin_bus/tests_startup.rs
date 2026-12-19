//! Regression tests for startup event loss (Bug A): FakeNitro bus sync must not
//! reset other active plugins' `ACTIVE_*` flags, reversible code patches, or
//! system-badge state, nor drop `READY` events. Every test drives the real
//! `plugins::init_at_boot` and `plugins::apply_config` entry points without
//! manual `ensure_caps` mirroring.

use std::sync::{
   Arc,
   MutexGuard,
   PoisonError,
   atomic::{
      AtomicBool,
      AtomicUsize,
      Ordering,
   },
};

use phencord_common::PhencordConfig;
use phencord_hook::memory::TrampolinePage;
use phencord_sigscan::{
   CodePatch,
   PluginHookSigs,
};

use super::{
   ACTIVE_CALL_IDLE,
   ACTIVE_EDIT,
   ACTIVE_EXPERIMENTS,
   ACTIVE_GATEWAY,
   ACTIVE_INCOMING,
   ACTIVE_LOADING_QUOTES,
   ACTIVE_OUTGOING,
   ACTIVE_STREAMER_MODE,
   ACTIVE_TYPING,
   ATTACHED_CAPS,
   LOADING_QUOTE_BRANCH_PATCHED,
   ORIG_GATEWAY_DISPATCH,
   PLUGIN_HOOK_TARGETS,
   PluginHookTargets,
   TYPING_DOTS_ANIM_PATCHED,
   install::ensure_caps,
   presence::detour_gateway_dispatch,
};
use crate::{
   plugins::{
      api::HookCaps,
      fakenitro::set_hooked_at_boot_for_tests,
      notifications_state::relationship_notifier_take_notices,
   },
   system_badge::{
      last_sync_active_for_tests,
      reset_sync_active_for_tests,
      saw_sync_false_for_tests,
   },
};

const FAKENITRO_BUS_CAPS: HookCaps =
   HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::EDIT_MESSAGE.0 | HookCaps::INCOMING_MESSAGE.0);

#[cfg(target_arch = "aarch64")]
const RETURN_ZERO_PROBE: &[u8] = &[0x00, 0x00, 0x80, 0x52, 0xC0, 0x03, 0x5F, 0xD6];
#[cfg(target_arch = "aarch64")]
const RETURN_ONE_PATCH: &[u8] = &[0x20, 0x00, 0x80, 0x52, 0xC0, 0x03, 0x5F, 0xD6];
#[cfg(target_arch = "x86_64")]
const RETURN_ZERO_PROBE: &[u8] = &[0xB0, 0x00, 0xC3];
#[cfg(target_arch = "x86_64")]
const RETURN_ONE_PATCH: &[u8] = &[0xB0, 0x01, 0xC3];

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn fake_gateway_orig(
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

struct StartupEnv {
   _lock:         MutexGuard<'static, ()>,
   _global:       MutexGuard<'static, ()>,
   saved_patches: Vec<(usize, Vec<u8>)>,
   probe_pages:   Vec<TrampolinePage>,
}

impl StartupEnv {
   fn acquire() -> Self {
      let lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let global = crate::plugins::notifications_state::GLOBAL_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      set_hooked_at_boot_for_tests(false);
      crate::plugins::reset_for_tests();
      // Pin a desktop platform so platform-gated plugins
      // (`relationshipNotifier`, `noSystemBadge.discordDesktop`) stay active
      // when these tests run on Linux CI; `Drop` clears this override via
      // `plugins::reset_for_tests()`.
      crate::plugins::set_platform_for_tests(Some(crate::plugins::TargetPlatform::MACOS_ARM64));
      reset_sync_active_for_tests();
      Self {
         _lock:         lock,
         _global:       global,
         saved_patches: Vec::new(),
         probe_pages:   Vec::new(),
      }
   }

   fn install_reversible_patch_probes(&mut self) -> (usize, usize) {
      // Dedicated executable pages guarantee distinct addresses even under
      // release-mode ICF.
      let typing_page = TrampolinePage::from_code(RETURN_ZERO_PROBE).expect("alloc typing probe");
      let quote_page = TrampolinePage::from_code(RETURN_ZERO_PROBE).expect("alloc quote probe");
      let typing_addr = typing_page.as_ptr() as usize;
      let quote_addr = quote_page.as_ptr() as usize;
      assert_ne!(typing_addr, quote_addr);
      self.probe_pages.push(typing_page);
      self.probe_pages.push(quote_page);
      let typing_orig = RETURN_ZERO_PROBE.to_vec();
      let quote_orig = RETURN_ZERO_PROBE.to_vec();
      assert_ne!(typing_orig, RETURN_ONE_PATCH);
      assert_ne!(quote_orig, RETURN_ONE_PATCH);
      self.saved_patches.push((typing_addr, typing_orig.clone()));
      self.saved_patches.push((quote_addr, quote_orig.clone()));

      let sigs = PluginHookSigs {
         typing_dots_anim_patch: Some(CodePatch {
            rva:         typing_addr as u64,
            orig_bytes:  typing_orig,
            patch_bytes: RETURN_ONE_PATCH.to_vec(),
         }),
         loading_quote_branch_patch: Some(CodePatch {
            rva:         quote_addr as u64,
            orig_bytes:  quote_orig,
            patch_bytes: RETURN_ONE_PATCH.to_vec(),
         }),
         ..PluginHookSigs::default()
      };
      *PLUGIN_HOOK_TARGETS
         .lock()
         .unwrap_or_else(PoisonError::into_inner) = Some(PluginHookTargets { base_live: 0, sigs });
      (typing_addr, quote_addr)
   }
}

impl Drop for StartupEnv {
   fn drop(&mut self) {
      ORIG_GATEWAY_DISPATCH.store(0, Ordering::Release);
      for &(addr, ref orig) in &self.saved_patches {
         // SAFETY: Restoring the original probe prologue bytes recorded before
         // the test.
         let _ = unsafe { phencord_hook::patch_bytes(addr, orig) };
      }
      TYPING_DOTS_ANIM_PATCHED.store(false, Ordering::Release);
      LOADING_QUOTE_BRANCH_PATCHED.store(false, Ordering::Release);
      ATTACHED_CAPS.fetch_and(!HookCaps::TYPING_ANIMATION.0, Ordering::AcqRel);
      *PLUGIN_HOOK_TARGETS
         .lock()
         .unwrap_or_else(PoisonError::into_inner) = None;
      set_hooked_at_boot_for_tests(false);
      crate::wasm_bridge::reset_for_tests();
      let mut off = PhencordConfig::default();
      off.fake_nitro.enabled = false;
      crate::plugins::apply_config(&off);
      crate::plugins::reset_for_tests();
      reset_sync_active_for_tests();
   }
}

fn deliver_gateway(state: usize, event: &str, payload: &str) {
   // SAFETY: `ORIG_GATEWAY_DISPATCH` holds `fake_gateway_orig`; slices live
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

fn enable_wasm_gateway_and_policies() {
   use phencord_sdk::{
      types::Grant,
      types_v2_system::ClientUiPolicyPatch,
   };
   use phencord_wasm_host::GrantSet;
   crate::wasm_bridge::set_active_grants_for_tests(GrantSet::from_grants(&[
      Grant::Gateway,
      Grant::VoiceCallIdle,
      Grant::StreamerMode,
   ]));
   crate::wasm_bridge::set_typing_suppression("silentTyping", true, &[]).unwrap();
   crate::wasm_bridge::set_experiments_enabled("experiments", true).unwrap();
   crate::wasm_bridge::set_client_ui_policy(
      "noTypingAnimation",
      &ClientUiPolicyPatch::TypingAnimationDisabled(true),
   )
   .unwrap();
   crate::wasm_bridge::set_client_ui_policy(
      "loadingQuotes",
      &ClientUiPolicyPatch::LoadingQuote(Some("hello".to_owned())),
   )
   .unwrap();
   crate::wasm_bridge::set_system_badge_suppressed("noSystemBadge.discordDesktop", true).unwrap();
}

#[test]
fn fakenitro_bus_sync_keeps_other_active_flags_and_delivers_early_ready() {
   let _env = StartupEnv::acquire();
   ORIG_GATEWAY_DISPATCH.store(fake_gateway_orig as *const () as usize, Ordering::Release);

   let mut cfg = PhencordConfig::default();
   cfg.fake_nitro.enabled = true;
   enable_wasm_gateway_and_policies();
   crate::plugins::init_at_boot(&cfg);
   assert!(
      ACTIVE_GATEWAY.load(Ordering::Acquire),
      "init_at_boot did not raise ACTIVE_GATEWAY"
   );
   assert_eq!(last_sync_active_for_tests(), Some(true));
   assert!(!saw_sync_false_for_tests());

   ensure_caps(FAKENITRO_BUS_CAPS);

   assert!(ACTIVE_GATEWAY.load(Ordering::Acquire));
   assert!(ACTIVE_TYPING.load(Ordering::Acquire));
   assert!(ACTIVE_CALL_IDLE.load(Ordering::Acquire));
   assert!(ACTIVE_EXPERIMENTS.load(Ordering::Acquire));
   assert!(ACTIVE_LOADING_QUOTES.load(Ordering::Acquire));
   assert!(ACTIVE_STREAMER_MODE.load(Ordering::Acquire));
   assert!(ACTIVE_OUTGOING.load(Ordering::Acquire));
   assert!(ACTIVE_EDIT.load(Ordering::Acquire));
   assert!(ACTIVE_INCOMING.load(Ordering::Acquire));
   assert_eq!(last_sync_active_for_tests(), Some(true));
   assert!(
      !saw_sync_false_for_tests(),
      "FakeNitro partial ensure_caps passed false to system_badge::sync_active"
   );

   // A `READY` arriving inside the startup window must still record the
   // signed-in account.
   let ready = serde_json::json!({
       "user": { "id": "42" },
       "users": [],
       "guilds": [],
       "relationships": [],
       "presences": []
   })
   .to_string();
   deliver_gateway(0x10, "READY", &ready);

   assert_eq!(crate::plugins::api::current_user_id(), Some(42));
   assert_eq!(crate::plugins::signed_in_accounts(), [42]);
   assert!(relationship_notifier_take_notices().is_empty());
}

#[test]
fn fakenitro_bus_sync_does_not_restore_reversible_patches_and_apply_config_toggles_them() {
   let mut env = StartupEnv::acquire();
   let (typing_addr, quote_addr) = env.install_reversible_patch_probes();

   let mut cfg = PhencordConfig::default();
   cfg.fake_nitro.enabled = true;
   enable_wasm_gateway_and_policies();
   crate::plugins::init_at_boot(&cfg);

   // SAFETY: Both addresses point to live executable probe pages held by `env`
   // for this test.
   let typing_fn: extern "C" fn() -> u8 = unsafe { std::mem::transmute(typing_addr) };
   // SAFETY: Same as above.
   let quote_fn: extern "C" fn() -> u8 = unsafe { std::mem::transmute(quote_addr) };
   assert_eq!(typing_fn(), 1);
   assert_eq!(quote_fn(), 1);
   assert!(TYPING_DOTS_ANIM_PATCHED.load(Ordering::Acquire));
   assert!(LOADING_QUOTE_BRANCH_PATCHED.load(Ordering::Acquire));
   assert!(HookCaps(ATTACHED_CAPS.load(Ordering::Acquire)).contains(HookCaps::TYPING_ANIMATION));

   ensure_caps(FAKENITRO_BUS_CAPS);
   assert_eq!(typing_fn(), 1);
   assert_eq!(quote_fn(), 1);
   assert!(TYPING_DOTS_ANIM_PATCHED.load(Ordering::Acquire));
   assert!(LOADING_QUOTE_BRANCH_PATCHED.load(Ordering::Acquire));
   assert!(HookCaps(ATTACHED_CAPS.load(Ordering::Acquire)).contains(HookCaps::TYPING_ANIMATION));

   // Revoking both WASM policies and calling `apply_config` restores both
   // patches while keeping `ACTIVE_GATEWAY` active.
   crate::wasm_bridge::revoke_plugin_v2_resources("noTypingAnimation");
   crate::wasm_bridge::revoke_plugin_v2_resources("loadingQuotes");
   crate::plugins::apply_config(&cfg);

   assert_eq!(typing_fn(), 0);
   assert_eq!(quote_fn(), 0);
   assert!(!TYPING_DOTS_ANIM_PATCHED.load(Ordering::Acquire));
   assert!(!LOADING_QUOTE_BRANCH_PATCHED.load(Ordering::Acquire));
   assert!(!ACTIVE_LOADING_QUOTES.load(Ordering::Acquire));
   assert!(ACTIVE_GATEWAY.load(Ordering::Acquire));

   // Re-enabling both WASM policies and calling `apply_config` re-applies both
   // patches.
   crate::wasm_bridge::set_client_ui_policy(
      "noTypingAnimation",
      &phencord_sdk::types_v2_system::ClientUiPolicyPatch::TypingAnimationDisabled(true),
   )
   .unwrap();
   crate::wasm_bridge::set_client_ui_policy(
      "loadingQuotes",
      &phencord_sdk::types_v2_system::ClientUiPolicyPatch::LoadingQuote(Some("hello".to_owned())),
   )
   .unwrap();
   crate::plugins::apply_config(&cfg);

   assert_eq!(typing_fn(), 1);
   assert_eq!(quote_fn(), 1);
   assert!(TYPING_DOTS_ANIM_PATCHED.load(Ordering::Acquire));
   assert!(LOADING_QUOTE_BRANCH_PATCHED.load(Ordering::Acquire));
   assert!(ACTIVE_LOADING_QUOTES.load(Ordering::Acquire));
}

#[test]
fn disabling_one_plugin_via_apply_config_clears_only_its_active_flag() {
   let _env = StartupEnv::acquire();

   let mut cfg = PhencordConfig::default();
   cfg.fake_nitro.enabled = false;
   crate::wasm_bridge::set_active_grants_for_tests(phencord_wasm_host::GrantSet::from_grants(&[
      phencord_sdk::types::Grant::Gateway,
   ]));
   crate::wasm_bridge::set_typing_suppression("silentTyping", true, &[]).unwrap();
   crate::wasm_bridge::set_system_badge_suppressed("noSystemBadge.discordDesktop", true).unwrap();
   crate::plugins::init_at_boot(&cfg);

   assert!(ACTIVE_GATEWAY.load(Ordering::Acquire));
   assert!(ACTIVE_TYPING.load(Ordering::Acquire));
   assert_eq!(last_sync_active_for_tests(), Some(true));

   crate::wasm_bridge::revoke_plugin_v2_resources("silentTyping");
   crate::wasm_bridge::revoke_plugin_v2_resources("noSystemBadge.discordDesktop");
   crate::plugins::apply_config(&cfg);

   assert!(ACTIVE_GATEWAY.load(Ordering::Acquire));
   assert!(!ACTIVE_TYPING.load(Ordering::Acquire));
   assert_eq!(last_sync_active_for_tests(), Some(false));
}

#[test]
fn fakenitro_apply_config_toggles_message_bus_caps_while_preserving_other_plugins() {
   let _env = StartupEnv::acquire();
   set_hooked_at_boot_for_tests(true);

   let mut cfg = PhencordConfig::default();
   cfg.fake_nitro.enabled = true;
   crate::wasm_bridge::set_active_grants_for_tests(phencord_wasm_host::GrantSet::from_grants(&[
      phencord_sdk::types::Grant::IncomingMessage,
      phencord_sdk::types::Grant::Gateway,
   ]));
   crate::plugins::init_at_boot(&cfg);

   crate::plugins::apply_config(&cfg);
   assert!(ACTIVE_OUTGOING.load(Ordering::Acquire));
   assert!(ACTIVE_EDIT.load(Ordering::Acquire));
   assert!(ACTIVE_INCOMING.load(Ordering::Acquire));
   assert!(ACTIVE_GATEWAY.load(Ordering::Acquire));

   cfg.fake_nitro.enabled = false;
   crate::plugins::apply_config(&cfg);
   assert!(!ACTIVE_OUTGOING.load(Ordering::Acquire));
   assert!(!ACTIVE_EDIT.load(Ordering::Acquire));
   assert!(ACTIVE_INCOMING.load(Ordering::Acquire));
   assert!(ACTIVE_GATEWAY.load(Ordering::Acquire));

   cfg.fake_nitro.enabled = true;
   crate::plugins::apply_config(&cfg);
   assert!(ACTIVE_OUTGOING.load(Ordering::Acquire));
   assert!(ACTIVE_EDIT.load(Ordering::Acquire));
   assert!(ACTIVE_INCOMING.load(Ordering::Acquire));
   assert!(ACTIVE_GATEWAY.load(Ordering::Acquire));
}

#[test]
fn real_config_changes_never_expose_active_gateway_gap() {
   let _env = StartupEnv::acquire();
   let mut cfg = PhencordConfig::default();
   cfg.fake_nitro.enabled = false;
   enable_wasm_gateway_and_policies();
   crate::plugins::init_at_boot(&cfg);
   assert!(ACTIVE_GATEWAY.load(Ordering::Acquire));

   let stop = Arc::new(AtomicBool::new(false));
   let reader_ready = Arc::new(AtomicBool::new(false));
   let gaps = Arc::new(AtomicUsize::new(0));
   let stop_r = Arc::clone(&stop);
   let ready_r = Arc::clone(&reader_ready);
   let gaps_r = Arc::clone(&gaps);

   let reader = std::thread::spawn(move || {
      ready_r.store(true, Ordering::Release);
      while !stop_r.load(Ordering::Acquire) {
         if !ACTIVE_GATEWAY.load(Ordering::Acquire)
            || !crate::plugins::has_active_cap(HookCaps::GATEWAY)
         {
            gaps_r.fetch_add(1, Ordering::Relaxed);
         }
         std::hint::spin_loop();
      }
   });
   while !reader_ready.load(Ordering::Acquire) {
      std::thread::yield_now();
   }

   for round in 0..200 {
      let toggle = round % 2 == 0;
      crate::wasm_bridge::set_typing_suppression("silentTyping", toggle, &[]).unwrap();
      cfg.fake_nitro.enabled = !toggle;
      crate::plugins::apply_config(&cfg);
      ensure_caps(FAKENITRO_BUS_CAPS);
   }
   for _ in 0..25_000 {
      ensure_caps(FAKENITRO_BUS_CAPS);
   }

   stop.store(true, Ordering::Release);
   reader.join().expect("reader thread");
   assert_eq!(
      gaps.load(Ordering::Relaxed),
      0,
      "an already-active gateway plugin was observed as inactive during config updates"
   );
}
