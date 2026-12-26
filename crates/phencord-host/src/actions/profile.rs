//! Verified server/main user profile modal opener (`open_user_profile_modal`).

use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
))]
use super::app;
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   test,
))]
use super::workspace::decode_weak_workspace;
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
))]
use super::{
   abi::OutBuf,
   app::ResolvedActions,
   jobs,
   workspace::{
      release_weak_entity_ref,
      resolve_active_entry,
   },
};

static OPEN_USER_PROFILE: AtomicUsize = AtomicUsize::new(0);
static OPEN_USER_PROFILE_DROP: AtomicUsize = AtomicUsize::new(0);

/// `WeakEntity<Workspace>` prefix passed by reference to `open_user_profile`
/// (`+0x00 id_lo`, `+0x04 id_hi`, `+0x08 weak_ptr`, `+0x10..+0x20` the entity's
/// `TypeId`). Discord compares the type and opens nothing when it differs.
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   test,
))]
#[repr(C)]
pub(super) struct RawWeakEntity {
   id_lo:    u32,
   id_hi:    u32,
   weak_ptr: usize,
   type_id:  [u64; 2],
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
impl RawWeakEntity {
   pub(super) const fn id(&self) -> [u32; 2] {
      [self.id_lo, self.id_hi]
   }

   /// What is to be released.
   pub(super) const fn map(&self) -> usize {
      self.weak_ptr
   }

   pub(super) fn is_of_type(&self, type_id: &[u8]) -> bool {
      type_id == self.type_id.map(u64::to_le_bytes).as_flattened()
   }

   /// The same reference once more, not counted: to lend it to Discord.
   pub(super) const fn duplicate(&self) -> Self {
      Self { ..*self }
   }

   /// Copies a reference Discord lends, if it is one.
   ///
   /// # Safety
   /// `at` must be valid for reads of a `WeakEntity`.
   pub(super) unsafe fn read(at: usize) -> Option<Self> {
      // SAFETY: per the contract.
      let weak = unsafe { std::ptr::read_unaligned(at as *const Self) };
      (weak.id_lo != 0 && weak.weak_ptr >= 0x10000 && weak.weak_ptr != usize::MAX).then_some(weak)
   }

   #[cfg(test)]
   pub(super) const fn for_tests([id_lo, id_hi]: [u32; 2], type_id: [u64; 2]) -> Self {
      Self {
         id_lo,
         id_hi,
         weak_ptr: usize::MAX,
         type_id,
      }
   }
}

/// The `TypeId` behind the weak pointer in the buffer of `window_workspace`.
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   test,
))]
fn decode_type_id(data: &[u8], tagged_option: bool) -> Option<[u64; 2]> {
   let at = if tagged_option { 24 } else { 16 };
   let word = |i: usize| Some(u64::from_le_bytes(data.get(i..i + 8)?.try_into().ok()?));
   Some([word(at)?, word(at + 8)?]).filter(|id| *id != [0, 0])
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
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
   let pair = open_rva
      .zip(drop_rva)
      .filter(|&(open, drop)| open != 0 && drop != 0 && open != drop)
      .and_then(|(open, drop)| {
         let open_live = base_live.checked_add(usize::try_from(open).ok()?)?;
         let drop_live = base_live.checked_add(usize::try_from(drop).ok()?)?;
         Some((open_live, drop_live))
      });
   let (open_live, drop_live) = pair.unwrap_or((0, 0));
   OPEN_USER_PROFILE.store(open_live, Ordering::Release);
   OPEN_USER_PROFILE_DROP.store(drop_live, Ordering::Release);
}

/// Returns `true` when the verified profile-modal thunk, drop helper, and core
/// workspace/window actions addresses are all initialized on this target ABI.
pub(crate) fn has_open_profile_sigs() -> bool {
   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
   ))]
   {
      OPEN_USER_PROFILE.load(Ordering::Acquire) != 0
         && OPEN_USER_PROFILE_DROP.load(Ordering::Acquire) != 0
         && app::addrs_if_ready().is_some_and(|a| has_profile_core_addrs(&a))
   }
   #[cfg(not(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
   )))]
   {
      false
   }
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
))]
fn has_profile_core_addrs(a: &ResolvedActions) -> bool {
   a.has_update_wrapper()
      && a.platform_state.is_some()
      && a.window_workspace.is_some()
      && a.windows_slot_layout().is_some()
      && a.platform_state_layout().is_some()
}

