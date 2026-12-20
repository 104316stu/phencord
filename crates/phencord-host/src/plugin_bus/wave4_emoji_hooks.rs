//! Cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) lazy detours for
//! `favEmojiFirst` and `noServerEmojis`:
//! - `emoji_frecency_lookup_rva` (`sret`): snapshots bounded
//!   `State.favorite_emojis` keys into TLS while `&State` is actively borrowed
//!   on `mode == 0` (emoji frecency) when `POLICY_FAV_EMOJI_FIRST` is active
//! - `emoji_sort_truncate_rva`: filters server emojis via stable in-place
//!   partition + Discord's `drop_in_place::<[ScoredEmoji]>`
//!   (`emoji_drop_slice_rva`) and boosts snapshotted favorite emoji scores
//!   (shortcode `name` or custom decimal snowflake at `+0x40`)
//!
//! `Vec::len` is always updated strictly before invoking
//! `drop_scored_emoji_slice`, and every pure transformation lives in
//! `wave4_emoji_ops` (`#![forbid(unsafe_code)]`).

use std::{
   cell::RefCell,
   ffi::c_void,
   mem::{
      align_of,
      offset_of,
      size_of,
   },
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::atomic::{
      AtomicU32,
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
      POLICY_FAV_EMOJI_FIRST,
      is_policy_enabled,
      no_server_emojis_mode,
   },
   wave4_emoji_ops::{
      MAX_EMOJI_NAME_BYTES,
      MAX_FAVORITE_EMOJIS,
      MAX_SCORED_EMOJIS,
      RUST_VEC_SIZE,
      SCORED_EMOJI_SIZE,
      boost_score_if_favorite,
      can_attach_fav_first,
      can_attach_no_server,
      is_frecency_settings_present,
      is_option_vec_present,
      is_valid_str_header,
      is_valid_vec_header,
      matches_favorite_emoji,
      should_capture_frecency_state,
      should_keep_emoji_kind,
      stable_partition_in_place,
      state_favorite_addrs,
   },
};

const OFFSET_UNSET: u32 = u32::MAX;

/// Discord Phoenix `String` layout (`{ cap, ptr, len }`).
#[repr(C)]
pub(super) struct RustString {
   pub cap: usize,
   pub ptr: *mut u8,
   pub len: usize,
}

/// Discord Phoenix `Vec<T>` layout (`{ cap, ptr, len }`).
#[repr(C)]
pub(super) struct RustVec<T> {
   pub cap: usize,
   pub ptr: *mut T,
   pub len: usize,
}

/// Discord Phoenix `ScoredEmoji` (`0x50` bytes).
///
/// Verified against `2.0.101686`: `+0x28` holds `guild_id` for `kind == 1`,
/// stale register contents for `kind == 0`, and `&UnicodeEmoji` for `kind ==
/// 2`. The custom emoji snowflake `u64` lives at `+0x40` (`custom_id`).
#[repr(C)]
pub(super) struct ScoredEmoji {
   pub name:         RustString,
   pub score:        f64,
   pub kind:         u64,
   pub guild_or_ref: u64,
   pub meta:         [u64; 2],
   pub custom_id:    u64,
   pub flag:         u8,
   pub _pad:         [u8; 7],
}

const _: () = assert!(size_of::<RustString>() == RUST_VEC_SIZE);
const _: () = assert!(size_of::<RustVec<ScoredEmoji>>() == RUST_VEC_SIZE);
const _: () = assert!(size_of::<ScoredEmoji>() == SCORED_EMOJI_SIZE);
const _: () = assert!(offset_of!(ScoredEmoji, name) == 0x00);
const _: () = assert!(offset_of!(ScoredEmoji, score) == 0x18);
const _: () = assert!(offset_of!(ScoredEmoji, kind) == 0x20);
const _: () = assert!(offset_of!(ScoredEmoji, guild_or_ref) == 0x28);
const _: () = assert!(offset_of!(ScoredEmoji, meta) == 0x30);
const _: () = assert!(offset_of!(ScoredEmoji, custom_id) == 0x40);
const _: () = assert!(offset_of!(ScoredEmoji, flag) == 0x48);

