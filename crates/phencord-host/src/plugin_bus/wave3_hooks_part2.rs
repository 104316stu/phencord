//! ABI-verified Wave 3 native runtime detours (part 2) and deferred-target
//! accounting:
//! - `betterFolders` (`closeOthers`): `folder_toggle_rva` +
//!   `folder_collapse_all_rva` (cross-OS scalar ABI)
//! - `unlockedAvatarZoom`: `avatar_zoom_set_rva` (macOS `arm64` & Win64
//!   verified controller offsets `+0x08..+0x34`; skipped elsewhere)
//! - `sortFriendRequests`: `friend_requests_sort_rva` (macOS `arm64` & Win64
//!   verified `Vec` `{ cap, ptr, len }` and 32-byte entry layout; returns `out`
//!   on Win64; skipped elsewhere)
//!
//! - `shikiCodeblocks.desktop`: `syntax_highlight_dispatch_rva` (triple-OS
//!   verified `0x30`-byte `sret` returning `tag == 1` truecolor ANSI spans;
//!   wired in `shiki_hook.rs`)
//! - `imageZoom`: `max_zoom_formula_rva`, `zoom_wheel_step_rva`,
//!   `zoom_out_step_rva` (cross-OS pure-float leaves; wired in
//!   `image_zoom_hook.rs`; `media_viewer_zoom_rva` stays deferred because it is
//!   read-only `Viewer::render`)
//!
//! Targets intentionally NOT hooked due to unverified or complex struct/enum
//! ABIs (counted in `summary.skipped`):
//! - `link_open_checked_rva` (`0xb3f1d08`): 7-arg `sret` returning a
//!   `0x90+`-byte tagged union with owned `String` and `rustc`-specific
//!   discriminants
//! - `gif_picker_front_page_rva` (`0x258ef10`) /
//!   `gif_picker_load_favorites_rva` (`0x258f050`): incompatible capture sizes
//!   (`0x370` vs `0x3a0` bytes)
//! - `blocked_row_builder_rvas`, `media_viewer_zoom_rva`,
//!   `upload_file_action_rva`, `channel_attach_open_rva`

use std::{
   ffi::c_void,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   image_zoom_hook,
   retry::SyncOutcome,
   shiki_hook,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
   wave3_policy::{
      POLICY_BETTER_FOLDERS_CLOSE_OTHERS,
      POLICY_IMAGE_ZOOM,
      POLICY_SHIKI_CODEBLOCKS,
      is_policy_enabled,
   },
};

static ORIG_FOLDER_TOGGLE: AtomicUsize = AtomicUsize::new(0);
static FOLDER_COLLAPSE_ALL_FN: AtomicUsize = AtomicUsize::new(0);

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
static ORIG_AVATAR_ZOOM_SET: AtomicUsize = AtomicUsize::new(0);
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
static ORIG_FRIEND_REQUESTS_SORT: AtomicUsize = AtomicUsize::new(0);

type FolderToggleFn = unsafe extern "C" fn(*const c_void, u64, u8) -> u8;
type FolderCollapseAllFn = unsafe extern "C" fn(*const c_void);

