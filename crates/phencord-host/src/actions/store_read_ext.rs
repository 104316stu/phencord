//! Guarded `2.0.101686` extension decoders for `StoreUser` (`banner`,
//! `avatar_decoration_asset`) and `StoreChannel` (`icon`,
//! `permission_overwrites`), kept separate from `store_read.rs` to stay well
//! under the 500-line module limit.

use crate::plugins::api::actions::StorePermissionOverwrite;

const MIN_PTR: usize = 0x10000;
const MAX_STR_BYTES: usize = 4096;
const ARC_STR_DATA_OFF: usize = 0x10;
const MAX_PERMISSION_OVERWRITES: usize = 128;
const PERMISSION_OVERWRITE_STRIDE: usize = 0x20;
const USER_BANNER_OFF: usize = 0x50;
const USER_AVATAR_DECORATION_OFF: usize = 0x60;
const AVATAR_DECORATION_ASSET_OFF: usize = 0x20;
const CHANNEL_OVERWRITES_OFF: usize = 0x78;
const CHANNEL_EXT_DM_ICON_OFF: usize = 0x40;

fn is_aligned_usize(ptr: usize) -> bool {
   ptr >= MIN_PTR && ptr.is_multiple_of(std::mem::align_of::<usize>())
}

/// Copies a Discord `Option<Box<str>>` (`{ ptr, len }`, NO `ArcInner` header)
/// with strict non-null, bounds, and UTF-8 guards.
///
/// # Safety
/// `base` must point to an initialized 16-byte `Option<Box<str>>` inside locked
/// `State`.
pub(super) unsafe fn copy_opt_box_str(base: usize) -> Option<String> {
   if !is_aligned_usize(base) {
      return None;
   }
   // SAFETY: Caller guarantees `base` points to `{ ptr, len }` inside locked
   // `State`.
   unsafe {
      let ptr = *(base as *const usize);
      let len = *((base + 8) as *const usize);
      if ptr < MIN_PTR || len == 0 || len > MAX_STR_BYTES || ptr.checked_add(len).is_none() {
         return None;
      }
      let bytes = std::slice::from_raw_parts(ptr as *const u8, len);
      std::str::from_utf8(bytes).ok().map(str::to_owned)
   }
}

/// Copies a strict UTF-8 non-empty `Option<String>` (`{ cap, ptr, len }`,
/// `cap == usize::MAX` niche = `None`).
///
/// # Safety
/// `base` must point to an initialized `{ cap, ptr, len }` inside locked
/// `State`.
pub(super) unsafe fn copy_strict_opt_string(base: usize) -> Option<String> {
   if !is_aligned_usize(base) {
      return None;
   }
   // SAFETY: Caller guarantees `base` points to `{ cap, ptr, len }` inside
   // locked `State`.
   unsafe {
      let cap = *(base as *const usize);
      if cap == usize::MAX {
         return None;
      }
      let ptr = *((base + 8) as *const usize);
      let len = *((base + 16) as *const usize);
      if ptr < MIN_PTR
         || len == 0
         || len > MAX_STR_BYTES
         || len > cap
         || ptr.checked_add(len).is_none()
      {
         return None;
      }
      let bytes = std::slice::from_raw_parts(ptr as *const u8, len);
      std::str::from_utf8(bytes).ok().map(str::to_owned)
   }
}

/// Copies a strict UTF-8 non-empty `Option<Arc<str>>` (`{ arc_ptr, len }`, text
/// at `arc_ptr + 0x10`).
///
/// # Safety
/// `base` must point to an initialized `Option<Arc<str>>` inside locked
/// `State`.
pub(super) unsafe fn copy_strict_arc_str(base: usize) -> Option<String> {
   if !is_aligned_usize(base) {
      return None;
   }
   // SAFETY: Caller guarantees `base` points to `{ arc_ptr, len }` inside
   // locked `State`.
   unsafe {
      let arc = *(base as *const usize);
      let len = *((base + 8) as *const usize);
      let data_ptr = arc.checked_add(ARC_STR_DATA_OFF)?;
      if !is_aligned_usize(arc)
         || len == 0
         || len > MAX_STR_BYTES
         || data_ptr.checked_add(len).is_none()
      {
         return None;
      }
      let bytes = std::slice::from_raw_parts(data_ptr as *const u8, len);
      std::str::from_utf8(bytes).ok().map(str::to_owned)
   }
}

