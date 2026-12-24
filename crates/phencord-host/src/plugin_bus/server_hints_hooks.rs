//! Lazy detours for what Discord shows only to some people, on Windows
//! `x86_64` only:
//! - `member_rows` (`forceOwnerCrown`): the row of the owner gets the byte that
//!   has Discord draw its own crown, which it leaves out in large servers.
//! - `guild_tooltip_rva` (`showHiddenThings`): the same for the line that
//!   invites are paused.
//! - `timeout_perm_gate_rva` (`showHiddenThings`): Discord's own answer to
//!   whether somebody is timed out, without the permission to know.

use std::{
   ffi::c_void,
   sync::{
      Once,
      atomic::{
         AtomicU32,
         AtomicUsize,
         Ordering,
      },
   },
   time::{
      SystemTime,
      UNIX_EPOCH,
   },
};

use phencord_sigscan::{
   MAX_MEMBER_ROWS,
   MEMBER_CROWN_OFF,
   TOOLTIP_GUILD_OFF,
   TOOLTIP_PAUSED_OFF,
   Wave3HookSigs,
};

use super::{
   retry::SyncOutcome,
   server_hints::{
      is_owner,
      is_paused,
      shows_crowns,
      tells_paused,
   },
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
   wave3_policy::{
      POLICY_SHOW_HIDDEN_TIMEOUT_PERM,
      is_policy_enabled,
   },
};

static ORIG_ROWS: [AtomicUsize; MAX_MEMBER_ROWS] = [const { AtomicUsize::new(0) }; MAX_MEMBER_ROWS];
static USER_OFFS: [AtomicU32; MAX_MEMBER_ROWS] = [const { AtomicU32::new(0) }; MAX_MEMBER_ROWS];
static ORIG_TOOLTIP: AtomicUsize = AtomicUsize::new(0);
static ORIG_GATE: AtomicUsize = AtomicUsize::new(0);
static TIMEOUT_UNTIL: AtomicUsize = AtomicUsize::new(0);
static TIMEOUT_NOW: AtomicUsize = AtomicUsize::new(0);

type RowFn = unsafe extern "C-unwind" fn(
   *mut c_void,
   *mut u8,
   *const c_void,
   *const c_void,
   *const c_void,
) -> *mut c_void;
type TooltipFn =
   unsafe extern "C-unwind" fn(*mut c_void, *mut u8, *const c_void, *const c_void) -> *mut c_void;

const ROW_DETOURS: [RowFn; MAX_MEMBER_ROWS] = [
   detour_row::<0>,
   detour_row::<1>,
   detour_row::<2>,
   detour_row::<3>,
];

/// Attaches the detours of the plugins that are on.
///
/// # Safety
/// `sigs` must be the scan of the Discord loaded at `base_live`.
#[cfg_attr(
   not(all(target_os = "windows", target_arch = "x86_64")),
   allow(unused_variables)
)]
pub(super) unsafe fn sync_server_hint_hooks(
   base_live: usize,
   sigs: &Wave3HookSigs,
   attach_all: bool,
   outcome: &mut SyncOutcome,
   summary: &mut Wave3InstallSummary,
) {
   #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
   {
      for (at, &(rva, user_off)) in sigs.member_rows.iter().take(MAX_MEMBER_ROWS).enumerate() {
         USER_OFFS[at].store(user_off, Ordering::Relaxed);
         // SAFETY: The scan saw the function copy the row from its second
         // argument. It takes five and writes to the first.
         unsafe {
            attach_if_needed(
               summary,
               attach_all || shows_crowns(),
               base_live,
               Some(rva),
               ROW_DETOURS[at] as *const () as usize,
               &ORIG_ROWS[at],
               false,
               outcome,
            );
         }
      }
      // Both questions of the gate are needed for the detour.
      let questions = sigs.timeout_until_rva.zip(sigs.timeout_now_rva);
      if let Some((until, now)) = questions {
         let live = |rva: u64| base_live.wrapping_add(rva as usize);
         TIMEOUT_UNTIL.store(live(until), Ordering::Release);
         TIMEOUT_NOW.store(live(now), Ordering::Release);
      }
      // SAFETY: The scan saw both functions read their arguments. The tooltip
      // takes four and writes to the first, the gate is described at `shim`.
      unsafe {
         attach_if_needed(
            summary,
            attach_all || tells_paused(),
            base_live,
            sigs.guild_tooltip_rva,
            detour_tooltip as *const () as usize,
            &ORIG_TOOLTIP,
            false,
            outcome,
         );
         attach_if_needed(
            summary,
            attach_all || is_policy_enabled(POLICY_SHOW_HIDDEN_TIMEOUT_PERM),
            base_live,
            sigs.timeout_perm_gate_rva.filter(|_| questions.is_some()),
            shim::phencord_timeout_gate as *const () as usize,
            &ORIG_GATE,
            false,
            outcome,
         );
      }
   }
}

