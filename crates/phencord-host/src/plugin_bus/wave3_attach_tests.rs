//! The hooks that have an installer of their own, each against a live function:
//! it is patched when its plugin goes on and not before.

use std::sync::PoisonError;

use phencord_hook::memory::TrampolinePage;
use phencord_sdk::{
   SuperReactionConfig,
   types_v2_system::ClientUiPolicyPatch,
};
use phencord_sigscan::Wave3HookSigs;

use super::{
   install::tests::RELOCATABLE_BUSY_STUB,
   retry::SyncOutcome,
   wave3_hooks::sync_wave3_hooks,
   wave3_policy::{
      POLICY_BETTER_GIF_PICKER,
      POLICY_COLOR_SIGHTED,
      POLICY_FLOOR_RELATIVE_TIME,
      POLICY_LOSSLESS_PREVIEWS,
      POLICY_PICTURE_IN_PICTURE,
      reset_policy_state,
      set_policy_state,
   },
};

const SUPER_REACTIONS: &str = "superReactionTweaks";

struct Reset;

impl Drop for Reset {
   fn drop(&mut self) {
      reset_policy_state();
      crate::wasm_bridge::revoke_plugin_v2_resources(SUPER_REACTIONS);
   }
}

fn switch_on_super_reactions() {
   let config = SuperReactionConfig {
      disable_super_reaction_by_default: false,
      unlimited_super_reaction_playing:  false,
      super_reaction_playing_limit:      20,
   };
   crate::wasm_bridge::set_client_ui_policy(
      SUPER_REACTIONS,
      &ClientUiPolicyPatch::SuperReactionPolicy(Some(config)),
   )
   .unwrap();
}

/// A function that is never called. The hook stays in it for good.
fn function() -> Option<u64> {
   let page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
   Some(Box::leak(Box::new(page)).as_ptr() as u64)
}

#[test]
fn a_hook_is_attached_when_its_plugin_goes_on_and_not_before() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _detours = super::composer_hooks::tests::DETOUR_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let _reset = Reset;
   reset_policy_state();
   let none = Wave3HookSigs::default;
   let cases = [
      (
         "favorite GIFs",
         Some(POLICY_BETTER_GIF_PICKER),
         1,
         Wave3HookSigs {
            gif_view_new_rva: function(),
            gif_view_load_rva: function(),
            gif_view_struct_len: Some(0x40),
            gif_view_page_off: Some(0x38),
            ..none()
         },
      ),
      ("Super Reactions", None, 1, Wave3HookSigs {
         emoji_view_new_rva: function(),
         emoji_view_sends_burst_rva: function(),
         emoji_view_struct_len: Some(0x40),
         emoji_view_intention_off: Some(0x10),
         emoji_view_burst_off: Some(0x38),
         ..none()
      }),
      (
         "relative times",
         Some(POLICY_FLOOR_RELATIVE_TIME),
         2,
         Wave3HookSigs {
            relative_time_rva: function(),
            relative_time_next_rva: function(),
            ..none()
         },
      ),
      (
         "previews of pictures",
         Some(POLICY_LOSSLESS_PREVIEWS),
         1,
         Wave3HookSigs {
            lossy_preview_rva: function(),
            ..none()
         },
      ),
      (
         "status dots",
         Some(POLICY_COLOR_SIGHTED),
         1,
         Wave3HookSigs {
            avatar_render_rva: function(),
            avatar_status_off: Some(0x2C),
            avatar_mobile_off: Some(0x20),
            avatar_color_off: Some(0x08),
            ..none()
         },
      ),
      (
         "the floating player",
         Some(POLICY_PICTURE_IN_PICTURE),
         2,
         Wave3HookSigs {
            media_pip_gate_1_rva: function(),
            media_pip_gate_2_rva: function(),
            media_pip_settings_rva: function(),
            ..none()
         },
      ),
   ];
   for (what, policy, hooks, sigs) in cases {
      let sync = || {
         let mut outcome = SyncOutcome::default();
         // SAFETY: every address is the one of a live function that nobody
         // calls.
         let summary = unsafe { sync_wave3_hooks(0, &sigs, &mut outcome) };
         (summary.installed, summary.failed)
      };
      reset_policy_state();
      assert_eq!(sync(), (0, 0), "{what}: the plugin is off");
      match policy {
         Some(policy) => set_policy_state(policy, 200, 0),
         None => switch_on_super_reactions(),
      }
      assert_eq!(sync(), (hooks, 0), "{what}");
      assert_eq!(sync(), (0, 0), "{what}: it is there already");
   }
}