static ORIG_EMOJI_SORT_TRUNCATE: AtomicUsize = AtomicUsize::new(0);
static ORIG_EMOJI_FRECENCY_LOOKUP: AtomicUsize = AtomicUsize::new(0);
static EMOJI_DROP_SLICE_FN: AtomicUsize = AtomicUsize::new(0);
static STATE_FRECENCY_OFF: AtomicU32 = AtomicU32::new(OFFSET_UNSET);
static STATE_FAVORITE_EMOJIS_OFF: AtomicU32 = AtomicU32::new(OFFSET_UNSET);

thread_local! {
   static CAPTURED_FAVORITES: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

type FrecencyLookupFn = unsafe extern "C" fn(*mut c_void, *const c_void, u64, u64) -> *mut c_void;
type SortAndTruncateEmojisFn = unsafe extern "C" fn(*mut RustVec<ScoredEmoji>, usize);
type DropScoredEmojiSliceFn = unsafe extern "C" fn(*mut ScoredEmoji, usize);

#[inline]
fn load_opt_offset(slot: &AtomicU32) -> Option<u32> {
   let val = slot.load(Ordering::Acquire);
   (val != OFFSET_UNSET).then_some(val)
}

#[inline]
fn set_captured_favorites(snapshot: Vec<Vec<u8>>) {
   let _ = CAPTURED_FAVORITES.try_with(|c| {
      if let Ok(mut slot) = c.try_borrow_mut() {
         *slot = snapshot;
      }
   });
}

#[inline]
fn clear_captured_favorites() {
   let _ = CAPTURED_FAVORITES.try_with(|c| {
      if let Ok(mut slot) = c.try_borrow_mut() {
         if !slot.is_empty() {
            *slot = Vec::new();
         }
      }
   });
}

#[inline]
fn take_captured_favorites() -> Vec<Vec<u8>> {
   CAPTURED_FAVORITES
      .try_with(|c| {
         c.try_borrow_mut()
            .map(|mut slot| std::mem::take(&mut *slot))
            .unwrap_or_default()
      })
      .unwrap_or_default()
}

/// Lazily attaches `favEmojiFirst` and `noServerEmojis` detours.
///
/// Publishes `EMOJI_DROP_SLICE_FN` and sigscan-discovered `State` offsets
/// strictly before attaching the corresponding inline detours.
///
/// # Safety
/// Every `Some(rva)` and offset in `sigs` must belong to the validated Discord
/// Phoenix binary loaded at `base_live`.
pub(super) unsafe fn sync_wave4_emoji_hooks(
   base_live: usize,
   sigs: &Wave3HookSigs,
   attach_all: bool,
   outcome: &mut SyncOutcome,
   summary: &mut Wave3InstallSummary,
) {
   let no_server_on = attach_all || no_server_emojis_mode().is_some();
   let fav_on = attach_all || is_policy_enabled(POLICY_FAV_EMOJI_FIRST);
   if !no_server_on && !fav_on {
      return;
   }

   let no_server_ready =
      can_attach_no_server(sigs.emoji_sort_truncate_rva, sigs.emoji_drop_slice_rva);
   let fav_ready = can_attach_fav_first(
      sigs.emoji_sort_truncate_rva,
      sigs.emoji_frecency_lookup_rva,
      sigs.state_frecency_off,
      sigs.state_favorite_emojis_off,
   );

   if no_server_on && !no_server_ready {
      summary.skipped += 1;
   }
   if fav_on && !fav_ready {
      summary.skipped += 1;
   }

   let need_no_server = no_server_on && no_server_ready;
   let need_fav = fav_on && fav_ready;
   if !need_no_server && !need_fav {
      return;
   }

   if need_no_server {
      if let Some(drop_rva) = sigs.emoji_drop_slice_rva {
         EMOJI_DROP_SLICE_FN.store(base_live.wrapping_add(drop_rva as usize), Ordering::Release);
      }
   }

   if need_fav {
      if let (Some(frec_off), Some(fav_off)) =
         (sigs.state_frecency_off, sigs.state_favorite_emojis_off)
      {
         STATE_FRECENCY_OFF.store(frec_off, Ordering::Release);
         STATE_FAVORITE_EMOJIS_OFF.store(fav_off, Ordering::Release);
      }
      // Attach `frecency_lookup` (`sret`) before `sort_and_truncate_emojis`.
      // SAFETY: `frecency_lookup` is verified as `(sret, state, mode, arg)`.
      unsafe {
         attach_if_needed(
            summary,
            true,
            base_live,
            sigs.emoji_frecency_lookup_rva,
            detour_frecency_lookup as *const () as usize,
            &ORIG_EMOJI_FRECENCY_LOOKUP,
            true,
            outcome,
         );
      }
   }

   let attach_sort =
      need_no_server || (need_fav && ORIG_EMOJI_FRECENCY_LOOKUP.load(Ordering::Acquire) != 0);
   if attach_sort {
      // SAFETY: `sort_and_truncate_emojis` has ABI
      // `fn(*mut RustVec<ScoredEmoji>, usize)`.
      unsafe {
         attach_if_needed(
            summary,
            true,
            base_live,
            sigs.emoji_sort_truncate_rva,
            detour_sort_and_truncate_emojis as *const () as usize,
            &ORIG_EMOJI_SORT_TRUNCATE,
            false,
            outcome,
         );
      }
   }
}

unsafe extern "C" fn detour_frecency_lookup(
   sret: *mut c_void,
   state: *const c_void,
   mode: u64,
   arg: u64,
) -> *mut c_void {
   if mode == 0 {
      let policy_on = is_policy_enabled(POLICY_FAV_EMOJI_FIRST);
      if should_capture_frecency_state(policy_on, mode, !state.is_null()) {
         let snapshot = panic::catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `state` is actively borrowed/read-locked for this call,
            // and `STATE_*_OFF` were published with Release before hooking.
            unsafe { snapshot_favorite_emojis(state as usize) }
         }))
         .unwrap_or_default();
         set_captured_favorites(snapshot);
      } else {
         clear_captured_favorites();
      }
   }
   let tramp = ORIG_EMOJI_FRECENCY_LOOKUP.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: Published by `InlineHook::attach_sret_into` before patching.
   let orig: FrecencyLookupFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(sret, state, mode, arg) }
}

