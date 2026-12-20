//! Unit tests for Wave 4 Tier 1 policy bits, override helpers, and lazy hook
//! gating.

use std::sync::PoisonError;

use phencord_sigscan::Wave3HookSigs;

use super::{
   retry::SyncOutcome,
   wave3_hooks::Wave3InstallSummary,
   wave3_policy::{
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
      POLICY_ALWAYS_ANIMATE,
      POLICY_FAV_EMOJI_FIRST,
      POLICY_FORUM_LAYOUT_GALLERY,
      POLICY_FORUM_LAYOUT_LIST,
      POLICY_FORUM_SORT_POSTED,
      POLICY_FORUM_SORT_RECENT,
      POLICY_MENTION_AVATARS,
      POLICY_MUTED_SERVERS_BADGE,
      POLICY_NO_SERVER_EMOJIS,
      POLICY_NO_SERVER_EMOJIS_CURRENT,
      forum_layout_override,
      forum_sort_override,
      is_policy_enabled,
      no_server_emojis_mode,
      reset_policy_state,
      set_policy_state,
   },
};

#[test]
fn wave4_policy_bits_are_distinct_and_disjoint_from_wave3() {
   let wave4 = [
      POLICY_ALWAYS_ANIMATE,
      POLICY_FORUM_LAYOUT_LIST,
      POLICY_FORUM_LAYOUT_GALLERY,
      POLICY_FORUM_SORT_RECENT,
      POLICY_FORUM_SORT_POSTED,
      POLICY_MUTED_SERVERS_BADGE,
      POLICY_FAV_EMOJI_FIRST,
      POLICY_NO_SERVER_EMOJIS,
      POLICY_NO_SERVER_EMOJIS_CURRENT,
      POLICY_MENTION_AVATARS,
   ];
   let mut union = 0u32;
   for bit in wave4 {
      assert_eq!(bit.count_ones(), 1, "expected single bit for {bit:#x}");
      assert_eq!(bit & 0xFFFF, 0, "overlaps Wave 3 low 16 bits: {bit:#x}");
      assert_eq!(union & bit, 0, "duplicate bit {bit:#x}");
      union |= bit;
   }
   assert_eq!(union, 0x03FF_0000);
}

