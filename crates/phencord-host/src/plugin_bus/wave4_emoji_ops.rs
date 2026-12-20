//! Pure-safe helpers for `favEmojiFirst` and `noServerEmojis` autocomplete
//! processing. Contains zero `unsafe` code and enforces every header bound,
//! alignment check, and stable in-place element ownership invariant.

#![forbid(unsafe_code)]

use super::wave3_policy::{
   EMOJI_FILTER_CURRENT_SERVER,
   EMOJI_FILTER_ONLY_UNICODE,
};

pub(super) const SCORED_EMOJI_SIZE: usize = 0x50;
pub(super) const RUST_VEC_SIZE: usize = 0x18;
pub(super) const EMOJI_KIND_CUSTOM_NO_GUILD: u64 = 0;
#[cfg(test)]
pub(super) const EMOJI_KIND_CUSTOM_SERVER: u64 = 1;
pub(super) const EMOJI_KIND_UNICODE: u64 = 2;

/// Finite boost added to favorite emoji scores so they always sort ahead of
/// regular autocomplete matches while preserving relative frecency/match order
/// among favorites.
pub(super) const FAV_SCORE_BOOST: f64 = 1_000_000.0;
/// Threshold preventing repeated boosts on already-boosted scores (including
/// small negative scores).
const FAV_BOOST_THRESHOLD: f64 = 500_000.0;

pub(super) const MAX_SCORED_EMOJIS: usize = 16_384;
pub(super) const MAX_FAVORITE_EMOJIS: usize = 4_096;
pub(super) const MAX_EMOJI_NAME_BYTES: usize = 256;
pub(super) const MIN_VALID_PTR: usize = 0x10_000;

/// Returns whether a `ScoredEmoji` with `kind` is retained under `filter_mode`.
#[inline]
pub(super) const fn should_keep_emoji_kind(kind: u64, filter_mode: u8) -> bool {
   match filter_mode {
      EMOJI_FILTER_ONLY_UNICODE => kind == EMOJI_KIND_UNICODE,
      EMOJI_FILTER_CURRENT_SERVER => {
         kind == EMOJI_KIND_UNICODE || kind == EMOJI_KIND_CUSTOM_NO_GUILD
      },
      _ => true,
   }
}

/// Stably partitions `slice` in place so all elements satisfying `keep` move to
/// `slice[..new_len]` and all rejected elements move to `slice[new_len..]`,
/// preserving the relative order of both halves.
///
/// Uses recursive block rotation (`O(n log n)` worst-case time, `O(log n)`
/// stack, zero heap allocation) so every non-`Copy` element keeps exact 1-to-1
/// ownership with zero leaks, double-drops, or aliasing.
pub(super) fn stable_partition_in_place<T>(
   slice: &mut [T],
   mut keep: impl FnMut(&T) -> bool,
) -> usize {
   fn go<T>(s: &mut [T], keep: &mut impl FnMut(&T) -> bool) -> usize {
      match s.len() {
         0 => 0,
         1 => usize::from(keep(&s[0])),
         len => {
            let mid = len / 2;
            let left_kept = go(&mut s[..mid], keep);
            let right_kept = go(&mut s[mid..], keep);
            if left_kept < mid && right_kept > 0 {
               s[left_kept..mid + right_kept].rotate_left(mid - left_kept);
            }
            left_kept + right_kept
         },
      }
   }
   go(slice, &mut keep)
}

/// Idempotently boosts a finite non-boosted favorite emoji score by
/// [`FAV_SCORE_BOOST`]. Returns `true` when `score` was modified.
#[inline]
pub(super) fn boost_score_if_favorite(score: &mut f64, is_fav: bool) -> bool {
   if is_fav && score.is_finite() && *score < FAV_BOOST_THRESHOLD {
      *score += FAV_SCORE_BOOST;
      true
   } else {
      false
   }
}

/// Returns `true` when `name` is non-empty and exactly matches an entry in
/// `favorites`.
#[cfg(test)]
#[inline]
pub(super) fn matches_favorite_name(name: &[u8], favorites: &[&[u8]]) -> bool {
   !name.is_empty() && favorites.contains(&name)
}