unsafe fn filter_server_emojis_in_place(
   vec: *mut RustVec<ScoredEmoji>,
   hdr: &mut RustVec<ScoredEmoji>,
   filter_mode: u8,
) {
   let drop_addr = EMOJI_DROP_SLICE_FN.load(Ordering::Acquire);
   if drop_addr == 0 {
      return;
   }
   let old_len = hdr.len;
   let new_len = {
      // SAFETY: Caller validated `hdr` with `is_valid_vec_header`; elements are
      // never dropped by Rust and only moved by `slice::rotate_left`.
      let slice = unsafe { std::slice::from_raw_parts_mut(hdr.ptr, old_len) };
      stable_partition_in_place(slice, |elem| should_keep_emoji_kind(elem.kind, filter_mode))
   };
   if new_len < old_len {
      hdr.len = new_len;
      // SAFETY: Shrink `vec.len` strictly before invoking Discord's slice drop
      // so `Vec::drop` can never double-free the tail even on unwind.
      unsafe {
         vec.write_unaligned(RustVec {
            cap: hdr.cap,
            ptr: hdr.ptr,
            len: new_len,
         });
      }
      // SAFETY: Published from `sigs.emoji_drop_slice_rva` before hooking; tail
      // holds `old_len - new_len` valid initialized `ScoredEmoji` entries.
      let drop_slice: DropScoredEmojiSliceFn = unsafe { std::mem::transmute(drop_addr) };
      unsafe { drop_slice(hdr.ptr.add(new_len), old_len - new_len) };
   }
}

