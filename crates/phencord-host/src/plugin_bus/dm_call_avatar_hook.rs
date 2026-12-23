//! Draws the avatars of a direct call as if no soundboard was muted.
//!
//! Hiding only the badge leaves the hole Discord cuts into the picture for it.
//! Both come from one field of the person, so it is empty while Discord builds
//! the avatar. Mute and deafen use other icons and stay.

use std::{
   ffi::c_void,
   ptr,
   sync::atomic::{
      AtomicU16,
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
      POLICY_HIDE_SOUNDBOARD_MUTE,
      is_policy_enabled,
   },
};

/// Discord's icon for a muted soundboard.
const ICON: &str = "SoundboardDeny";
/// `None` of the person's `Option<Icon>`.
const NO_ICON: u16 = 0xFFFF;

static ORIG: AtomicUsize = AtomicUsize::new(0);
static ICON_OFF: AtomicUsize = AtomicUsize::new(0);
static ICON_ID: AtomicU16 = AtomicU16::new(NO_ICON);

/// The person, the avatar's size, its context, a flag and the app.
type AvatarFn =
   unsafe extern "C" fn(*mut u8, usize, *mut c_void, usize, *mut c_void) -> *mut c_void;

/// Hooks the function that builds the avatars, once a plugin wants it.
///
/// # Safety
/// `sigs` must be the scan of the Discord loaded at `base_live`.
pub(super) unsafe fn sync_dm_call_avatar_hook(
   base_live: usize,
   sigs: &Wave3HookSigs,
   attach_all: bool,
   outcome: &mut SyncOutcome,
   summary: &mut Wave3InstallSummary,
) {
   if !attach_all && !is_policy_enabled(POLICY_HIDE_SOUNDBOARD_MUTE) {
      return;
   }
   let (Some(rva), Some(offset)) = (sigs.dm_call_avatar_rva, sigs.dm_call_avatar_icon_off) else {
      summary.skipped += 1;
      return;
   };
   ICON_OFF.store(offset, Ordering::Relaxed);
   // SAFETY: the scan checked that this function takes the person first and
   // reads its icon at `offset`; the detour passes all five arguments on.
   unsafe {
      attach_if_needed(
         summary,
         true,
         base_live,
         Some(rva),
         detour as *const () as usize,
         &ORIG,
         false,
         outcome,
      );
   }
}

/// The number of the icon in this Discord, looked up until it is known.
fn icon_id() -> Option<u16> {
   let known = ICON_ID.load(Ordering::Relaxed);
   if known != NO_ICON {
      return Some(known);
   }
   let id = crate::gpui::icon_id(ICON)?;
   ICON_ID.store(id, Ordering::Relaxed);
   Some(id)
}

/// Runs `build` with an empty icon if it is `hidden`, and puts it back.
///
/// # Safety
/// `icon` must be valid for reads and writes and not be used by another thread
/// during the call.
unsafe fn without_icon<R>(icon: *mut u16, hidden: u16, build: impl FnOnce() -> R) -> R {
   // SAFETY: per the contract.
   unsafe {
      if ptr::read_unaligned(icon) != hidden {
         return build();
      }
      ptr::write_unaligned(icon, NO_ICON);
      let built = build();
      ptr::write_unaligned(icon, hidden);
      built
   }
}

unsafe extern "C" fn detour(
   person: *mut u8,
   size: usize,
   context: *mut c_void,
   flag: usize,
   app: *mut c_void,
) -> *mut c_void {
   // SAFETY: published by `attach_if_needed` before the function was patched.
   let orig: AvatarFn = unsafe { std::mem::transmute(ORIG.load(Ordering::Acquire)) };
   // SAFETY: Discord's own arguments.
   let build = || unsafe { orig(person, size, context, flag, app) };
   let hidden = is_policy_enabled(POLICY_HIDE_SOUNDBOARD_MUTE)
      .then(icon_id)
      .flatten();
   let Some(hidden) = hidden.filter(|_| !person.is_null()) else {
      return build();
   };
   // SAFETY: the scan read the offset from this function; the person belongs
   // to the list the UI thread is drawing.
   unsafe {
      let icon = person.add(ICON_OFF.load(Ordering::Relaxed)).cast();
      without_icon(icon, hidden, build)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const SOUNDBOARD: u16 = 0x243;

   /// The icon Discord sees, and the one left afterwards.
   fn seen(icon: u16) -> (u16, u16) {
      let mut field = icon;
      let at = &raw mut field;
      // SAFETY: `at` points at a local only this thread uses.
      let during = unsafe { without_icon(at, SOUNDBOARD, || ptr::read(at)) };
      (during, field)
   }

   #[test]
   fn only_the_soundboard_icon_is_empty_and_only_while_building() {
      assert_eq!(seen(SOUNDBOARD), (NO_ICON, SOUNDBOARD));
      for other in [0x196, 0x15B, 0x197, NO_ICON] {
         assert_eq!(seen(other), (other, other), "{other:#x}");
      }
   }
}
