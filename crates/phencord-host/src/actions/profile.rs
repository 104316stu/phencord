//! Verified server/main user profile modal opener (`open_user_profile_modal`)
//! and cached active guild ID for synchronous readers (`menus::pipeline2`).

use std::sync::atomic::{
   AtomicU64,
   AtomicUsize,
   Ordering,
};

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64"),
   test,
))]
use super::app;
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64"),
))]
use super::{
   abi::OutBuf,
   app::ResolvedActions,
   jobs,
   workspace::{
      decode_weak_workspace,
      release_weak_entity_ref,
      resolve_active_entry,
   },
};

static OPEN_USER_PROFILE: AtomicUsize = AtomicUsize::new(0);
static OPEN_USER_PROFILE_DROP: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_GUILD_ID: AtomicU64 = AtomicU64::new(0);

/// `WeakEntity<Workspace>` prefix passed by reference to `open_user_profile`
/// (`+0x00 id_lo`, `+0x04 id_hi`, `+0x08 weak_ptr`, `+0x10..+0x20` zeroed
/// `TypeId` padding so the full 32-byte layout is initialized).
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64"),
   test,
))]
#[repr(C)]
struct RawWeakEntity {
   id_lo:    u32,
   id_hi:    u32,
   weak_ptr: usize,
   pad0:     u64,
   pad1:     u64,
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64"),
   test,
))]
fn encode_profile_guild_args(guild_id: Option<u64>) -> (u64, u64) {
   match guild_id {
      Some(gid) => (1, gid),
      None => (0, 0),
   }
}

/// Initializes live profile-modal addresses from `Wave3HookSigs` at bootstrap.
///
/// # Safety
/// `open_rva` and `drop_rva` must come from a verified `ScanReport` of the
/// current process image mapped at `base_live`.
pub(crate) unsafe fn init(base_live: usize, open_rva: Option<u64>, drop_rva: Option<u64>) {
   let live = |rva: Option<u64>| rva.map_or(0, |r| base_live.wrapping_add(r as usize));
   OPEN_USER_PROFILE.store(live(open_rva), Ordering::Release);
   OPEN_USER_PROFILE_DROP.store(live(drop_rva), Ordering::Release);
}

/// Returns `true` when the verified profile-modal thunk and drop helper are
/// both initialized on this target ABI.
pub(crate) fn has_open_profile_sigs() -> bool {
   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64"),
   ))]
   {
      OPEN_USER_PROFILE.load(Ordering::Acquire) != 0
         && OPEN_USER_PROFILE_DROP.load(Ordering::Acquire) != 0
   }
   #[cfg(not(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64"),
   )))]
   {
      false
   }
}

/// Records the active guild ID (`None` for DMs / home / unknown) for
/// synchronous callers such as `menus::pipeline2`.
pub(crate) fn set_active_guild_id(guild_id: Option<u64>) {
   ACTIVE_GUILD_ID.store(guild_id.unwrap_or(0), Ordering::Release);
}

/// Returns the last observed active guild ID (`None` when unset or in DMs).
pub(crate) fn active_guild_id() -> Option<u64> {
   let id = ACTIVE_GUILD_ID.load(Ordering::Acquire);
   (id != 0).then_some(id)
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64"),
))]
fn has_profile_core_addrs(a: &ResolvedActions) -> bool {
   a.has_update_wrapper()
      && a.platform_state.is_some()
      && a.window_workspace.is_some()
      && a.windows_slot_layout().is_some()
      && a.platform_state_layout().is_some()
}