/// Reads `User.banner` (`+0x50`, `Option<Box<str>>`).
///
/// # Safety
/// `entry` must point to a valid `0x90`-byte `UserEntry` inside locked `State`.
pub(super) unsafe fn read_user_banner(entry: usize) -> Option<String> {
   // SAFETY: `User.banner` sits at `+0x50` as `Option<Box<str>>` in
   // `2.0.101686`.
   unsafe { copy_opt_box_str(entry + USER_BANNER_OFF) }
}

/// Reads `User.avatar_decoration_data.asset` (`+0x60 -> +0x20`,
/// `Option<Box<_>>` -> `Option<String>`).
///
/// # Safety
/// `entry` must point to a valid `0x90`-byte `UserEntry` inside locked `State`.
pub(super) unsafe fn read_user_avatar_decoration_asset(entry: usize) -> Option<String> {
   // SAFETY: `User.avatar_decoration_data` sits at `+0x60` as nullable
   // `Box<AvatarDecorationData>` with `asset: Option<String>` at `+0x20`.
   unsafe {
      let dec_ptr = *((entry + USER_AVATAR_DECORATION_OFF) as *const usize);
      if !is_aligned_usize(dec_ptr) {
         return None;
      }
      let asset_addr = dec_ptr.checked_add(AVATAR_DECORATION_ASSET_OFF)?;
      copy_strict_opt_string(asset_addr)
   }
}

/// Reads `Channel.ext_dm.icon` (`ext_dm + 0x40`, `Option<Arc<str>>`).
///
/// # Safety
/// `ext_dm` must be a valid aligned pointer to `DmChannelExt` inside locked
/// `State`.
pub(super) unsafe fn read_channel_dm_icon(ext_dm: usize) -> Option<String> {
   if !is_aligned_usize(ext_dm) {
      return None;
   }
   // SAFETY: `DmChannelExt.icon` sits at `+0x40` as `Option<Arc<str>>` in
   // `2.0.101686`.
   unsafe { copy_strict_arc_str(ext_dm + CHANNEL_EXT_DM_ICON_OFF) }
}

/// Reads `Channel.permission_overwrites` (`+0x78 -> arc + 0x18/+0x20`, stride
/// `0x20`), bounded at `<= 128` entries with strict discriminant and pointer
/// guards.
///
/// # Safety
/// `entry` must point to a valid `Channel` inside locked `State`.
pub(super) unsafe fn read_channel_permission_overwrites(
   entry: usize,
) -> Vec<StorePermissionOverwrite> {
   // SAFETY: `Channel.permission_overwrites` is `Option<Arc<Vec<Overwrite>>>`
   // at `+0x78`, with `ptr` at `arc + 0x18`, `len` at `arc + 0x20`, and element
   // layout `{ id@+0x00, allow@+0x08, deny@+0x10, kind_tag@+0x18,
   // kind_val@+0x19 }` in `2.0.101686`.
   unsafe {
      let arc = *((entry + CHANNEL_OVERWRITES_OFF) as *const usize);
      if !is_aligned_usize(arc) {
         return Vec::new();
      }
      let ptr = *((arc + 0x18) as *const usize);
      let len = *((arc + 0x20) as *const usize);
      if ptr < MIN_PTR
         || !ptr.is_multiple_of(std::mem::align_of::<u64>())
         || len == 0
         || len > MAX_PERMISSION_OVERWRITES
      {
         return Vec::new();
      }
      let Some(span) = len.checked_mul(PERMISSION_OVERWRITE_STRIDE) else {
         return Vec::new();
      };
      if ptr.checked_add(span).is_none() {
         return Vec::new();
      }
      let mut out = Vec::with_capacity(len);
      for i in 0..len {
         let ow = ptr + i * PERMISSION_OVERWRITE_STRIDE;
         let id = *(ow as *const u64);
         let allow = *((ow + 0x08) as *const u64);
         let deny = *((ow + 0x10) as *const u64);
         let kind_tag = *((ow + 0x18) as *const u8);
         let kind_val = *((ow + 0x19) as *const u8);
         if id == 0 || kind_tag > 2 {
            return Vec::new();
         }
         let kind = if kind_tag == 2 { kind_val } else { kind_tag };
         out.push(StorePermissionOverwrite {
            id,
            kind,
            allow,
            deny,
         });
      }
      out
   }
}
