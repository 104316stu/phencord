//! Tests of the emoji picker detour.

use std::sync::PoisonError;

use phencord_sdk::{
   SuperReactionConfig,
   types_v2_system::ClientUiPolicyPatch,
};

use super::*;

const LEN: usize = 0x40;
const INTENTION: usize = 0x10;
const BURST: usize = 0x3A;
/// The picker keeps here whether its account has Nitro.
const NITRO: usize = 0x20;

/// Builds what its config shows.
unsafe extern "C" fn build(
   out: *mut u8,
   _ctx: *const c_void,
   config: *const c_void,
   _on_pick: *const c_void,
   _cx: *mut c_void,
) -> *mut u8 {
   // SAFETY: The tests give `LEN` bytes on both sides.
   unsafe { out.copy_from_nonoverlapping(config.cast(), LEN) };
   out
}

unsafe extern "C" fn sends_burst(picker: *const u8) -> u8 {
   // SAFETY: The detour passes the picker it just built.
   unsafe { picker.add(BURST).read() & picker.add(NITRO).read() }
}

struct Reset;

impl Drop for Reset {
   fn drop(&mut self) {
      for slot in [
         &ORIG_EMOJI_VIEW_NEW,
         &INTENTION_OFF,
         &BURST_OFF,
         &SENDS_BURST_FN,
      ] {
         slot.store(0, Ordering::Release);
      }
      crate::wasm_bridge::revoke_plugin_v2_resources("superReactionTweaks");
   }
}

fn burst_of(intention: u8, nitro: u8) -> u8 {
   let mut fresh = [0x55u8; LEN];
   (fresh[INTENTION], fresh[BURST], fresh[NITRO]) = (intention, 0, nitro);
   let mut out = [0u8; LEN];
   let null = std::ptr::null();
   // SAFETY: Both buffers hold `LEN` bytes.
   let ret = unsafe {
      detour_emoji_view_new(
         out.as_mut_ptr(),
         null,
         fresh.as_ptr().cast(),
         null,
         null.cast_mut(),
      )
   };
   assert_eq!(ret, out.as_mut_ptr());
   let burst = out[BURST];
   out[BURST] = 0;
   assert_eq!(out, fresh, "nothing but the switch changes");
   burst
}

fn super_reactions(by_default: Option<bool>) {
   let policy = by_default.map(|on| {
      SuperReactionConfig {
         disable_super_reaction_by_default: !on,
         unlimited_super_reaction_playing:  false,
         super_reaction_playing_limit:      20,
      }
   });
   crate::wasm_bridge::set_client_ui_policy(
      "superReactionTweaks",
      &ClientUiPolicyPatch::SuperReactionPolicy(policy),
   )
   .unwrap();
}

#[test]
fn reaction_picker_opens_on_super_reactions_when_they_can_be_sent() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _detours = super::super::composer_hooks::tests::DETOUR_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _reset = Reset;
   ORIG_EMOJI_VIEW_NEW.store(build as *const () as usize, Ordering::Release);
   INTENTION_OFF.store(INTENTION, Ordering::Release);
   BURST_OFF.store(BURST, Ordering::Release);
   SENDS_BURST_FN.store(sends_burst as *const () as usize, Ordering::Release);

   assert_eq!(burst_of(INTENTION_REACTION, 1), 0, "the plugin is off");
   super_reactions(Some(true));
   assert_eq!(burst_of(INTENTION_REACTION, 1), 1);
   assert_eq!(burst_of(INTENTION_REACTION, 0), 0, "no Nitro");
   assert_eq!(burst_of(1, 1), 0, "an emoji for the message box");
   super_reactions(Some(false));
   assert_eq!(burst_of(INTENTION_REACTION, 1), 0, "the setting is off");
   super_reactions(None);
   assert_eq!(burst_of(INTENTION_REACTION, 1), 0);
}
