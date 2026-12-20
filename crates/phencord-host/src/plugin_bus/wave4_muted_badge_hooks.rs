//! Cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) lazy detours for
//! `mutedServersActivityBadge`:
//! - `guild_activity_badge_rva`: wraps Discord's `GuildActivityBadge` builder
//!   in a TLS RAII guard (`IN_GUILD_ACTIVITY_BADGE`)
//! - `guild_muted_badge_rva`: returns `0` (not muted) from
//!   `State::is_guild_muted` strictly while `IN_GUILD_ACTIVITY_BADGE` and
//!   `POLICY_MUTED_SERVERS_BADGE` are both active, leaving notifications,
//!   context menus, guild dimming, and per-channel voice mutes untouched.
//!
//! Forwarding all 4 GPR arguments verbatim on `guild_activity_badge` matches
//! AAPCS64 `(x0, x1, x2, x3) -> x0`, SysV x86-64 `(rdi, rsi, rdx, rcx) -> rax`,
//! and Win64 MSVC `(rcx, rdx, r8, r9) -> rax` regardless of whether Win64
//! lowers `Option<u64>` by indirect pointer in `r8` or scalar pair `(r8, r9)`.

use std::{
   cell::Cell,
   ffi::c_void,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
   wave3_policy::{
      POLICY_MUTED_SERVERS_BADGE,
      is_policy_enabled,
   },
};

/// Packed `GuildActivityBadge` sentinel meaning "no badge" (`0xff` priority).
pub(super) const NO_ACTIVITY_BADGE: u64 = 0xFF00_0000_0000_0000;

static ORIG_GUILD_ACTIVITY_BADGE: AtomicUsize = AtomicUsize::new(0);
static ORIG_IS_GUILD_MUTED: AtomicUsize = AtomicUsize::new(0);

thread_local! {
   static IN_GUILD_ACTIVITY_BADGE: Cell<bool> = const { Cell::new(false) };
}

struct ActivityBadgeGuard(bool);

impl ActivityBadgeGuard {
   #[inline]
   fn enter() -> Self {
      let prev = IN_GUILD_ACTIVITY_BADGE.with(|flag| flag.replace(true));
      Self(prev)
   }
}

impl Drop for ActivityBadgeGuard {
   #[inline]
   fn drop(&mut self) {
      let prev = self.0;
      IN_GUILD_ACTIVITY_BADGE.with(|flag| flag.set(prev));
   }
}

type GuildActivityBadgeFn = unsafe extern "C" fn(*const c_void, u64, u64, u64) -> u64;
type IsGuildMutedFn = unsafe extern "C" fn(*const c_void, u64) -> u8;

#[inline]
pub(super) fn is_in_guild_activity_badge() -> bool {
   IN_GUILD_ACTIVITY_BADGE.with(Cell::get)
}

#[inline]
pub(super) const fn should_suppress_guild_mute(in_activity_badge: bool, policy_on: bool) -> bool {
   in_activity_badge && policy_on
}

#[inline]
pub(super) const fn can_attach_muted_badge_pair(
   activity_rva: Option<u64>,
   muted_rva: Option<u64>,
) -> bool {
   activity_rva.is_some() && muted_rva.is_some()
}

pub(super) fn run_with_activity_badge_guard<R>(policy_on: bool, f: impl FnOnce() -> R) -> R {
   if !policy_on {
      return f();
   }
   let _guard = ActivityBadgeGuard::enter();
   f()
}

pub(super) fn eval_is_guild_muted(
   in_activity_badge: bool,
   policy_on: bool,
   orig: impl FnOnce() -> u8,
) -> u8 {
   if should_suppress_guild_mute(in_activity_badge, policy_on) {
      0
   } else {
      orig()
   }
}

/// Lazily attaches both `mutedServersActivityBadge` detours when
/// `attach_all || is_policy_enabled(POLICY_MUTED_SERVERS_BADGE)`.
///
/// Attaches `State::is_guild_muted` first so the inner detour is live before
/// `guild_activity_badge` can ever enter the TLS guard.
///
/// # Safety
/// Every `Some(rva)` in `sigs` must point to the matching validated Discord
/// Phoenix function entry in the image loaded at `base_live`.
pub(super) unsafe fn sync_muted_badge_hooks(
   base_live: usize,
   sigs: &Wave3HookSigs,
   attach_all: bool,
   outcome: &mut SyncOutcome,
   summary: &mut Wave3InstallSummary,
) {
   let muted_badge_on = attach_all || is_policy_enabled(POLICY_MUTED_SERVERS_BADGE);
   if !muted_badge_on {
      return;
   }
   if !can_attach_muted_badge_pair(sigs.guild_activity_badge_rva, sigs.guild_muted_badge_rva) {
      summary.skipped += 1;
      return;
   }
   let (Some(activity_rva), Some(muted_rva)) =
      (sigs.guild_activity_badge_rva, sigs.guild_muted_badge_rva)
   else {
      return;
   };

   // SAFETY: `is_guild_muted` (`fn(*const c_void, u64) -> u8`) and
   // `guild_activity_badge` (`fn(*const c_void, u64, u64, u64) -> u64`) have
   // verified scalar ABIs; trampolines are published before patching via
   // `InlineHook::attach_into`.
   unsafe {
      attach_if_needed(
         summary,
         true,
         base_live,
         Some(muted_rva),
         detour_is_guild_muted as *const () as usize,
         &ORIG_IS_GUILD_MUTED,
         false,
         outcome,
      );
      if ORIG_IS_GUILD_MUTED.load(Ordering::Acquire) != 0 {
         attach_if_needed(
            summary,
            true,
            base_live,
            Some(activity_rva),
            detour_guild_activity_badge as *const () as usize,
            &ORIG_GUILD_ACTIVITY_BADGE,
            false,
            outcome,
         );
      }
   }
}