/// Matches Unicode favorites by shortcode `name` and custom favorites by
/// decimal snowflake `custom_id` (strictly gated on non-Unicode entries).
pub(super) fn matches_favorite_emoji(
   name: &[u8],
   kind: u64,
   custom_id: u64,
   favorites: &[Vec<u8>],
) -> bool {
   if !name.is_empty() && favorites.iter().any(|f| f.as_slice() == name) {
      return true;
   }
   if kind != EMOJI_KIND_UNICODE && custom_id != 0 {
      let mut buf = [0u8; 20];
      let mut n = custom_id;
      let mut pos = buf.len();
      while n > 0 {
         pos -= 1;
         buf[pos] = b'0' + (n % 10) as u8;
         n /= 10;
      }
      return favorites.iter().any(|f| f.as_slice() == &buf[pos..]);
   }
   false
}

/// Validates a non-empty Discord `RustVec` header `{ cap, ptr, len }`.
#[inline]
pub(super) const fn is_valid_vec_header(
   cap: usize,
   ptr: usize,
   len: usize,
   max_items: usize,
   elem_align: usize,
   elem_size: usize,
) -> bool {
   if len == 0 || len > cap || len > max_items || ptr < MIN_VALID_PTR || elem_align == 0 {
      return false;
   }
   if !ptr.is_multiple_of(elem_align) {
      return false;
   }
   match len.checked_mul(elem_size) {
      Some(bytes) => ptr.checked_add(bytes).is_some(),
      None => false,
   }
}

/// Validates a non-empty Discord `RustString` header `{ cap, ptr, len }`.
#[inline]
pub(super) const fn is_valid_str_header(
   cap: usize,
   ptr: usize,
   len: usize,
   max_bytes: usize,
) -> bool {
   if len == 0 || len > cap || len > max_bytes || ptr < MIN_VALID_PTR {
      return false;
   }
   ptr.checked_add(len).is_some()
}

/// Returns `true` when `State.frecency_settings` is not the `None` niche
/// (`-2`).
#[inline]
pub(super) const fn is_frecency_settings_present(tag: u64) -> bool {
   tag != u64::MAX - 1
}

/// Returns `true` when `Option<Vec<String>>` is not the `None` niche (`-1`).
#[inline]
pub(super) const fn is_option_vec_present(cap: usize) -> bool {
   cap != usize::MAX
}

/// Computes validated `(frecency_tag_addr, favorite_emojis_vec_addr)` strictly
/// from sigscan-discovered offsets. Never falls back to hardcoded offsets.
#[inline]
pub(super) const fn state_favorite_addrs(
   state: usize,
   frec_off: Option<u32>,
   fav_off: Option<u32>,
) -> Option<(usize, usize)> {
   let (Some(frec), Some(fav)) = (frec_off, fav_off) else {
      return None;
   };
   if state < MIN_VALID_PTR || !state.is_multiple_of(8) {
      return None;
   }
   let Some(tag_addr) = state.checked_add(frec as usize) else {
      return None;
   };
   let Some(fav_addr) = state.checked_add(fav as usize) else {
      return None;
   };
   if !tag_addr.is_multiple_of(8) || !fav_addr.is_multiple_of(8) {
      return None;
   }
   if tag_addr.checked_add(8).is_none() || fav_addr.checked_add(RUST_VEC_SIZE).is_none() {
      return None;
   }
   Some((tag_addr, fav_addr))
}

#[inline]
pub(super) const fn can_attach_no_server(sort_rva: Option<u64>, drop_rva: Option<u64>) -> bool {
   sort_rva.is_some() && drop_rva.is_some()
}

#[inline]
pub(super) const fn can_attach_fav_first(
   sort_rva: Option<u64>,
   frec_rva: Option<u64>,
   frec_off: Option<u32>,
   fav_off: Option<u32>,
) -> bool {
   sort_rva.is_some() && frec_rva.is_some() && frec_off.is_some() && fav_off.is_some()
}

#[inline]
pub(super) const fn should_capture_frecency_state(
   policy_on: bool,
   mode: u64,
   state_non_null: bool,
) -> bool {
   policy_on && mode == 0 && state_non_null
}