/// Sets the byte for the crown if the row at `row` is of the owner of `server`.
///
/// # Safety
/// `row` must point to a live row with the id of its member at `user_off`.
unsafe fn give_crown(row: *mut u8, user_off: usize, server: Option<u64>) {
   // SAFETY: Per the contract, both are in the row.
   unsafe {
      let person = row.add(user_off).cast::<u64>().read_unaligned();
      let crown = row.add(user_off + MEMBER_CROWN_OFF as usize);
      // A `bool`, anything else is not the row this knows.
      if *crown == 0 && is_owner(server, person) {
         *crown = 1;
         static FIRST: Once = Once::new();
         FIRST.call_once(|| log::info!("forceOwnerCrown: gave the owner their crown"));
      }
   }
}

unsafe extern "C-unwind" fn detour_row<const AT: usize>(
   out: *mut c_void,
   row: *mut u8,
   a: *const c_void,
   b: *const c_void,
   c: *const c_void,
) -> *mut c_void {
   // SAFETY: Published before the function was patched.
   let orig: RowFn = unsafe { std::mem::transmute(ORIG_ROWS[AT].load(Ordering::Acquire)) };
   if shows_crowns() && !row.is_null() {
      let user_off = USER_OFFS[AT].load(Ordering::Relaxed) as usize;
      let server = crate::gpui::member_count::open_server();
      // SAFETY: Discord moves the row out of there next, so it is live and
      // nobody else's. The scan found the offset in this very function.
      unsafe { give_crown(row, user_off, server) };
   }
   // SAFETY: Discord's own arguments.
   unsafe { orig(out, row, a, b, c) }
}

unsafe extern "C-unwind" fn detour_tooltip(
   out: *mut c_void,
   data: *mut u8,
   a: *const c_void,
   b: *const c_void,
) -> *mut c_void {
   // SAFETY: Published before the function was patched.
   let orig: TooltipFn = unsafe { std::mem::transmute(ORIG_TOOLTIP.load(Ordering::Acquire)) };
   if tells_paused() && !data.is_null() {
      let now_ms = SystemTime::now()
         .duration_since(UNIX_EPOCH)
         .map_or(0, |since| since.as_millis() as u64);
      // SAFETY: Discord reads both next. They belong to the closure of the
      // tooltip, which is only used on this thread and dropped after the call.
      unsafe {
         let server = data
            .add(TOOLTIP_GUILD_OFF as usize)
            .cast::<u64>()
            .read_unaligned();
         let tells = data.add(TOOLTIP_PAUSED_OFF as usize);
         if *tells == 0 && is_paused(server, now_ms) {
            *tells = 1;
         }
      }
   }
   // SAFETY: Discord's own arguments.
   unsafe { orig(out, data, a, b) }
}

extern "C" fn shows_timeouts() -> u8 {
   u8::from(is_policy_enabled(POLICY_SHOW_HIDDEN_TIMEOUT_PERM))
}

/// The gate answers `(bool, u64)` in two registers, which no `extern "C"`
/// function does on Windows. When Discord says no, this asks the first two of
/// its questions again: until when the person is timed out, and what time it
/// is. The unwind information lets a panic of Discord pass.
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod shim {
   use super::{
      ORIG_GATE,
      TIMEOUT_NOW,
      TIMEOUT_UNTIL,
      shows_timeouts,
   };

   std::arch::global_asm!(
      ".globl phencord_timeout_gate",
      ".p2align 4",
      ".seh_proc phencord_timeout_gate",
      "phencord_timeout_gate:",
      "sub rsp, 0x48",
      ".seh_stackalloc 0x48",
      ".seh_endprologue",
      "mov qword ptr [rsp + 0x20], rcx",
      "mov qword ptr [rsp + 0x28], rdx",
      "mov qword ptr [rsp + 0x30], r8",
      "call qword ptr [rip + {orig}]",
      "test al, al",
      "jne 2f",
      "mov qword ptr [rsp + 0x38], rdx",
      "call {shows}",
      "test al, al",
      "je 3f",
      "mov rcx, qword ptr [rsp + 0x20]",
      "mov rdx, qword ptr [rsp + 0x28]",
      "mov r8, qword ptr [rsp + 0x30]",
      "call qword ptr [rip + {until}]",
      "cmp rax, 1",
      "jne 3f",
      "mov qword ptr [rsp + 0x38], rdx",
      "call qword ptr [rip + {now}]",
      "mov rdx, qword ptr [rsp + 0x38]",
      "cmp rdx, rax",
      "jbe 3f",
      "mov eax, 1",
      "jmp 2f",
      "3:",
      "xor eax, eax",
      "mov rdx, qword ptr [rsp + 0x38]",
      "2:",
      "add rsp, 0x48",
      "ret",
      ".seh_endproc",
      orig = sym ORIG_GATE,
      until = sym TIMEOUT_UNTIL,
      now = sym TIMEOUT_NOW,
      shows = sym shows_timeouts,
   );

   unsafe extern "C" {
      pub(super) fn phencord_timeout_gate();
   }
}