/// Installs part-2 verified Wave 3 hooks.
///
/// # Safety
/// Every `Some(rva)` in `sigs` must point to the matching validated Discord
/// Phoenix function entry in the image loaded at `base_live`.
pub(super) unsafe fn install_part2(
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
   only_active: bool,
) -> Wave3InstallSummary {
   let mut summary = Wave3InstallSummary::default();
   let attach_all = !only_active;

   if attach_all || is_policy_enabled(POLICY_BETTER_FOLDERS_CLOSE_OTHERS) {
      match (sigs.folder_toggle_rva, sigs.folder_collapse_all_rva) {
         (Some(toggle_rva), Some(collapse_rva)) => {
            if ORIG_FOLDER_TOGGLE.load(Ordering::Acquire) == 0 {
               FOLDER_COLLAPSE_ALL_FN.store(
                  base_live.wrapping_add(collapse_rva as usize),
                  Ordering::Release,
               );
               // SAFETY: `folder_toggle` (`fn(*const _, u64, u8) -> u8`) and
               // `folder_collapse_all` (`fn(*const _)`) have pure scalar ABIs.
               unsafe {
                  attach_if_needed(
                     &mut summary,
                     true,
                     base_live,
                     Some(toggle_rva),
                     detour_folder_toggle as *const () as usize,
                     &ORIG_FOLDER_TOGGLE,
                     false,
                     outcome,
                  );
               }
            }
         },
         _ => {
            summary.skipped += 1;
         },
      }
   }

   #[cfg(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64")
   ))]
   {
      use super::wave3_policy::{
         POLICY_SORT_FRIEND_REQUESTS,
         POLICY_UNLOCKED_AVATAR_ZOOM,
      };

      let zoom_on = attach_all || is_policy_enabled(POLICY_UNLOCKED_AVATAR_ZOOM);
      let sort_on = attach_all || is_policy_enabled(POLICY_SORT_FRIEND_REQUESTS);
      // SAFETY: `avatar_zoom_set` (`0xce13418`) and `friend_requests_sort`
      // (`0xa56b824`) layouts are verified on macOS `arm64` `2.0.101686` and
      // Windows `x86_64`.
      unsafe {
         attach_if_needed(
            &mut summary,
            zoom_on,
            base_live,
            sigs.avatar_zoom_set_rva,
            detour_avatar_zoom_set as *const () as usize,
            &ORIG_AVATAR_ZOOM_SET,
            false,
            outcome,
         );
         attach_if_needed(
            &mut summary,
            sort_on,
            base_live,
            sigs.friend_requests_sort_rva,
            detour_friend_requests_sort as *const () as usize,
            &ORIG_FRIEND_REQUESTS_SORT,
            false,
            outcome,
         );
      }
   }
   #[cfg(not(any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64")
   )))]
   if attach_all {
      summary.skipped += usize::from(sigs.avatar_zoom_set_rva.is_some());
      summary.skipped += usize::from(sigs.friend_requests_sort_rva.is_some());
   }

   let shiki_on = attach_all || is_policy_enabled(POLICY_SHIKI_CODEBLOCKS);
   let image_zoom_on = attach_all || is_policy_enabled(POLICY_IMAGE_ZOOM);
   // SAFETY: `syntax_highlight_dispatch_rva` matches the triple-OS `sret` ABI
   // wired in `shiki_hook::install_shiki_hook`, the three `imageZoom` RVAs are
   // pure-float leaves wired in `image_zoom_hook::install_image_zoom_hooks`,
   // and `sigs.gif_picker_new_rva` is validated against `base_live`.
   unsafe {
      shiki_hook::install_shiki_hook(&mut summary, shiki_on, base_live, sigs, outcome);
      image_zoom_hook::install_image_zoom_hooks(
         &mut summary,
         image_zoom_on,
         base_live,
         sigs,
         outcome,
      );
      super::gif_picker_hook::install_gif_picker_hook(
         &mut summary,
         base_live,
         sigs,
         outcome,
         only_active,
      );
      super::gif_view_hook::install_gif_view_hook(
         &mut summary,
         base_live,
         sigs,
         outcome,
         only_active,
      );
      super::lossless_preview_hook::install_lossless_preview_hook(
         &mut summary,
         base_live,
         sigs,
         outcome,
         only_active,
      );
      super::relative_time_hook::install_relative_time_hooks(
         &mut summary,
         base_live,
         sigs,
         outcome,
         only_active,
      );
      super::emoji_view_hook::install_emoji_view_hook(
         &mut summary,
         base_live,
         sigs,
         outcome,
         only_active,
      );
   }

   summary
}

/// Counts resolved `Wave3HookSigs` fields that are intentionally deferred due
/// to unverified or complex struct/enum ABIs.
pub(super) fn count_deferred_present(sigs: &Wave3HookSigs) -> usize {
   let scalar = [
      sigs.link_open_checked_rva,
      sigs.gif_picker_front_page_rva,
      sigs.gif_picker_front_page_poll_rva,
      sigs.gif_picker_load_favorites_rva,
      sigs.gif_picker_load_favorites_poll_rva,
      sigs.media_viewer_zoom_rva,
      sigs.upload_file_action_rva,
      sigs.channel_attach_open_rva,
   ]
   .into_iter()
   .filter(|v| v.is_some())
   .count();
   scalar + usize::from(!sigs.blocked_row_builder_rvas.is_empty())
}