unsafe fn snapshot_favorite_emojis(state_addr: usize) -> Vec<Vec<u8>> {
   let frec_off = load_opt_offset(&STATE_FRECENCY_OFF);
   let fav_off = load_opt_offset(&STATE_FAVORITE_EMOJIS_OFF);
   let Some((tag_addr, fav_vec_addr)) = state_favorite_addrs(state_addr, frec_off, fav_off) else {
      return Vec::new();
   };
   // SAFETY: `state_addr` is actively borrowed inside `frecency_lookup` and
   // offsets were verified by `wave4_emoji` sigscan.
   let tag = unsafe { (tag_addr as *const u64).read_unaligned() };
   if !is_frecency_settings_present(tag) {
      return Vec::new();
   }
   // SAFETY: Reading `Option<Vec<RustString>>` header at verified
   // `State + state_favorite_emojis_off`.
   let fav_hdr = unsafe { (fav_vec_addr as *const RustVec<RustString>).read_unaligned() };
   if !is_option_vec_present(fav_hdr.cap)
      || !is_valid_vec_header(
         fav_hdr.cap,
         fav_hdr.ptr as usize,
         fav_hdr.len,
         MAX_FAVORITE_EMOJIS,
         align_of::<RustString>(),
         size_of::<RustString>(),
      )
   {
      return Vec::new();
   }
   // SAFETY: `fav_hdr` passed `is_valid_vec_header`.
   let fav_entries = unsafe { std::slice::from_raw_parts(fav_hdr.ptr, fav_hdr.len) };
   let mut favorites = Vec::with_capacity(fav_entries.len());
   for entry in fav_entries {
      if is_valid_str_header(
         entry.cap,
         entry.ptr as usize,
         entry.len,
         MAX_EMOJI_NAME_BYTES,
      ) {
         // SAFETY: `entry` passed `is_valid_str_header`.
         let bytes = unsafe { std::slice::from_raw_parts(entry.ptr, entry.len) };
         favorites.push(bytes.to_vec());
      }
   }
   favorites
}

unsafe fn boost_favorite_emojis_in_place(hdr: &RustVec<ScoredEmoji>, favorites: &[Vec<u8>]) {
   // SAFETY: `hdr.ptr` holds `hdr.len` live `ScoredEmoji` elements disjoint
   // from the owned TLS `favorites` snapshot.
   let slice = unsafe { std::slice::from_raw_parts_mut(hdr.ptr, hdr.len) };
   for elem in slice {
      let name = if is_valid_str_header(
         elem.name.cap,
         elem.name.ptr as usize,
         elem.name.len,
         MAX_EMOJI_NAME_BYTES,
      ) {
         // SAFETY: `elem.name` passed `is_valid_str_header`; borrow ends before
         // mutating `elem.score`.
         unsafe { std::slice::from_raw_parts(elem.name.ptr, elem.name.len) }
      } else {
         &[]
      };
      let is_fav = matches_favorite_emoji(name, elem.kind, elem.custom_id, favorites);
      let _ = boost_score_if_favorite(&mut elem.score, is_fav);
   }
}

unsafe extern "C" fn detour_sort_and_truncate_emojis(vec: *mut RustVec<ScoredEmoji>, limit: usize) {
   let favorites = take_captured_favorites();
   let filter_mode = no_server_emojis_mode();
   let fav_on = is_policy_enabled(POLICY_FAV_EMOJI_FIRST);

   if !vec.is_null() && (filter_mode.is_some() || (fav_on && !favorites.is_empty())) {
      let _ = panic::catch_unwind(AssertUnwindSafe(|| {
         // SAFETY: `vec` is non-null caller-owned `&mut Vec<ScoredEmoji>`.
         let mut hdr = unsafe { vec.read_unaligned() };
         if !is_valid_vec_header(
            hdr.cap,
            hdr.ptr as usize,
            hdr.len,
            MAX_SCORED_EMOJIS,
            align_of::<ScoredEmoji>(),
            SCORED_EMOJI_SIZE,
         ) {
            return;
         }
         if let Some(mode) = filter_mode {
            // SAFETY: `hdr` passed `is_valid_vec_header`.
            unsafe { filter_server_emojis_in_place(vec, &mut hdr, mode) };
         }
         if fav_on && hdr.len > 0 && !favorites.is_empty() {
            // SAFETY: `hdr` remains valid with `hdr.len` initialized elements.
            unsafe { boost_favorite_emojis_in_place(&hdr, &favorites) };
         }
      }));
   }

   let tramp = ORIG_EMOJI_SORT_TRUNCATE.load(Ordering::Acquire);
   if tramp == 0 {
      return;
   }
   // SAFETY: Published by `InlineHook::attach_into` before patching.
   let orig: SortAndTruncateEmojisFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(vec, limit) };
}