#[cfg(all(test, target_os = "windows", target_arch = "x86_64"))]
mod tests {
   use std::sync::PoisonError;

   use super::{
      super::server_hints::{
         TEST_LOCK,
         forget_owners,
         set_owners,
      },
      *,
   };

   #[test]
   fn only_the_owner_gets_the_crown() {
      let _lock = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      let off = 0x270;
      let crown = off + MEMBER_CROWN_OFF as usize;
      set_owners(true, [(1, Some(7))]);
      for (person, server, has) in [(7_u64, Some(1), 1), (8, Some(1), 0), (7, None, 0)] {
         let mut row = vec![0_u8; 0x2A8];
         row[off..off + 8].copy_from_slice(&person.to_ne_bytes());
         // SAFETY: The row is large enough for both.
         unsafe { give_crown(row.as_mut_ptr(), off, server) };
         assert_eq!(row[crown], has, "{person} in {server:?}");
         row[crown] = 0;
         row[off..off + 8].fill(0);
         assert!(row.iter().all(|&b| b == 0), "nothing else changed");
      }
      forget_owners();
   }

   /// What Discord's functions answer: `(bool, u64)` as the gate does.
   #[repr(C)]
   struct Answer {
      yes:   u64,
      until: u64,
   }

   std::arch::global_asm!(
      ".globl phencord_test_gate_no",
      "phencord_test_gate_no:",
      "xor eax, eax",
      "mov edx, 77",
      "ret",
      ".globl phencord_test_until",
      "phencord_test_until:",
      // The person is the time until which they are timed out, 0 for none.
      "xor eax, eax",
      "test r8, r8",
      "setne al",
      "mov rdx, r8",
      "ret",
      ".globl phencord_test_now",
      "phencord_test_now:",
      "mov eax, 1000",
      "ret",
      // Calls the shim and stores both registers.
      ".globl phencord_test_ask",
      "phencord_test_ask:",
      "push rbx",
      "sub rsp, 0x20",
      "mov rbx, rcx",
      "mov r8, rdx",
      "call phencord_timeout_gate",
      "mov qword ptr [rbx], rax",
      "mov qword ptr [rbx + 8], rdx",
      "add rsp, 0x20",
      "pop rbx",
      "ret",
   );

   unsafe extern "C" {
      fn phencord_test_gate_no();
      fn phencord_test_until();
      fn phencord_test_now();
      fn phencord_test_ask(answer: *mut Answer, person: u64);
   }

   #[test]
   fn the_gate_opens_only_for_a_timeout_that_runs() {
      let _policy = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let ask = |person: u64| {
         let mut answer = Answer { yes: 9, until: 9 };
         // SAFETY: `phencord_test_ask` writes both fields.
         unsafe { phencord_test_ask(&raw mut answer, person) };
         (answer.yes, answer.until)
      };
      ORIG_GATE.store(
         phencord_test_gate_no as *const () as usize,
         Ordering::Release,
      );
      TIMEOUT_UNTIL.store(phencord_test_until as *const () as usize, Ordering::Release);
      TIMEOUT_NOW.store(phencord_test_now as *const () as usize, Ordering::Release);
      super::super::wave3_policy::set_policy_state(0, 200, 0);
      assert_eq!(ask(2_000), (0, 77), "off");
      super::super::wave3_policy::set_policy_state(POLICY_SHOW_HIDDEN_TIMEOUT_PERM, 200, 0);
      assert_eq!(ask(2_000), (1, 2_000));
      assert_eq!(ask(1_000).0, 0, "over");
      assert_eq!(ask(0).0, 0, "never");
      super::super::wave3_policy::set_policy_state(0, 200, 0);
      ORIG_GATE.store(0, Ordering::Release);
   }
}