unsafe extern "C" fn detour_folder_toggle(
   store: *const c_void,
   folder_id: u64,
   is_expanded: u8,
) -> u8 {
   if is_expanded == 0 && !store.is_null() && is_policy_enabled(POLICY_BETTER_FOLDERS_CLOSE_OTHERS)
   {
      let collapse_addr = FOLDER_COLLAPSE_ALL_FN.load(Ordering::Acquire);
      if collapse_addr != 0 {
         // SAFETY: `collapse_addr` is `collapse_all_folders(store)` published
         // before `folder_toggle` was hooked; it does not recurse into
         // `folder_toggle`.
         let collapse: FolderCollapseAllFn = unsafe { std::mem::transmute(collapse_addr) };
         // SAFETY: Forwarding the live `store` pointer before expanding
         // `folder_id`.
         unsafe { collapse(store) };
      }
   }
   let tramp = ORIG_FOLDER_TOGGLE.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `toggle_expanded_folder`.
   let orig: FolderToggleFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(store, folder_id, is_expanded) }
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
unsafe extern "C" fn detour_avatar_zoom_set(ctrl: *mut u8, zoom: f32) {
   use super::wave3_policy::{
      POLICY_UNLOCKED_AVATAR_ZOOM,
      avatar_zoom_max,
      compute_avatar_zoom_pan,
   };

   if !ctrl.is_null()
      && zoom.is_finite()
      && zoom > 2.0
      && is_policy_enabled(POLICY_UNLOCKED_AVATAR_ZOOM)
   {
      let max_zoom = avatar_zoom_max();
      if max_zoom > 2.0 {
         // SAFETY: `ctrl` layout (`+0x08..+0x34`) is verified directly from
         // `set_zoom` (`0xce13418..0xce134c4`) on macOS `arm64` `2.0.101686`.
         let applied = unsafe {
            let read_f32 = |off: usize| ctrl.add(off).cast::<f32>().read_unaligned();
            let img_w = read_f32(0x08);
            let img_h = read_f32(0x0C);
            let crop_w = read_f32(0x10);
            let crop_h = read_f32(0x14);
            let pan_x = read_f32(0x28);
            let pan_y = read_f32(0x2C);
            if let Some([max_y, min_y, min_x, max_x, next_x, next_y, clamped]) =
               compute_avatar_zoom_pan(zoom, max_zoom, img_w, img_h, crop_w, crop_h, pan_x, pan_y)
            {
               let write_f32 = |off: usize, v: f32| {
                  ctrl.add(off).cast::<f32>().write_unaligned(v);
               };
               write_f32(0x18, max_y);
               write_f32(0x1C, min_y);
               write_f32(0x20, min_x);
               write_f32(0x24, max_x);
               write_f32(0x28, next_x);
               write_f32(0x2C, next_y);
               write_f32(0x30, clamped);
               true
            } else {
               false
            }
         };
         if applied {
            return;
         }
      }
   }

   let tramp = ORIG_AVATAR_ZOOM_SET.load(Ordering::Acquire);
   if tramp == 0 {
      return;
   }
   // SAFETY: Published by `attach_into` for `avatar_zoom_set`.
   let orig: unsafe extern "C" fn(*mut u8, f32) = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(ctrl, zoom) };
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
unsafe extern "C" fn detour_friend_requests_sort(
   out: *mut [usize; 3],
   store: *const c_void,
   rel_type: u8,
) -> *mut [usize; 3] {
   use std::panic::{
      self,
      AssertUnwindSafe,
   };

   use super::wave3_policy::{
      FRIEND_SORT_DEFAULT,
      POLICY_SORT_FRIEND_REQUESTS,
      friend_sort_mode,
      sort_friend_request_entries,
   };

   let tramp = ORIG_FRIEND_REQUESTS_SORT.load(Ordering::Acquire);
   if tramp == 0 {
      return out;
   }
   // SAFETY: Published by `attach_into` for `friend_requests_sort`
   // (`0xa56b824`, explicit `out` in `x0` verified at `0xa56be90..0xa56beac`
   // and hidden `rcx` returning `rax = out` on Win64).
   let orig: unsafe extern "C" fn(*mut [usize; 3], *const c_void, u8) -> *mut [usize; 3] =
      unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   let ret = unsafe { orig(out, store, rel_type) };

   if rel_type != 3 || out.is_null() || !is_policy_enabled(POLICY_SORT_FRIEND_REQUESTS) {
      return ret;
   }
   let mode = friend_sort_mode();
   if mode == FRIEND_SORT_DEFAULT {
      return ret;
   }
   let _ = panic::catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: `orig` just initialized `out` as `{ cap, ptr, len }` of 32-byte
      // entries (verified at `0xa56beb0..0xa56beb8` and
      // `0xa52cc18..0xa52cc1c`).
      let [cap, ptr, len] = unsafe { out.read_unaligned() };
      if ptr >= 0x10000 && (ptr % 8 == 0) && len >= 2 && len <= cap && len <= 10_000 {
         // SAFETY: Verified non-null aligned live slice of `len` 32-byte POD
         // entries owned by `out`.
         let entries = unsafe { std::slice::from_raw_parts_mut(ptr as *mut [u8; 32], len) };
         sort_friend_request_entries(entries, mode);
      }
   }));
   ret
}