/// The `Workspace` of the main window, to be released, and its window.
///
/// # Safety
/// Only on Discord's UI thread, inside `with_app_update`, whose arguments these
/// are.
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
))]
pub(super) unsafe fn weak_workspace(
   app_ptr: usize,
   a: &ResolvedActions,
) -> Option<(RawWeakEntity, usize)> {
   let ws_fn = a.window_workspace?;
   // SAFETY: per the contract; `ws_fn` and the layouts come from the scan.
   unsafe {
      let entry = resolve_active_entry(app_ptr, a)?;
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
         return None;
      }
      let (id_lo, id_hi, weak_ptr) =
         decode_weak_workspace(&weak_ws.data, a.window_workspace_takes_window_id)?;
      if id_lo == 0 || weak_ptr < 0x10000 || weak_ptr == usize::MAX {
         return None;
      }
      let Some(type_id) = decode_type_id(&weak_ws.data, a.window_workspace_takes_window_id) else {
         release_weak_entity_ref(weak_ptr);
         return None;
      };
      let weak = RawWeakEntity {
         id_lo,
         id_hi,
         weak_ptr,
         type_id,
      };
      Some((weak, entry.window_ptr))
   }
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
   open(user_id, guild_id, None)
}

/// Opens the small profile card of `user_id` at the mouse, or the profile modal
/// where the card is not available.
pub(crate) fn open_profile_card(user_id: u64) -> bool {
   open(user_id, None, super::profile_card::mouse())
}

fn open(user_id: u64, guild_id: Option<u64>, card_at: Option<[f32; 2]>) -> bool {
   if user_id == 0 || guild_id == Some(0) {
      return false;
   }
   #[cfg(not(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
   )))]
   {
      let _ = (user_id, guild_id, card_at);
      false
   }
   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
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
            // SAFETY: Running on Discord's UI thread inside `with_app_update`.
            // `open_fn_addr` (`0x8d103ac` macOS arm64, `0x09510177` Win64 PE,
            // `0x137d4b29` Linux ELF on `2.0.101686`) and `drop_fn_addr`
            // (`0x0ce65ec`, `0x0000ad18`, `0x0b6de4d4`) were located from
            // `view_server_profile_menu_rva` and verified against the live
            // process image.
            unsafe {
               let Some((weak, window_ptr)) = weak_workspace(app_ptr, a) else {
                  return;
               };
               let weak_ptr = weak.weak_ptr;
               if card_at.is_some_and(|at| {
                  super::profile_card::open(user_id, at, window_ptr, app_ptr, &weak)
               }) {
                  release_weak_entity_ref(weak_ptr);
                  return;
               }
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
                  window_ptr,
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
               release_weak_entity_ref(weak.weak_ptr);
            }
         });
      }))
   }
}

#[cfg(test)]
pub(crate) fn clear_for_tests() {
   OPEN_USER_PROFILE.store(0, Ordering::Release);
   OPEN_USER_PROFILE_DROP.store(0, Ordering::Release);
}

#[cfg(test)]
mod tests {
   use super::*;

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
      assert_eq!(std::mem::offset_of!(RawWeakEntity, type_id), 16);
      assert_eq!(std::mem::size_of::<RawWeakEntity>(), 32);
   }

   #[test]
   fn reads_the_type_behind_the_workspace() {
      let mut data = [0u8; 0x40];
      data[24..32].copy_from_slice(&7u64.to_le_bytes());
      data[32..40].copy_from_slice(&9u64.to_le_bytes());
      assert_eq!(decode_type_id(&data, true), Some([7, 9]));
      assert_eq!(decode_type_id(&data, false), Some([0, 7]));
      assert_eq!(decode_type_id(&[0; 0x40], true), None);
      assert_eq!(decode_type_id(&data[..30], true), None);
   }

   #[test]
   fn open_profile_rejects_zero_equal_overflow_rvas_and_missing_core_addrs() {
      let _g = super::super::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      clear_for_tests();
      for (base, open_rva, drop_rva) in [
         (0x1000usize, Some(0), Some(0x200)),
         (0x1000, Some(0x100), Some(0)),
         (0x1000, Some(0x100), Some(0x100)),
         (usize::MAX - 4, Some(0x10), Some(0x20)),
      ] {
         // SAFETY: invalid RVA tuples must normalize to `(0, 0)` and are never
         // dereferenced.
         unsafe { init(base, open_rva, drop_rva) };
         assert_eq!(OPEN_USER_PROFILE.load(Ordering::Acquire), 0);
         assert_eq!(OPEN_USER_PROFILE_DROP.load(Ordering::Acquire), 0);
         assert!(!has_open_profile_sigs());
      }
      // Valid non-zero distinct RVAs still fail closed when core actions
      // addresses are uninitialized.
      // SAFETY: sentinel addresses are never dereferenced because
      // `open_profile` gates on `app::addrs_if_ready()` and
      // `has_profile_core_addrs`.
      unsafe { init(0, Some(0x8D1_03AC), Some(0x0CE_65EC)) };
      assert!(!has_open_profile_sigs());
      assert!(!open_profile(123_456_789_012_345_678, None));
      clear_for_tests();
   }

   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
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
         type_id:  [7, 9],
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