#[cfg(test)]
pub(super) struct EmojiHookTestGuard {
   prev_sort:     usize,
   prev_frec:     usize,
   prev_drop:     usize,
   prev_frec_off: u32,
   prev_fav_off:  u32,
}

#[cfg(test)]
impl Drop for EmojiHookTestGuard {
   fn drop(&mut self) {
      ORIG_EMOJI_SORT_TRUNCATE.store(self.prev_sort, Ordering::Release);
      ORIG_EMOJI_FRECENCY_LOOKUP.store(self.prev_frec, Ordering::Release);
      EMOJI_DROP_SLICE_FN.store(self.prev_drop, Ordering::Release);
      STATE_FRECENCY_OFF.store(self.prev_frec_off, Ordering::Release);
      STATE_FAVORITE_EMOJIS_OFF.store(self.prev_fav_off, Ordering::Release);
      let _ = take_captured_favorites();
   }
}

#[cfg(test)]
pub(super) fn install_mock_emoji_hooks_for_tests(
   sort_tramp: SortAndTruncateEmojisFn,
   frec_tramp: FrecencyLookupFn,
   drop_fn: Option<DropScoredEmojiSliceFn>,
   frec_off: Option<u32>,
   fav_off: Option<u32>,
) -> EmojiHookTestGuard {
   let _ = take_captured_favorites();
   EmojiHookTestGuard {
      prev_sort:     ORIG_EMOJI_SORT_TRUNCATE
         .swap(sort_tramp as *const () as usize, Ordering::AcqRel),
      prev_frec:     ORIG_EMOJI_FRECENCY_LOOKUP
         .swap(frec_tramp as *const () as usize, Ordering::AcqRel),
      prev_drop:     EMOJI_DROP_SLICE_FN.swap(
         drop_fn.map_or(0, |f| f as *const () as usize),
         Ordering::AcqRel,
      ),
      prev_frec_off: STATE_FRECENCY_OFF.swap(frec_off.unwrap_or(OFFSET_UNSET), Ordering::AcqRel),
      prev_fav_off:  STATE_FAVORITE_EMOJIS_OFF
         .swap(fav_off.unwrap_or(OFFSET_UNSET), Ordering::AcqRel),
   }
}

#[cfg(test)]
pub(super) fn invoke_frecency_detour_for_tests(
   sret: *mut c_void,
   state: *const c_void,
   mode: u64,
   arg: u64,
) -> *mut c_void {
   // SAFETY: Caller supplies valid synthetic buffers and mock trampolines.
   unsafe { detour_frecency_lookup(sret, state, mode, arg) }
}

#[cfg(test)]
pub(super) fn invoke_sort_detour_for_tests(vec: *mut RustVec<ScoredEmoji>, limit: usize) {
   // SAFETY: Caller supplies a valid synthetic `RustVec<ScoredEmoji>` and mock
   // trampolines.
   unsafe { detour_sort_and_truncate_emojis(vec, limit) };
}

#[cfg(test)]
pub(super) fn peek_captured_favorites_for_tests() -> Vec<Vec<u8>> {
   CAPTURED_FAVORITES
      .try_with(|c| c.try_borrow().map(|v| v.clone()).unwrap_or_default())
      .unwrap_or_default()
}

#[cfg(test)]
pub(super) fn run_incomplete_emoji_sync_for_tests(
   sigs: &Wave3HookSigs,
   attach_all: bool,
) -> Wave3InstallSummary {
   let mut outcome = SyncOutcome::default();
   let mut summary = Wave3InstallSummary::default();
   // SAFETY: Test passes incomplete RVAs/offsets so no executable address is
   // dereferenced or patched.
   unsafe { sync_wave4_emoji_hooks(0, sigs, attach_all, &mut outcome, &mut summary) };
   summary
}
