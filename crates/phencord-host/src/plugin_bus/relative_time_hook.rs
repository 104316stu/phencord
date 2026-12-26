//! Detours on the two functions behind texts like "8 years ago"
//! (`dontRoundMyTimestamps`). Discord rounds to the nearest, here every time
//! is rounded down, so 7.6 years stay "7 years ago" until the eighth is over.
//!
//! The second function says when the text changes next. Discord walks from now
//! to a date in the future in its steps, and wakes up by it, so it has to agree
//! with the first one. Both are attached or none.

use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
   wave3_policy::{
      POLICY_FLOOR_RELATIVE_TIME,
      is_policy_enabled,
   },
};

/// Seconds in a second, minute, hour, day, month and year, the numbers of
/// Discord's own table.
const UNITS: [u64; 6] = [1, 60, 3_600, 86_400, 2_629_746, 31_556_952];

static ORIG_RELATIVE_TIME: AtomicUsize = AtomicUsize::new(0);
static ORIG_RELATIVE_TIME_NEXT: AtomicUsize = AtomicUsize::new(0);

/// What Discord puts into words. `is_many == 0` means "a few seconds", "a
/// minute", "a year", then `count` is not read.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RelativeTime {
   unit:    u64,
   is_many: u64,
   count:   f64,
}

type RelativeTimeFn = unsafe extern "C" fn(*mut RelativeTime, f64, u32) -> *mut RelativeTime;
type RelativeTimeNextFn = unsafe extern "C" fn(u64, u32) -> u64;

/// Attaches the detours while `dontRoundMyTimestamps` is on.
///
/// # Safety
/// Both addresses of `sigs`, when present, must be the validated functions of
/// the image loaded at `base_live`.
pub(super) unsafe fn install_relative_time_hooks(
   summary: &mut Wave3InstallSummary,
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
   only_active: bool,
) {
   if !sigs.has_relative_time() {
      return;
   }
   let on = !only_active || is_policy_enabled(POLICY_FLOOR_RELATIVE_TIME);
   // SAFETY: Both functions were found together, the detours take their
   // arguments. The count follows only once its next change is in place.
   unsafe {
      attach_if_needed(
         summary,
         on,
         base_live,
         sigs.relative_time_next_rva,
         detour_relative_time_next as *const () as usize,
         &ORIG_RELATIVE_TIME_NEXT,
         false,
         outcome,
      );
      attach_if_needed(
         summary,
         on && ORIG_RELATIVE_TIME_NEXT.load(Ordering::Acquire) != 0,
         base_live,
         sigs.relative_time_rva,
         detour_relative_time as *const () as usize,
         &ORIG_RELATIVE_TIME,
         true,
         outcome,
      );
   }
}

/// Both detours must be in place, one of them alone would make Discord walk in
/// steps of a second.
fn rounds_down() -> bool {
   is_policy_enabled(POLICY_FLOOR_RELATIVE_TIME)
      && ORIG_RELATIVE_TIME.load(Ordering::Acquire) != 0
      && ORIG_RELATIVE_TIME_NEXT.load(Ordering::Acquire) != 0
}

/// The largest unit that is over at least once.
fn unit_of(seconds: u64) -> usize {
   UNITS
      .iter()
      .rposition(|&unit| seconds >= unit)
      .unwrap_or_default()
}

/// `precise` counts single seconds, else they are "a few seconds".
fn floor_time(seconds: u64, precise: bool) -> RelativeTime {
   let unit = unit_of(seconds);
   let count = seconds / UNITS[unit];
   let is_many = if unit == 0 { precise } else { count > 1 };
   RelativeTime {
      unit:    unit as u64,
      is_many: u64::from(is_many),
      count:   count as f64,
   }
}

/// The second at which [`floor_time`] gives something else.
fn next_change(seconds: u64, precise: bool) -> u64 {
   let unit = unit_of(seconds);
   let larger = UNITS.get(unit + 1).copied().unwrap_or(u64::MAX);
   if unit == 0 && !precise {
      return larger;
   }
   (seconds / UNITS[unit] + 1)
      .saturating_mul(UNITS[unit])
      .min(larger)
}

unsafe extern "C" fn detour_relative_time(
   out: *mut RelativeTime,
   seconds: f64,
   precise: u32,
) -> *mut RelativeTime {
   let tramp = ORIG_RELATIVE_TIME.load(Ordering::Acquire);
   if tramp == 0 {
      return out;
   }
   if !out.is_null() && rounds_down() {
      // A float turns into the nearest whole number below, and into 0 when it
      // is negative or not a number.
      let time = floor_time(seconds as u64, precise & 0xFF != 0);
      // SAFETY: `out` is the caller's place for the three words.
      unsafe { out.write(time) };
      return out;
   }
   // SAFETY: Published by `attach_sret_into` for this function.
   let orig: RelativeTimeFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(out, seconds, precise) }
}

unsafe extern "C" fn detour_relative_time_next(seconds: u64, precise: u32) -> u64 {
   if rounds_down() {
      return next_change(seconds, precise & 0xFF != 0);
   }
   let tramp = ORIG_RELATIVE_TIME_NEXT.load(Ordering::Acquire);
   if tramp == 0 {
      return seconds.saturating_add(1);
   }
   // SAFETY: Published by `attach_into` for this function.
   let orig: RelativeTimeNextFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(seconds, precise) }
}

#[cfg(test)]
#[path = "relative_time_hook_tests.rs"]
mod tests;