/// Invokes the triple-OS `open_user_profile` thunk with the exact platform
/// indirect-return (`sret`) ABI:
/// - `x86_64` (Windows PE & Linux ELF): `sret` is explicit arg 0 (`rcx` /
///   `rdi`) and returned in `rax`; LLVM manages Win64 shadow space and stack
///   arguments.
/// - `aarch64` (macOS): `sret` is passed in `x8` and the 8 explicit arguments
///   occupy `x0..=x7`.
///
/// # Safety
/// `open_fn_addr` must be a valid `open_user_profile` thunk matching the
/// current process image, `sret` must point to a writable, properly aligned
/// buffer of at least `0x38` bytes, and all pointer arguments must satisfy
/// Discord Phoenix's UI-thread preconditions.
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "linux", target_arch = "x86_64"),
))]
#[allow(clippy::too_many_arguments)]
unsafe fn call_open_profile(
   open_fn_addr: usize,
   sret: *mut u8,
   weak: *const RawWeakEntity,
   user_id: u64,
   guild_tag: u64,
   guild_val: u64,
   ctx_guild_tag: u64,
   ctx_guild_val: u64,
   window_ptr: usize,
   app_ptr_ref: *const usize,
) {
   #[cfg(target_arch = "x86_64")]
   // SAFETY: On both Win64 (`rcx, rdx, r8, r9, [rsp+0x20..]`) and SysV x64
   // (`rdi, rsi, rdx, rcx, r8, r9, [rsp+0x08..]`), the hidden `sret` pointer
   // is the first integer parameter and is returned in `rax`.
   unsafe {
      type OpenProfileFn = unsafe extern "C" fn(
         *mut u8,
         *const RawWeakEntity,
         u64,
         u64,
         u64,
         u64,
         u64,
         usize,
         *const usize,
      ) -> *mut u8;
      let open_fn: OpenProfileFn = std::mem::transmute(open_fn_addr);
      let _ = open_fn(
         sret,
         weak,
         user_id,
         guild_tag,
         guild_val,
         ctx_guild_tag,
         ctx_guild_val,
         window_ptr,
         app_ptr_ref,
      );
   }
   #[cfg(target_arch = "aarch64")]
   // SAFETY: On AAPCS64, `sret` is passed in `x8` and the 8 explicit args
   // occupy `x0..=x7` (verified against `0x8d103ac` on `2.0.101686`).
   unsafe {
      std::arch::asm!(
         "blr {f}",
         f = in(reg) open_fn_addr,
         inout("x8") sret => _,
         inout("x0") weak => _,
         inout("x1") user_id => _,
         inout("x2") guild_tag => _,
         inout("x3") guild_val => _,
         inout("x4") ctx_guild_tag => _,
         inout("x5") ctx_guild_val => _,
         inout("x6") window_ptr => _,
         inout("x7") app_ptr_ref => _,
         clobber_abi("C"),
      );
   }
}

