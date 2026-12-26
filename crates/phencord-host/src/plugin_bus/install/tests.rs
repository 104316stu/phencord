//! Live hook of a stand-in for Discord's edit poll, which returns its result
//! indirectly.

use std::{
   ffi::c_void,
   sync::{
      Arc,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use phencord_common::health::{
   self,
   HookState,
};
use phencord_hook::memory::TrampolinePage;
use phencord_sigscan::{
   ClientActionSigs,
   PluginHookSigs,
   PresenceLoopSigs,
};

use super::{
   BUS_HEALTH_REPORTED,
   DESIRED_CAPS,
   ORIG_EDIT_MSG_POLL,
   attach_caps_for,
   attach_edit_message_poll,
   ensure_caps,
};
use crate::{
   plugin_bus::{
      ACTIVE_ACCOUNTS,
      ACTIVE_INCOMING,
      ATTACHED_CAPS,
      ORIG_AFK_DISCONNECT,
      ORIG_AFK_MOVE,
      ORIG_CALL_IDLE_POLL,
      ORIG_PRESENCE_UPDATE,
      PLUGIN_HOOK_TARGETS,
      attached_caps,
      init_plugin_hooks,
      presence_loop,
      retry::{
         clear_caps_retry,
         wait_worker_idle,
      },
      set_active_caps,
      wave3_policy::{
         POLICY_REVEAL_ALL_SPOILERS,
         reset_policy_state,
         set_policy_state,
      },
   },
   plugins::api::HookCaps,
};

/// Relocatable busy stub for `HookError::Busy` retry tests.
/// - macOS arm64: `bl +12` keeps `lr == target + 8` inside `[target, target +
///   16)` for 100% of the spin without ever branching back to `+0`, while `bl
///   +12` targets outside `[0, 16)` and stays cleanly relocatable once workers
///   exit.
/// - Other arm64: checks `[target + 0] == isb` before looping back to `+0` so a
///   patched prologue can never recurse into a detour.
/// - x86-64: spends >99.9% of each iteration at `RIP == target + 0` (`rep
///   lodsb` over 4 KiB) and verifies `[target + 0] == 0xf3` before jumping back
///   to `+0`, preventing detour recursion.
#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
pub(in crate::plugin_bus) const RELOCATABLE_BUSY_STUB: [u8; 36] = [
   0xE4, 0x03, 0x1E, 0xAA, // +0:  mov x4, x30
   0x03, 0x00, 0x00, 0x94, // +4:  bl +12 (-> +16; pins lr = target + 8 inside [0..16))
   0xFE, 0x03, 0x04, 0xAA, // +8:  mov x30, x4
   0xC0, 0x03, 0x5F, 0xD6, // +12: ret
   0x22, 0x00, 0x80, 0x52, // +16: mov w2, #1
   0x22, 0xFC, 0x9F, 0x08, // +20: stlrb w2, [x1]
   0x02, 0xFC, 0xDF, 0x08, // +24: ldarb w2, [x0]
   0xE2, 0xFF, 0xFF, 0x34, // +28: cbz w2, -4 (-> +24)
   0xC0, 0x03, 0x5F, 0xD6, // +32: ret
];

#[cfg(all(target_arch = "aarch64", not(target_os = "macos")))]
pub(in crate::plugin_bus) const RELOCATABLE_BUSY_STUB: [u8; 60] = [
   0xDF, 0x3F, 0x03, 0xD5, // +0:  isb
   0xDF, 0x3F, 0x03, 0xD5, // +4:  isb
   0xDF, 0x3F, 0x03, 0xD5, // +8:  isb
   0xDF, 0x3F, 0x03, 0xD5, // +12: isb
   0x22, 0x00, 0x80, 0x52, // +16: mov w2, #1
   0x22, 0xFC, 0x9F, 0x08, // +20: stlrb w2, [x1]
   0x02, 0xFC, 0xDF, 0x08, // +24: ldarb w2, [x0]
   0xC2, 0x00, 0x00, 0x35, // +28: cbnz w2, +24 (-> +52: ret)
   0x03, 0xFF, 0xFF, 0x10, // +32: adr x3, -32 (-> +0)
   0x63, 0x00, 0x40, 0xB9, // +36: ldr w3, [x3]
   0x84, 0x00, 0x00, 0x18, // +40: ldr w4, +16 (-> +56: isb word)
   0x7F, 0x00, 0x04, 0x6B, // +44: cmp w3, w4
   0x80, 0xFE, 0xFF, 0x54, // +48: b.eq -48 (-> +0)
   0xC0, 0x03, 0x5F, 0xD6, // +52: ret
   0xDF, 0x3F, 0x03, 0xD5, // +56: .word 0xd5033fdf (isb)
];

#[cfg(target_arch = "x86_64")]
pub(in crate::plugin_bus) const RELOCATABLE_BUSY_STUB: [u8; 44] = [
   0xF3, 0xAC, // +0..+2:   rep lodsb (4096 iters at RIP == target + 0)
   0xF3, 0x90, 0xF3, 0x90, 0xF3, 0x90, 0xF3, 0x90, // +2..+10:  pause x4
   0xF3, 0x90, 0xF3, 0x90, // +10..+14: pause x2 (stolen == 14)
   0x41, 0xC6, 0x03, 0x01, // +14..+18: mov byte ptr [r11], 1 (entered = 1)
   0x41, 0x80, 0x3A, 0x00, // +18..+22: cmp byte ptr [r10], 0 (stop == 0?)
   0x75, 0x13, // +22..+24: jne +19 (-> +43: ret)
   0x80, 0x3D, 0xE1, 0xFF, 0xFF, 0xFF,
   0xF3, // +24..+31: cmp byte ptr [rip - 31], 0xf3 (+0 intact?)
   0x75, 0x0A, // +31..+33: jne +10 (-> +43: ret; never jump into patched detour)
   0x4C, 0x89, 0xC6, // +33..+36: mov rsi, r8
   0xB9, 0x00, 0x10, 0x00, 0x00, // +36..+41: mov ecx, 4096
   0xEB, 0xD5, // +41..+43: jmp -43 (-> +0)
   0xC3, // +43..+44: ret
];

#[cfg(target_arch = "x86_64")]
static BUSY_READ_BUF: [u8; 4096] = [0u8; 4096];

#[cfg(all(target_arch = "x86_64", windows))]
const X64_CALLER_THUNK: [u8; 20] = [
   0x56, // push rsi (preserve Win64 non-volatile rsi)
   0x4C, 0x89, 0xC6, // mov rsi, r8 (buf)
   0x49, 0x89, 0xCA, // mov r10, rcx (stop)
   0x49, 0x89, 0xD3, // mov r11, rdx (entered)
   0xB9, 0x00, 0x10, 0x00, 0x00, // mov ecx, 4096
   0x41, 0xFF, 0xD1, // call r9 (RELOCATABLE_BUSY_STUB)
   0x5E, // pop rsi
   0xC3, // ret
];

#[cfg(all(target_arch = "x86_64", unix))]
const X64_CALLER_THUNK: [u8; 24] = [
   0x49, 0x89, 0xC9, // mov r9, rcx (code_addr)
   0x49, 0x89, 0xD0, // mov r8, rdx (buf)
   0x49, 0x89, 0xFA, // mov r10, rdi (stop)
   0x49, 0x89, 0xF3, // mov r11, rsi (entered)
   0x48, 0x89, 0xD6, // mov rsi, rdx (buf)
   0xB9, 0x00, 0x10, 0x00, 0x00, // mov ecx, 4096
   0x41, 0xFF, 0xD1, // call r9 (RELOCATABLE_BUSY_STUB)
   0xC3, // ret
];

pub(in crate::plugin_bus) struct BusyWorkers {
   stop:          Arc<AtomicBool>,
   handles:       Vec<thread::JoinHandle<()>>,
   #[cfg(target_arch = "x86_64")]
   _caller_thunk: TrampolinePage,
}

impl BusyWorkers {
   pub(in crate::plugin_bus) fn spawn(code_addr: usize, count: usize) -> Self {
      let stop = Arc::new(AtomicBool::new(false));
      let mut entered = Vec::with_capacity(count);
      let mut handles = Vec::with_capacity(count);
      #[cfg(target_arch = "x86_64")]
      let caller_thunk =
         TrampolinePage::from_code(&X64_CALLER_THUNK).expect("alloc x64 busy caller thunk");
      #[cfg(target_arch = "x86_64")]
      let thunk_addr = caller_thunk.as_ptr() as usize;
      for _ in 0..count {
         let stop_c = Arc::clone(&stop);
         let ent = Arc::new(AtomicBool::new(false));
         let ent_c = Arc::clone(&ent);
         entered.push(ent);
         handles.push(thread::spawn(move || {
            #[cfg(target_arch = "x86_64")]
            {
               // SAFETY: `thunk_addr` holds `X64_CALLER_THUNK` alive until
               // after `handles` are joined in `Drop`; `code_addr` holds
               // `RELOCATABLE_BUSY_STUB` on a live `TrampolinePage`, and
               // `BUSY_READ_BUF` is a 4096-byte static read buffer.
               let run: extern "C" fn(*const AtomicBool, *const AtomicBool, *const u8, usize) =
                  unsafe { std::mem::transmute(thunk_addr) };
               run(
                  Arc::as_ptr(&stop_c),
                  Arc::as_ptr(&ent_c),
                  BUSY_READ_BUF.as_ptr(),
                  code_addr,
               );
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
               // SAFETY: `code_addr` holds `RELOCATABLE_BUSY_STUB` on a live
               // `TrampolinePage`.
               let stub: extern "C" fn(*const AtomicBool, *const AtomicBool) =
                  unsafe { std::mem::transmute(code_addr) };
               stub(Arc::as_ptr(&stop_c), Arc::as_ptr(&ent_c));
            }
         }));
      }
      let deadline = Instant::now() + Duration::from_secs(2);
      while Instant::now() < deadline && !entered.iter().all(|e| e.load(Ordering::Acquire)) {
         thread::sleep(Duration::from_millis(1));
      }
      assert!(
         entered.iter().all(|e| e.load(Ordering::Acquire)),
         "busy workers did not enter stub"
      );
      Self {
         stop,
         handles,
         #[cfg(target_arch = "x86_64")]
         _caller_thunk: caller_thunk,
      }
   }
}

impl Drop for BusyWorkers {
   fn drop(&mut self) {
      self.stop.store(true, Ordering::Release);
      for h in self.handles.drain(..) {
         let _ = h.join();
      }
   }
}

/// 32 bytes, returned through the indirect-result register (`x8` on arm64, a
/// hidden first argument on x86-64), like `Poll<Result<..>>` of the edit poll.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PollOut {
   tag: u64,
   fut: u64,
   cx:  u64,
   mix: u64,
}

#[inline(never)]
extern "C" fn fake_edit_poll(fut: *mut c_void, cx: *mut c_void) -> PollOut {
   let fut = std::hint::black_box(fut as u64);
   let cx = std::hint::black_box(cx as u64);
   PollOut {
      tag: 0xFFFF_FFFE,
      fut,
      cx,
      mix: fut.rotate_left(7) ^ cx,
   }
}

#[test]
fn edit_poll_hook_keeps_the_indirect_result_register() {
   let poll: extern "C" fn(*mut c_void, *mut c_void) -> PollOut =
      std::hint::black_box(fake_edit_poll);
   let fut = 0x1111_2222_3333_4444_usize as *mut c_void;
   let cx = 0x5555_6666_7777_8888_usize as *mut c_void;
   let direct = poll(fut, cx);
   // SAFETY: `fake_edit_poll` is a live function with the edit poll ABI; the
   // hook is detached (original prologue restored) before the test returns.
   let hook = unsafe { attach_edit_message_poll(fake_edit_poll as *const () as usize) }
      .expect("attach edit poll hook");
   let hooked = poll(fut, cx);
   drop(hook);
   ORIG_EDIT_MSG_POLL.store(0, Ordering::Release);
   assert_eq!(hooked, direct);
   assert_eq!(poll(fut, cx), direct);
}

#[test]
fn companion_hooks_busy_retry_attaches_and_marks_active_only_when_complete() {
   let _theme_lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   assert!(
      wait_worker_idle(Duration::from_secs(3)),
      "prior retry worker did not settle"
   );

   // Keep target pages alive until AFTER the cleanup guard drains the retry
   // worker.
   let call_idle_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
   let afk_move_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
   let afk_disc_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
   let presence_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
   let idle_poll_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
   let note_act_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
   let publish_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");

   struct BusResetGuard;
   impl Drop for BusResetGuard {
      fn drop(&mut self) {
         clear_caps_retry();
         DESIRED_CAPS.store(0, Ordering::Release);
         *PLUGIN_HOOK_TARGETS
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
         let _ = wait_worker_idle(Duration::from_secs(3));
         ATTACHED_CAPS.store(0, Ordering::Release);
         BUS_HEALTH_REPORTED.store(false, Ordering::Release);
         ORIG_CALL_IDLE_POLL.store(0, Ordering::Release);
         ORIG_AFK_MOVE.store(0, Ordering::Release);
         ORIG_AFK_DISCONNECT.store(0, Ordering::Release);
         ORIG_PRESENCE_UPDATE.store(0, Ordering::Release);
         presence_loop::reset_for_tests();
         set_active_caps(HookCaps::NONE);
      }
   }
   let _reset = BusResetGuard;

   let sigs = PluginHookSigs {
      call_idle_poll_rva: Some(call_idle_page.as_ptr() as u64),
      presence_update_rva: Some(presence_page.as_ptr() as u64),
      client: ClientActionSigs {
         afk_move_rva: Some(afk_move_page.as_ptr() as u64),
         afk_disconnect_rva: Some(afk_disc_page.as_ptr() as u64),
         ..ClientActionSigs::default()
      },
      presence_loop: PresenceLoopSigs {
         idle_task_poll_rva:   Some(idle_poll_page.as_ptr() as u64),
         idle_threshold_ms:    Some(600_000),
         idle_threshold_off:   0x20,
         presence_publish_rva: Some(publish_page.as_ptr() as u64),
         note_activity_rva:    Some(note_act_page.as_ptr() as u64),
      },
      ..PluginHookSigs::default()
   };

   // SAFETY: Every RVA is a live `TrampolinePage` address with `base_live = 0`.
   unsafe { init_plugin_hooks(0, &sigs) };

   // Keep companion hooks (`afk_move` and `idle_task_poll`) busy while primary
   // hooks succeed.
   let afk_busy = BusyWorkers::spawn(afk_move_page.as_ptr() as usize, 6);
   let idle_busy = BusyWorkers::spawn(idle_poll_page.as_ptr() as usize, 6);

   ensure_caps(HookCaps::CALL_IDLE.union(HookCaps::PRESENCE));

   assert_ne!(
      ORIG_CALL_IDLE_POLL.load(Ordering::Acquire),
      0,
      "primary call_idle_poll hook should attach"
   );
   assert_ne!(
      ORIG_AFK_DISCONNECT.load(Ordering::Acquire),
      0,
      "uncontested afk_disconnect hook should attach"
   );
   assert_ne!(
      ORIG_PRESENCE_UPDATE.load(Ordering::Acquire),
      0,
      "primary presence_update hook should attach"
   );
   assert_ne!(
      presence_loop::orig_note_activity_for_tests(),
      0,
      "uncontested note_activity hook should attach"
   );
   assert_eq!(
      ORIG_AFK_MOVE.load(Ordering::Acquire),
      0,
      "busy companion afk_move must remain unattached while contested"
   );
   assert_eq!(
      presence_loop::orig_idle_poll_for_tests(),
      0,
      "busy companion idle_task_poll must remain unattached while contested"
   );

   let caps_while_busy = attached_caps();
   assert!(
      !caps_while_busy.contains(HookCaps::CALL_IDLE),
      "CALL_IDLE must not be marked attached while companion afk_move is Busy: {caps_while_busy:?}"
   );
   assert!(
      !caps_while_busy.contains(HookCaps::PRESENCE),
      "PRESENCE must not be marked attached while companion idle_task_poll is Busy: {caps_while_busy:?}"
   );
   assert_eq!(
      health::snapshot()
         .subsystems
         .get("plugin_bus")
         .map(|s| s.state),
      Some(HookState::Pending),
      "plugin_bus health must stay Pending while companion hooks await retry"
   );

   // Release the busy companions and let the real background
   // `phencord-hook-retry` worker retry.
   drop(afk_busy);
   drop(idle_busy);

   assert!(
      wait_worker_idle(Duration::from_secs(3)),
      "background retry worker did not complete within 3s"
   );

   assert_ne!(
      ORIG_AFK_MOVE.load(Ordering::Acquire),
      0,
      "retry worker must attach companion afk_move once uncontested"
   );
   assert_ne!(
      presence_loop::orig_idle_poll_for_tests(),
      0,
      "retry worker must attach companion idle_task_poll once uncontested"
   );
   let caps_after = attached_caps();
   assert!(
      caps_after.contains(HookCaps::CALL_IDLE) && caps_after.contains(HookCaps::PRESENCE),
      "both CALL_IDLE and PRESENCE must be marked attached once all companions succeed: {caps_after:?}"
   );
   assert_eq!(
      health::snapshot()
         .subsystems
         .get("plugin_bus")
         .map(|s| s.state),
      Some(HookState::Active),
      "plugin_bus health must transition to Active once all companion hooks attach"
   );
}

#[test]
fn reveal_all_spoilers_attaches_gateway_and_incoming_without_enabling_dispatch() {
   let _theme_lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   assert!(
      !attach_caps_for(HookCaps::CLIENT_GATES, false, false).contains(HookCaps::GATEWAY),
      "baseline CLIENT_GATES must not attach GATEWAY"
   );
   assert!(
      !attach_caps_for(HookCaps::CLIENT_GATES, false, false).contains(HookCaps::INCOMING_MESSAGE),
      "baseline CLIENT_GATES must not attach INCOMING_MESSAGE"
   );
   let spoiler_attach = attach_caps_for(HookCaps::CLIENT_GATES, false, true);
   assert!(spoiler_attach.contains(HookCaps::GATEWAY));
   assert!(spoiler_attach.contains(HookCaps::INCOMING_MESSAGE));
   assert!(spoiler_attach.contains(HookCaps::CLIENT_GATES));

   let prev_desired = DESIRED_CAPS.load(Ordering::Acquire);
   crate::plugins::reset_for_tests();
   crate::wasm_bridge::reset_for_tests();
   reset_policy_state();
   set_policy_state(POLICY_REVEAL_ALL_SPOILERS, 200, 0);

   ensure_caps(HookCaps::CLIENT_GATES);
   assert!(
      !ACTIVE_INCOMING.load(Ordering::Acquire),
      "POLICY_REVEAL_ALL_SPOILERS alone must not enable ACTIVE_INCOMING dispatch"
   );
   assert!(
      !ACTIVE_ACCOUNTS.load(Ordering::Acquire),
      "POLICY_REVEAL_ALL_SPOILERS alone must not enable ACTIVE_ACCOUNTS"
   );

   reset_policy_state();
   DESIRED_CAPS.store(prev_desired, Ordering::Release);
   set_active_caps(HookCaps::NONE);
   ACTIVE_ACCOUNTS.store(false, Ordering::Release);
}
