//! Detours on the two questions Discord asks before it keeps a video in a small
//! floating player (`pictureInPicture`). Discord ships this player and keeps it
//! closed behind an experiment.
//!
//! The first answer is the one the drawing code uses, so both open together or
//! not at all. With only the other one the video would leave the chat and its
//! card would be thrown away.
//!
//! A third question decides whether the settings show the switch "Sticky media
//! playback". It stays closed, the switch would stand there off and do nothing
//! while the plugin keeps the player on.

use std::{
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
      POLICY_PICTURE_IN_PICTURE,
      is_policy_enabled,
   },
};

/// Byte 5 of the answer for the drawing code: `1` on, `2` no player.
const STATE_MASK: u64 = 0xFF << 40;
const STATE_ON: u64 = 1 << 40;
const NO_PLAYER: u64 = 2 << 40;

static ORIG_DRAWING: AtomicUsize = AtomicUsize::new(0);
static ORIG_FLOATING: AtomicUsize = AtomicUsize::new(0);
static SAVED_VALUES_FN: AtomicUsize = AtomicUsize::new(0);

type ValuesFn = unsafe extern "C" fn(*const c_void) -> u64;
type BoolFn = unsafe extern "C" fn(*const c_void) -> u8;

/// Attaches the detours while `pictureInPicture` is on.
///
/// # Safety
/// Every `Some(rva)` in `sigs` must point to the matching validated function of
/// the image loaded at `base_live`.
pub(super) unsafe fn install_media_pip_hooks(
   summary: &mut Wave3InstallSummary,
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
   only_active: bool,
) {
   let (Some(saved_values), true) = (sigs.media_pip_settings_rva, sigs.has_media_pip()) else {
      return;
   };
   SAVED_VALUES_FN.store(
      base_live.wrapping_add(saved_values as usize),
      Ordering::Release,
   );
   let on = !only_active || is_policy_enabled(POLICY_PICTURE_IN_PICTURE);
   for (rva, detour, slot) in [
      (
         sigs.media_pip_gate_1_rva,
         detour_drawing as *const () as usize,
         &ORIG_DRAWING,
      ),
      (
         sigs.media_pip_gate_2_rva,
         detour_floating as *const () as usize,
         &ORIG_FLOATING,
      ),
   ] {
      // SAFETY: Each target takes the session and answers in one register, as
      // its detour does.
      unsafe { attach_if_needed(summary, on, base_live, rva, detour, slot, false, outcome) };
   }
}

/// Discord's function for the saved size and corner while the player is open,
/// for which both detours must be in place.
fn saved_values() -> Option<ValuesFn> {
   let saved_values = SAVED_VALUES_FN.load(Ordering::Acquire);
   let is_open = is_policy_enabled(POLICY_PICTURE_IN_PICTURE)
      && saved_values != 0
      && ORIG_DRAWING.load(Ordering::Acquire) != 0
      && ORIG_FLOATING.load(Ordering::Acquire) != 0;
   // SAFETY: Found next to the two questions, it takes the session like them.
   is_open.then(|| unsafe { std::mem::transmute::<usize, ValuesFn>(saved_values) })
}

/// Size, corner and state of the player. Without the experiment Discord says
/// "no player" here without a look at the saved size and corner.
unsafe extern "C" fn detour_drawing(session: *const c_void) -> u64 {
   if let Some(saved_values) = saved_values() {
      // SAFETY: It gets the session this one was called with.
      return unsafe { saved_values(session) } & !STATE_MASK | STATE_ON;
   }
   let tramp = ORIG_DRAWING.load(Ordering::Acquire);
   if tramp == 0 {
      return NO_PLAYER;
   }
   // SAFETY: Published by `attach_into` for `media_pip_gate_1`.
   let orig: ValuesFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original argument unchanged.
   unsafe { orig(session) }
}

unsafe extern "C" fn detour_floating(session: *const c_void) -> u8 {
   if saved_values().is_some() {
      return 1;
   }
   let tramp = ORIG_FLOATING.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `media_pip_gate_2`.
   let orig: BoolFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original argument unchanged.
   unsafe { orig(session) }
}

#[cfg(test)]
mod tests {
   use std::sync::PoisonError;

   use super::{
      super::wave3_policy::{
         reset_policy_state,
         set_policy_state,
      },
      *,
   };

   /// Size 0.25 in corner 3, switched off by the user.
   const SAVED: u64 = 0x0000_0003_3E80_0000;

   unsafe extern "C" fn saved(session: *const c_void) -> u64 {
      assert_eq!(session as usize, 0x77);
      SAVED
   }

   unsafe extern "C" fn closed(session: *const c_void) -> u64 {
      assert_eq!(session as usize, 0x77);
      NO_PLAYER
   }

   unsafe extern "C" fn no(session: *const c_void) -> u8 {
      assert_eq!(session as usize, 0x77);
      0
   }

   struct Reset;

   impl Drop for Reset {
      fn drop(&mut self) {
         for slot in [&ORIG_DRAWING, &ORIG_FLOATING, &SAVED_VALUES_FN] {
            slot.store(0, Ordering::Release);
         }
         reset_policy_state();
      }
   }

   #[test]
   fn the_player_is_open_everywhere_only_while_the_plugin_is_on() {
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let _reset = Reset;
      reset_policy_state();
      ORIG_DRAWING.store(closed as *const () as usize, Ordering::Release);
      ORIG_FLOATING.store(no as *const () as usize, Ordering::Release);
      SAVED_VALUES_FN.store(saved as *const () as usize, Ordering::Release);
      let answers = || {
         let session = 0x77 as *const c_void;
         // SAFETY: The slots hold the functions above, they only look at the
         // number they get.
         unsafe { (detour_drawing(session), detour_floating(session)) }
      };

      assert_eq!(answers(), (NO_PLAYER, 0));
      set_policy_state(POLICY_PICTURE_IN_PICTURE, 200, 0);
      // The saved size and corner stay, only the state changes.
      assert_eq!(answers(), (SAVED | STATE_ON, 1));
      for half in [&ORIG_DRAWING, &ORIG_FLOATING] {
         let attached = half.swap(0, Ordering::AcqRel);
         assert_eq!(answers(), (NO_PLAYER, 0), "only one of them is attached");
         half.store(attached, Ordering::Release);
      }
      assert_eq!(answers(), (SAVED | STATE_ON, 1));
      reset_policy_state();
      assert_eq!(answers(), (NO_PLAYER, 0));
   }

   #[test]
   fn a_build_without_the_first_question_gets_none_of_the_detours() {
      let sigs = Wave3HookSigs {
         media_pip_gate_2_rva: Some(1),
         media_pip_settings_rva: Some(1),
         ..Wave3HookSigs::default()
      };
      let mut summary = Wave3InstallSummary::default();
      let mut outcome = SyncOutcome::default();
      // SAFETY: Nothing may be attached with these addresses, which the test
      // checks.
      unsafe { install_media_pip_hooks(&mut summary, 0, &sigs, &mut outcome, false) };
      assert_eq!(summary, Wave3InstallSummary::default());
   }
}
