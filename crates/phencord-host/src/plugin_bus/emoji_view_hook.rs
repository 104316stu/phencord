//! `sret` detour on the constructor of the emoji picker that opens since
//! Discord `2.0.102043` (`superReactionTweaks`). A picker opened to add a
//! reaction gets its "Super Reactions" switch turned on before it is on screen.
//! The picker of older builds stays with `composer_hooks`.

use std::{
   ffi::c_void,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   composer_hooks::effective_super_reaction_config,
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
};

/// The picker was opened to add a reaction.
const INTENTION_REACTION: u8 = 0;

static ORIG_EMOJI_VIEW_NEW: AtomicUsize = AtomicUsize::new(0);
static INTENTION_OFF: AtomicUsize = AtomicUsize::new(0);
static BURST_OFF: AtomicUsize = AtomicUsize::new(0);
static SENDS_BURST_FN: AtomicUsize = AtomicUsize::new(0);

type EmojiViewNewFn = unsafe extern "C" fn(
   *mut u8,
   *const c_void,
   *const c_void,
   *const c_void,
   *mut c_void,
) -> *mut u8;
type SendsBurstFn = unsafe extern "C" fn(*const u8) -> u8;

/// Attaches the detour while "Super React By Default" is on.
///
/// # Safety
/// Every `Some(rva)` in `sigs` must point to the matching validated function of
/// the image loaded at `base_live`.
pub(super) unsafe fn install_emoji_view_hook(
   summary: &mut Wave3InstallSummary,
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
   only_active: bool,
) {
   let in_picker = |off: &usize| sigs.emoji_view_struct_len.is_some_and(|len| *off < len);
   if let (Some(intention), Some(burst), Some(sends_burst)) = (
      sigs.emoji_view_intention_off.filter(in_picker),
      sigs.emoji_view_burst_off.filter(in_picker),
      sigs.emoji_view_sends_burst_rva,
   ) {
      INTENTION_OFF.store(intention, Ordering::Release);
      BURST_OFF.store(burst, Ordering::Release);
      SENDS_BURST_FN.store(
         base_live.wrapping_add(sends_burst as usize),
         Ordering::Release,
      );
      // SAFETY: `emoji_view_new_rva` is the verified constructor, both bytes
      // lie inside the picker.
      unsafe {
         attach_if_needed(
            summary,
            !only_active || super_react_by_default(),
            base_live,
            sigs.emoji_view_new_rva,
            detour_emoji_view_new as *const () as usize,
            &ORIG_EMOJI_VIEW_NEW,
            true,
            outcome,
         );
      }
   }
}

fn super_react_by_default() -> bool {
   let cfg = effective_super_reaction_config();
   cfg.enabled && cfg.super_react_by_default
}

unsafe extern "C" fn detour_emoji_view_new(
   out: *mut u8,
   ctx: *const c_void,
   config: *const c_void,
   on_pick: *const c_void,
   cx: *mut c_void,
) -> *mut u8 {
   let tramp = ORIG_EMOJI_VIEW_NEW.load(Ordering::Acquire);
   if tramp == 0 {
      return out;
   }
   // SAFETY: Published by `attach_sret_into` for the emoji picker constructor.
   let orig: EmojiViewNewFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   let ret = unsafe { orig(out, ctx, config, on_pick, cx) };
   let intention_off = INTENTION_OFF.load(Ordering::Acquire);
   let burst_off = BURST_OFF.load(Ordering::Acquire);
   let sends_burst = SENDS_BURST_FN.load(Ordering::Acquire);
   if out.is_null()
      || intention_off == 0
      || burst_off == 0
      || sends_burst == 0
      || !super_react_by_default()
   {
      return ret;
   }
   // SAFETY: Discord's own check of a finished picker, see
   // `emoji_view_sends_burst_rva`.
   let sends_burst: SendsBurstFn = unsafe { std::mem::transmute(sends_burst) };
   // SAFETY: `orig` just built the picker at `out`, both bytes are its own, and
   // nothing else holds it yet.
   unsafe {
      let burst = out.add(burst_off);
      if out.add(intention_off).read() == INTENTION_REACTION && burst.read() == 0 {
         burst.write(1);
         // Without Nitro the switch only brings up an offer to buy it.
         if sends_burst(out) & 1 == 0 {
            burst.write(0);
         }
      }
   }
   ret
}

#[cfg(test)]
#[path = "emoji_view_hook_tests.rs"]
mod tests;