unsafe extern "C" fn detour_guild_activity_badge(
   state: *const c_void,
   guild_id: u64,
   voice_ch_tag: u64,
   voice_ch_val: u64,
) -> u64 {
   let tramp = ORIG_GUILD_ACTIVITY_BADGE.load(Ordering::Acquire);
   if tramp == 0 {
      return NO_ACTIVITY_BADGE;
   }
   // SAFETY: Published by `InlineHook::attach_into` before patching.
   let orig: GuildActivityBadgeFn = unsafe { std::mem::transmute(tramp) };
   let policy_on = is_policy_enabled(POLICY_MUTED_SERVERS_BADGE);
   // SAFETY: Forwarding Discord's original 4 arguments unchanged.
   run_with_activity_badge_guard(policy_on, || unsafe {
      orig(state, guild_id, voice_ch_tag, voice_ch_val)
   })
}

unsafe extern "C" fn detour_is_guild_muted(state: *const c_void, guild_id: u64) -> u8 {
   let in_badge = is_in_guild_activity_badge();
   let policy_on = is_policy_enabled(POLICY_MUTED_SERVERS_BADGE);
   eval_is_guild_muted(in_badge, policy_on, || {
      let tramp = ORIG_IS_GUILD_MUTED.load(Ordering::Acquire);
      if tramp == 0 {
         return 0;
      }
      // SAFETY: Published by `InlineHook::attach_into` before patching.
      let orig: IsGuildMutedFn = unsafe { std::mem::transmute(tramp) };
      // SAFETY: Forwarding Discord's original arguments unchanged.
      unsafe { orig(state, guild_id) }
   })
}

#[cfg(test)]
pub(super) fn with_mock_trampolines_for_tests<R>(
   activity_tramp: GuildActivityBadgeFn,
   muted_tramp: IsGuildMutedFn,
   f: impl FnOnce(GuildActivityBadgeFn, IsGuildMutedFn) -> R,
) -> R {
   struct Restore(usize, usize);
   impl Drop for Restore {
      fn drop(&mut self) {
         ORIG_GUILD_ACTIVITY_BADGE.store(self.0, Ordering::Release);
         ORIG_IS_GUILD_MUTED.store(self.1, Ordering::Release);
      }
   }
   let _restore = Restore(
      ORIG_GUILD_ACTIVITY_BADGE.swap(activity_tramp as *const () as usize, Ordering::AcqRel),
      ORIG_IS_GUILD_MUTED.swap(muted_tramp as *const () as usize, Ordering::AcqRel),
   );
   f(detour_guild_activity_badge, detour_is_guild_muted)
}

#[cfg(test)]
pub(super) fn call_detours_with_zero_trampolines_for_tests() -> (u64, u8) {
   struct Restore(usize, usize);
   impl Drop for Restore {
      fn drop(&mut self) {
         ORIG_GUILD_ACTIVITY_BADGE.store(self.0, Ordering::Release);
         ORIG_IS_GUILD_MUTED.store(self.1, Ordering::Release);
      }
   }
   let _restore = Restore(
      ORIG_GUILD_ACTIVITY_BADGE.swap(0, Ordering::AcqRel),
      ORIG_IS_GUILD_MUTED.swap(0, Ordering::AcqRel),
   );
   // SAFETY: Trampolines are `0`, so detours return safe sentinels without
   // calling or dereferencing any pointer.
   unsafe {
      (
         detour_guild_activity_badge(std::ptr::null(), 42, 1, 99),
         detour_is_guild_muted(std::ptr::null(), 42),
      )
   }
}

#[cfg(test)]
pub(super) fn call_detour_activity_for_tests(
   detour: GuildActivityBadgeFn,
   state: usize,
   guild_id: u64,
   voice_ch_tag: u64,
   voice_ch_val: u64,
) -> u64 {
   // SAFETY: Test passes a mock `orig` trampoline that never dereferences
   // `state`.
   unsafe { detour(state as *const c_void, guild_id, voice_ch_tag, voice_ch_val) }
}

#[cfg(test)]
pub(super) fn call_detour_muted_for_tests(
   detour: IsGuildMutedFn,
   state: usize,
   guild_id: u64,
) -> u8 {
   // SAFETY: Test passes a mock `orig` trampoline that never dereferences
   // `state`.
   unsafe { detour(state as *const c_void, guild_id) }
}

#[cfg(test)]
pub(super) fn invoke_detour_is_guild_muted_for_tests(state: *const c_void, guild_id: u64) -> u8 {
   // SAFETY: Test installs a mock trampoline that never dereferences `state`.
   unsafe { detour_is_guild_muted(state, guild_id) }
}
