//! ABI-verified Wave 4 Tier 1 lazy leaf detours (cross-OS `aarch64` &
//! `x86_64`):
//! - `alwaysAnimate`: `animate_gifs_rva`, `animate_emojis_rva`,
//!   `animate_stickers_rva` (`0` = `ALWAYS_ANIMATE` for stickers)
//! - `overrideForumDefaults`: `forum_default_sort_rva`,
//!   `forum_default_layout_rva`
//!
//! Every detour checks its lock-free policy atomic first and passes through
//! immediately to the original trampoline when disabled. Trampolines are
//! published strictly before patching via `InlineHook::attach_into`.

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
      POLICY_ALWAYS_ANIMATE,
      forum_layout_override,
      forum_sort_override,
      is_policy_enabled,
   },
};

const STICKER_ANIMATE_ALWAYS: u8 = 0;

static ORIG_ANIMATE_GIFS: AtomicUsize = AtomicUsize::new(0);
static ORIG_ANIMATE_EMOJIS: AtomicUsize = AtomicUsize::new(0);
static ORIG_ANIMATE_STICKERS: AtomicUsize = AtomicUsize::new(0);
static ORIG_FORUM_SORT_ORDER: AtomicUsize = AtomicUsize::new(0);
static ORIG_FORUM_LAYOUT: AtomicUsize = AtomicUsize::new(0);

type AnimateSettingFn = unsafe extern "C" fn(*const c_void) -> u8;
type ForumDefaultFn = unsafe extern "C" fn(*const c_void, u64) -> u8;

/// Lazily attaches Wave 4 Tier 1 leaf detours whose policy bits are active (or
/// all of them when `attach_all` is `true`).
///
/// # Safety
/// Every `Some(rva)` in `sigs` must point to the matching validated Discord
/// Phoenix function entry in the image loaded at `base_live`.
pub(super) unsafe fn sync_wave4_hooks(
   base_live: usize,
   sigs: &Wave3HookSigs,
   attach_all: bool,
   outcome: &mut SyncOutcome,
   summary: &mut Wave3InstallSummary,
) {
   let animate_on = attach_all || is_policy_enabled(POLICY_ALWAYS_ANIMATE);
   let forum_sort_on = attach_all || forum_sort_override().is_some();
   let forum_layout_on = attach_all || forum_layout_override().is_some();

   // SAFETY: Each target is a small pure leaf with a verified scalar C ABI:
   // `animate_*`: `fn(*const c_void) -> u8`
   // `forum_default_*`: `fn(*const c_void, u64) -> u8`.
   unsafe {
      attach_if_needed(
         summary,
         animate_on,
         base_live,
         sigs.animate_gifs_rva,
         detour_animate_gifs as *const () as usize,
         &ORIG_ANIMATE_GIFS,
         false,
         outcome,
      );
      attach_if_needed(
         summary,
         animate_on,
         base_live,
         sigs.animate_emojis_rva,
         detour_animate_emojis as *const () as usize,
         &ORIG_ANIMATE_EMOJIS,
         false,
         outcome,
      );
      attach_if_needed(
         summary,
         animate_on,
         base_live,
         sigs.animate_stickers_rva,
         detour_animate_stickers as *const () as usize,
         &ORIG_ANIMATE_STICKERS,
         false,
         outcome,
      );
      attach_if_needed(
         summary,
         forum_sort_on,
         base_live,
         sigs.forum_default_sort_rva,
         detour_forum_sort_order as *const () as usize,
         &ORIG_FORUM_SORT_ORDER,
         false,
         outcome,
      );
      attach_if_needed(
         summary,
         forum_layout_on,
         base_live,
         sigs.forum_default_layout_rva,
         detour_forum_layout as *const () as usize,
         &ORIG_FORUM_LAYOUT,
         false,
         outcome,
      );
      super::wave4_muted_badge_hooks::sync_muted_badge_hooks(
         base_live, sigs, attach_all, outcome, summary,
      );
      super::dm_call_avatar_hook::sync_dm_call_avatar_hook(
         base_live, sigs, attach_all, outcome, summary,
      );
      super::wave4_emoji_hooks::sync_wave4_emoji_hooks(
         base_live, sigs, attach_all, outcome, summary,
      );
      super::dm_pins_hooks::sync_dm_pin_hooks(base_live, sigs, attach_all, outcome, summary);
      super::server_hints_hooks::sync_server_hint_hooks(
         base_live, sigs, attach_all, outcome, summary,
      );
      super::old_edits_hooks::sync_old_edit_hooks(base_live, sigs, attach_all, outcome, summary);
      super::hidden_channels_hooks::sync_hidden_channel_hooks(
         base_live, sigs, attach_all, outcome, summary,
      );
      super::mention_avatars_hook::sync_mention_avatars_hooks(
         base_live,
         super::mention_avatars_hook::MentionAvatarsTargets::from_sigs(sigs),
         attach_all,
         outcome,
         summary,
      );
   }
}

unsafe extern "C" fn detour_animate_gifs(settings: *const c_void) -> u8 {
   if is_policy_enabled(POLICY_ALWAYS_ANIMATE) {
      return 1;
   }
   let tramp = ORIG_ANIMATE_GIFS.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `animate_gifs`.
   let orig: AnimateSettingFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original pointer unchanged.
   unsafe { orig(settings) }
}

unsafe extern "C" fn detour_animate_emojis(settings: *const c_void) -> u8 {
   if is_policy_enabled(POLICY_ALWAYS_ANIMATE) {
      return 1;
   }
   let tramp = ORIG_ANIMATE_EMOJIS.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `animate_emojis`.
   let orig: AnimateSettingFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original pointer unchanged.
   unsafe { orig(settings) }
}

unsafe extern "C" fn detour_animate_stickers(settings: *const c_void) -> u8 {
   if is_policy_enabled(POLICY_ALWAYS_ANIMATE) {
      return STICKER_ANIMATE_ALWAYS;
   }
   let tramp = ORIG_ANIMATE_STICKERS.load(Ordering::Acquire);
   if tramp == 0 {
      return STICKER_ANIMATE_ALWAYS;
   }
   // SAFETY: Published by `attach_into` for `animate_stickers`.
   let orig: AnimateSettingFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original pointer unchanged.
   unsafe { orig(settings) }
}

unsafe extern "C" fn detour_forum_sort_order(state: *const c_void, channel_id: u64) -> u8 {
   if let Some(value) = forum_sort_override() {
      return value;
   }
   let tramp = ORIG_FORUM_SORT_ORDER.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `forum_default_sort`.
   let orig: ForumDefaultFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(state, channel_id) }
}

unsafe extern "C" fn detour_forum_layout(state: *const c_void, channel_id: u64) -> u8 {
   if let Some(value) = forum_layout_override() {
      return value;
   }
   let tramp = ORIG_FORUM_LAYOUT.load(Ordering::Acquire);
   if tramp == 0 {
      return 1;
   }
   // SAFETY: Published by `attach_into` for `forum_default_layout`.
   let orig: ForumDefaultFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(state, channel_id) }
}