/// Opens the Discord Phoenix profile modal for `user_id` (`Some(guild_id)` for
/// per-server profile, `None` for main profile) via the verified host-trait
/// thunk (`0x8d103ac` macOS arm64, `0x09510177` Windows PE x64, `0x137d4b29`
/// Linux ELF x64 on `2.0.101686`). Fails closed and returns `false` when IDs
/// are zero, sigscan RVAs/core action addresses are absent, or the target ABI
/// is unsupported.
pub(crate) fn open_profile(user_id: u64, guild_id: Option<u64>) -> bool {
   if user_id == 0 || guild_id == Some(0) {
      return false;
   }
   #[cfg(not(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64"),
   )))]
   {
      let _ = (user_id, guild_id);
      false
   }
   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64"),
   ))]
   {
      let open_fn_addr = OPEN_USER_PROFILE.load(Ordering::Acquire);
      let drop_fn_addr = OPEN_USER_PROFILE_DROP.load(Ordering::Acquire);
      if open_fn_addr == 0 || drop_fn_addr == 0 {
         app::warn_once(
            super::addrs::WARN_OPEN_PROFILE,
            "actions::open_profile skipped (missing open_user_profile sigs)",
         );
         return false;
      }
      let Some(addrs) = app::addrs_if_ready() else {
         return false;
      };
      if !has_profile_core_addrs(&addrs) {
         app::warn_once(
            super::addrs::WARN_OPEN_PROFILE,
            "actions::open_profile skipped (missing workspace/window addresses)",
         );
         return false;
      }
      jobs::enqueue(Box::new(move || {
         app::with_app_update(|app_ptr, a| {
            #[cfg(test)]
            {
               let arg = match guild_id {
                  Some(gid) => format!("{user_id}:{gid}"),
                  None => format!("{user_id}:main"),
               };
               if super::tests::record_action_call("open_profile", &arg) {
                  return;
               }
            }
            let Some(ws_fn) = a.window_workspace else {
               return;
            };
            // SAFETY: Running on Discord's UI thread inside `with_app_update`.
            // `open_fn_addr` (`0x8d103ac` macOS arm64, `0x09510177` Win64 PE,
            // `0x137d4b29` Linux ELF on `2.0.101686`) and `drop_fn_addr`
            // (`0x0ce65ec`, `0x0000ad18`, `0x0b6de4d4`) were located from
            // `view_server_profile_menu_rva` and verified against the live
            // process image.
            unsafe {
               let Some(entry) = resolve_active_entry(app_ptr, a) else {
                  return;
               };
               let mut weak_ws = OutBuf::<0x40>::new();
               if a.window_workspace_takes_window_id {
                  super::abi::call_sret_3(
                     ws_fn,
                     weak_ws.as_mut_ptr(),
                     entry.win_ver as usize,
                     entry.win_idx as usize,
                     app_ptr,
                  );
               } else {
                  super::abi::call_sret_2(ws_fn, weak_ws.as_mut_ptr(), entry.entry_addr, app_ptr);
               }
               if !weak_ws.check_canary("window_workspace") {
                  return;
               }
               let Some((id_lo, id_hi, weak_ptr)) =
                  decode_weak_workspace(&weak_ws.data, a.window_workspace_takes_window_id)
               else {
                  return;
               };
               if id_lo == 0 {
                  return;
               }
               let weak = RawWeakEntity {
                  id_lo,
                  id_hi,
                  weak_ptr,
                  pad0: 0,
                  pad1: 0,
               };
               let (guild_tag, guild_val) = encode_profile_guild_args(guild_id);
               let mut sret = OutBuf::<0x40>::new();
               call_open_profile(
                  open_fn_addr,
                  sret.as_mut_ptr(),
                  &raw const weak,
                  user_id,
                  guild_tag,
                  guild_val,
                  guild_tag,
                  guild_val,
                  entry.window_ptr,
                  &raw const app_ptr,
               );
               if sret.check_canary("open_user_profile") {
                  let tag =
                     u32::from_ne_bytes([sret.data[0], sret.data[1], sret.data[2], sret.data[3]]);
                  if tag != 0 {
                     let drop_fn: unsafe extern "C" fn(*mut u8) = std::mem::transmute(drop_fn_addr);
                     drop_fn(sret.as_mut_ptr());
                  }
               }
               release_weak_entity_ref(weak_ptr);
            }
         });
      }))
   }
}