#[test]
fn forum_override_helpers_follow_expected_precedence() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_policy_state();

   assert_eq!(forum_layout_override(), None);
   assert_eq!(forum_sort_override(), None);
   assert_eq!(no_server_emojis_mode(), None);
   assert!(!is_policy_enabled(POLICY_ALWAYS_ANIMATE));
   assert!(!is_policy_enabled(POLICY_FAV_EMOJI_FIRST));

   set_policy_state(
      POLICY_FAV_EMOJI_FIRST | POLICY_NO_SERVER_EMOJIS,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   assert!(is_policy_enabled(POLICY_FAV_EMOJI_FIRST));
   assert_eq!(
      no_server_emojis_mode(),
      Some(super::wave3_policy::EMOJI_FILTER_ONLY_UNICODE)
   );

   set_policy_state(
      POLICY_NO_SERVER_EMOJIS | POLICY_NO_SERVER_EMOJIS_CURRENT,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   assert_eq!(
      no_server_emojis_mode(),
      Some(super::wave3_policy::EMOJI_FILTER_CURRENT_SERVER)
   );

   reset_policy_state();
   assert_eq!(no_server_emojis_mode(), None);
   assert!(!is_policy_enabled(POLICY_FAV_EMOJI_FIRST));

   set_policy_state(
      POLICY_ALWAYS_ANIMATE | POLICY_FORUM_LAYOUT_LIST | POLICY_FORUM_SORT_RECENT,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   assert!(is_policy_enabled(POLICY_ALWAYS_ANIMATE));
   assert_eq!(forum_layout_override(), Some(1));
   assert_eq!(forum_sort_override(), Some(0));

   set_policy_state(
      POLICY_FORUM_LAYOUT_LIST
         | POLICY_FORUM_LAYOUT_GALLERY
         | POLICY_FORUM_SORT_RECENT
         | POLICY_FORUM_SORT_POSTED,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   assert_eq!(forum_layout_override(), Some(2));
   assert_eq!(forum_sort_override(), Some(1));

   reset_policy_state();
   assert_eq!(forum_layout_override(), None);
   assert_eq!(forum_sort_override(), None);
   assert_eq!(no_server_emojis_mode(), None);
   assert!(!is_policy_enabled(POLICY_ALWAYS_ANIMATE));
   assert!(!is_policy_enabled(POLICY_FAV_EMOJI_FIRST));

   set_policy_state(
      POLICY_FAV_EMOJI_FIRST | POLICY_NO_SERVER_EMOJIS,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   assert!(is_policy_enabled(POLICY_FAV_EMOJI_FIRST));
   assert_eq!(
      no_server_emojis_mode(),
      Some(super::wave3_policy::EMOJI_FILTER_ONLY_UNICODE)
   );

   set_policy_state(
      POLICY_NO_SERVER_EMOJIS | POLICY_NO_SERVER_EMOJIS_CURRENT,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   assert_eq!(
      no_server_emojis_mode(),
      Some(super::wave3_policy::EMOJI_FILTER_CURRENT_SERVER)
   );

   reset_policy_state();
   assert_eq!(no_server_emojis_mode(), None);
   assert!(!is_policy_enabled(POLICY_FAV_EMOJI_FIRST));
}

#[test]
fn sync_wave4_hooks_is_lazy_when_disabled_and_skips_none_when_forced() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_policy_state();

   let mut outcome = SyncOutcome::default();
   let mut lazy_summary = Wave3InstallSummary::default();
   let fake_sigs = Wave3HookSigs {
      animate_gifs_rva: Some(0x1000),
      animate_emojis_rva: Some(0x2000),
      animate_stickers_rva: Some(0x3000),
      forum_default_sort_rva: Some(0x4000),
      forum_default_layout_rva: Some(0x5000),
      guild_activity_badge_rva: Some(0x6000),
      guild_muted_badge_rva: Some(0x7000),
      emoji_sort_truncate_rva: Some(0x8000),
      emoji_drop_slice_rva: Some(0x9000),
      emoji_frecency_lookup_rva: Some(0xA000),
      state_frecency_off: Some(0x7BB0),
      state_favorite_emojis_off: Some(0x7C18),
      ..Wave3HookSigs::default()
   };
   // SAFETY: `attach_all` is `false` and all Wave 4 policy bits are `0`, so
   // `sync_wave4_hooks` returns without dereferencing `base_live` or any RVA.
   unsafe {
      super::wave4_hooks::sync_wave4_hooks(0, &fake_sigs, false, &mut outcome, &mut lazy_summary);
   }
   assert_eq!(lazy_summary, Wave3InstallSummary::default());

   let mut forced_summary = Wave3InstallSummary::default();
   // SAFETY: All RVAs in `Wave3HookSigs::default()` are `None`, so zero hooks
   // are attached.
   unsafe {
      super::wave4_hooks::sync_wave4_hooks(
         0,
         &Wave3HookSigs::default(),
         true,
         &mut outcome,
         &mut forced_summary,
      );
   }
   assert_eq!(forced_summary, Wave3InstallSummary {
      installed: 0,
      skipped:   9,
      failed:    0,
   });

   for (activity, muted) in [(Some(0x6000), None), (None, Some(0x7000)), (None, None)] {
      let mut partial_summary = Wave3InstallSummary::default();
      let partial_sigs = Wave3HookSigs {
         guild_activity_badge_rva: activity,
         guild_muted_badge_rva: muted,
         ..Wave3HookSigs::default()
      };
      // SAFETY: Incomplete `(activity, muted)` pair skips without touching
      // `base_live`.
      unsafe {
         super::wave4_muted_badge_hooks::sync_muted_badge_hooks(
            0,
            &partial_sigs,
            true,
            &mut outcome,
            &mut partial_summary,
         );
      }
      assert_eq!(partial_summary, Wave3InstallSummary {
         installed: 0,
         skipped:   1,
         failed:    0,
      });
   }
}