#[cfg(test)]
pub(crate) fn clear_for_tests() {
   OPEN_USER_PROFILE.store(0, Ordering::Release);
   OPEN_USER_PROFILE_DROP.store(0, Ordering::Release);
   ACTIVE_GUILD_ID.store(0, Ordering::Release);
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn active_guild_cache_maps_zero_to_none_and_round_trips_snowflake() {
      let _g = super::super::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      clear_for_tests();
      assert_eq!(active_guild_id(), None);
      set_active_guild_id(Some(0));
      assert_eq!(active_guild_id(), None);
      set_active_guild_id(Some(123_456_789_012_345_678));
      assert_eq!(active_guild_id(), Some(123_456_789_012_345_678));
      set_active_guild_id(None);
      assert_eq!(active_guild_id(), None);
   }

   #[test]
   fn open_profile_fails_closed_on_invalid_ids_and_missing_sigs() {
      let _g = super::super::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      clear_for_tests();
      assert!(!has_open_profile_sigs());
      assert!(!open_profile(0, Some(123_456_789_012_345_678)));
      assert!(!open_profile(123_456_789_012_345_678, Some(0)));
      assert!(!open_profile(123_456_789_012_345_678, None));
      assert!(!open_profile(
         123_456_789_012_345_678,
         Some(987_654_321_098_765_432)
      ));
      assert_eq!(encode_profile_guild_args(None), (0, 0));
      assert_eq!(encode_profile_guild_args(Some(42)), (1, 42));
      assert_eq!(std::mem::offset_of!(RawWeakEntity, id_lo), 0);
      assert_eq!(std::mem::offset_of!(RawWeakEntity, id_hi), 4);
      assert_eq!(std::mem::offset_of!(RawWeakEntity, weak_ptr), 8);
      assert_eq!(std::mem::size_of::<RawWeakEntity>(), 32);
   }

   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64"),
   ))]
   #[test]
   fn open_profile_fails_closed_when_drop_sig_is_missing() {
      let _g = super::super::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      clear_for_tests();
      // SAFETY: sentinel non-zero addresses are never dereferenced because
      // `open_profile` returns early while `drop_rva` is `None`.
      unsafe { init(0, Some(0x8D1_03AC), None) };
      assert!(!has_open_profile_sigs());
      assert!(!open_profile(123_456_789_012_345_678, None));
      clear_for_tests();
   }

   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64"),
   ))]
   #[test]
   fn call_open_profile_forwards_all_args_and_sret_without_shift() {
      #[cfg(target_arch = "x86_64")]
      #[allow(clippy::too_many_arguments)]
      unsafe extern "C" fn stub(
         sret: *mut u8,
         weak: *const RawWeakEntity,
         user_id: u64,
         guild_tag: u64,
         guild_val: u64,
         ctx_tag: u64,
         ctx_val: u64,
         window_ptr: usize,
         app_ptr_ref: *const usize,
      ) -> *mut u8 {
         let words = [
            1u64,
            weak as usize as u64,
            user_id,
            guild_tag ^ (guild_val << 8),
            ctx_tag ^ (ctx_val << 8),
            window_ptr as u64,
            unsafe { *app_ptr_ref as u64 },
         ];
         for (i, w) in words.into_iter().enumerate() {
            unsafe {
               sret
                  .add(i * 8)
                  .copy_from_nonoverlapping(w.to_ne_bytes().as_ptr(), 8);
            }
         }
         sret
      }
      #[cfg(target_arch = "aarch64")]
      #[repr(C)]
      struct StubSret([u64; 7]);
      #[cfg(target_arch = "aarch64")]
      #[allow(clippy::too_many_arguments)]
      unsafe extern "C" fn stub(
         weak: *const RawWeakEntity,
         user_id: u64,
         guild_tag: u64,
         guild_val: u64,
         ctx_tag: u64,
         ctx_val: u64,
         window_ptr: usize,
         app_ptr_ref: *const usize,
      ) -> StubSret {
         StubSret([
            1u64,
            weak as usize as u64,
            user_id,
            guild_tag ^ (guild_val << 8),
            ctx_tag ^ (ctx_val << 8),
            window_ptr as u64,
            unsafe { *app_ptr_ref as u64 },
         ])
      }

      let weak = RawWeakEntity {
         id_lo:    7,
         id_hi:    9,
         weak_ptr: 0x1122,
         pad0:     0,
         pad1:     0,
      };
      let app_ptr = 0xCAFE_BABE_1234_5678usize;
      let user_id = 123_456_789_012_345_678u64;
      let guild_id = 987_654_321_098_765_432u64;
      let window_ptr = 0xDEAD_BEEF_0000_0040usize;
      let mut sret = OutBuf::<0x40>::new();
      // SAFETY: `stub` matches the exact target `sret` ABI and writes `0x38`
      // bytes into `sret` (inside `OutBuf<0x40>`).
      unsafe {
         call_open_profile(
            stub as *const () as usize,
            sret.as_mut_ptr(),
            &raw const weak,
            user_id,
            1,
            guild_id,
            1,
            guild_id,
            window_ptr,
            &raw const app_ptr,
         );
      }
      assert!(sret.check_canary("open_user_profile_stub"));
      let word = |i: usize| u64::from_ne_bytes(sret.data[i * 8..(i + 1) * 8].try_into().unwrap());
      assert_eq!(word(0), 1);
      assert_eq!(word(1), &raw const weak as usize as u64);
      assert_eq!(word(2), user_id);
      assert_eq!(word(3), 1 ^ (guild_id << 8));
      assert_eq!(word(4), 1 ^ (guild_id << 8));
      assert_eq!(word(5), window_ptr as u64);
      assert_eq!(word(6), app_ptr as u64);
   }
}
