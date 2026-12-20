//! Lazy runtime detours and pure-safe helpers for `mentionAvatars`.
//!
//! Verified `2.0.101686` macOS `arm64` target design (see
//! `wave4-mention-avatars-details.md`):
//! - `bounds_overlay_rva` (`0x9332ed8`, `sret`, 1 caller `0x9609c7c`): reads
//!   `(kind, id)` directly from `id_fn_pair` (`&Rc<dyn Fn() -> SharedString>`)
//!   only when its vtable strictly matches `user_mention_vtable_rva`
//!   (`0x198ffe48`) or `role_mention_vtable_rva` (`0x198ffe78`), with zero
//!   closure calls and zero allocations.
//! - `div_children_rva` (`0x9dcabcc`, `sret`, called immediately at
//!   `0x9609ca0`): looks up the cached CDN URL with zero blocking I/O, prepends
//!   an `ImageElement` via `gpui::push_child` + `SmallVec` `rotate_right(1)`,
//!   and sets `Flex` + `Row` + `AlignCenter` + `4px` gap via `div_style_mut`.
//! - `bind_user_mention_rva` (`0x66ee764` chat `message-content` binder,
//!   `sret`, 1 caller `0x65e208c`): strips a single leading `'@'` on rendered
//!   user-mention `SharedString` (`[node + 0x48]`) when `showAtSymbol == false`
//!   without touching `<@id>`.
//!
//! No hardcoded RVAs are embedded; targets are populated from cross-OS sigscan
//! (`Wave3HookSigs`). Non-macOS-arm64 builds skip cleanly with zero ABI
//! assumptions and zero warnings.

use phencord_sigscan::Wave3HookSigs;

use super::{
   mention_avatars_cache,
   retry::SyncOutcome,
   wave3_hooks::Wave3InstallSummary,
   wave3_policy::{
      POLICY_MENTION_AVATARS,
      is_policy_enabled,
      mention_avatars_show_role_icons,
   },
};

#[cfg(test)]
const USER_MENTION_PREFIX: &str = "user-mention:";
#[cfg(test)]
const ROLE_MENTION_PREFIX: &str = "role-mention:";
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
const SHARED_STR_MAX_INLINE: u8 = 23;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
const SHARED_STR_STATIC: u8 = 0x18;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
const SHARED_STR_ARC: u8 = 0x19;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
const RC_CAPTURE_ID_OFF: usize = 0x10;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
const SMALLVEC_INLINE_CAP: usize = 2;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
const SMALLVEC_TAG_OFF: usize = 0x40;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
const ANY_ELEMENT_BYTES: usize = 32;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
const MAX_SMALLVEC_CHILDREN: usize = 1024;

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MentionKind {
   User(u64),
   Role(u64),
}

/// Optional sub-function RVAs and closure vtables for `mentionAvatars`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct MentionAvatarsTargets {
   pub bounds_overlay_rva:      Option<u64>,
   pub div_children_rva:        Option<u64>,
   pub bind_user_mention_rva:   Option<u64>,
   pub user_mention_vtable_rva: Option<u64>,
   pub role_mention_vtable_rva: Option<u64>,
}

impl MentionAvatarsTargets {
   /// Builds targets from `sigs`. Gates `bounds_overlay_rva` and
   /// `div_children_rva` together on `user_mention_vtable_rva` so hooks only
   /// attach when strict vtable matching is available; `bind_user_mention_rva`
   /// operates independently.
   pub(super) const fn from_sigs(sigs: &Wave3HookSigs) -> Self {
      let (bounds_overlay_rva, div_children_rva, user_mention_vtable_rva, role_mention_vtable_rva) =
         match (
            sigs.mention_bounds_overlay_rva,
            sigs.mention_div_children_rva,
            sigs.user_mention_vtable_rva,
         ) {
            (Some(overlay), Some(children), Some(user_vtbl)) => {
               (
                  Some(overlay),
                  Some(children),
                  Some(user_vtbl),
                  sigs.role_mention_vtable_rva,
               )
            },
            _ => (None, None, None, None),
         };
      Self {
         bounds_overlay_rva,
         div_children_rva,
         bind_user_mention_rva: sigs.bind_user_mention_rva,
         user_mention_vtable_rva,
         role_mention_vtable_rva,
      }
   }

   pub(super) const fn is_empty(self) -> bool {
      self.bounds_overlay_rva.is_none()
         && self.div_children_rva.is_none()
         && self.bind_user_mention_rva.is_none()
         && self.user_mention_vtable_rva.is_none()
         && self.role_mention_vtable_rva.is_none()
   }
}

/// Reads `(kind, id)` directly from `&Rc<dyn Fn() -> SharedString>`
/// (`[rc_inner, vtable]`) when `vtable` strictly equals a verified
/// `size == 8, align == 8` mention closure vtable. Returns `None` without
/// touching `rc_inner + 0x10` for unknown vtables (`@everyone`, channel, etc.).
///
/// # Safety
/// When non-null and aligned, `id_fn_pair` must be readable for `[usize; 2]`;
/// when `vtable` matches non-zero `user_vtbl`/`role_vtbl`, `rc_inner` must be a
/// valid `RcInner<u64>` readable at `+0x10`.
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
pub(super) unsafe fn extract_mention_from_rc_pair(
   id_fn_pair: *const [usize; 2],
   user_vtbl: usize,
   role_vtbl: usize,
) -> Option<MentionKind> {
   if id_fn_pair.is_null() || !id_fn_pair.is_aligned() || (user_vtbl == 0 && role_vtbl == 0) {
      return None;
   }
   // SAFETY: Caller guarantees non-null aligned `id_fn_pair` holds `[usize;
   // 2]`.
   let [rc_inner, vtbl] = unsafe { id_fn_pair.read() };
   if rc_inner == 0 || !rc_inner.is_multiple_of(8) || vtbl == 0 {
      return None;
   }
   let is_user = user_vtbl != 0 && vtbl == user_vtbl;
   let is_role = !is_user && role_vtbl != 0 && vtbl == role_vtbl;
   if !is_user && !is_role {
      return None;
   }
   // SAFETY: `vtbl` matched a verified `size == 8, align == 8` closure vtable,
   // so `rc_inner + 0x10` holds the captured `u64` snowflake ID.
   let id = unsafe {
      (rc_inner as *const u8)
         .add(RC_CAPTURE_ID_OFF)
         .cast::<u64>()
         .read()
   };
   if id == 0 {
      return None;
   }
   Some(if is_user {
      MentionKind::User(id)
   } else {
      MentionKind::Role(id)
   })
}

/// Rotates the last pushed element of a `SmallVec<[AnyElement; 2]>` to index
/// `0` (`[Child #0, ..., New] -> [New, Child #0, ...]`).
///
/// # Safety
/// `smallvec_ptr` must point to a live `SmallVec<[AnyElement; 2]>` with
/// `0x20`-byte elements and tag/cap at `+0x40`.
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
pub(super) unsafe fn rotate_smallvec_last_to_front(smallvec_ptr: *mut u8) -> bool {
   if smallvec_ptr.is_null() {
      return false;
   }
   // SAFETY: Caller guarantees `smallvec_ptr` holds `cap_or_len` at `+0x40`.
   let tag = unsafe {
      smallvec_ptr
         .add(SMALLVEC_TAG_OFF)
         .cast::<usize>()
         .read_unaligned()
   };
   if tag <= SMALLVEC_INLINE_CAP {
      if tag < 2 {
         return tag == 1;
      }
      // SAFETY: `tag == 2` means both inline `[u8; 32]` slots are initialized.
      let slice = unsafe {
         std::slice::from_raw_parts_mut(smallvec_ptr.cast::<[u8; ANY_ELEMENT_BYTES]>(), tag)
      };
      slice.rotate_right(1);
      return true;
   }
   // SAFETY: `tag > 2` means spilled `(data, len)` at `+0x00`/`+0x08`,
   // `cap = tag` at `+0x40`.
   let (data, len) = unsafe {
      (
         smallvec_ptr.cast::<*mut u8>().read_unaligned(),
         smallvec_ptr.add(8).cast::<usize>().read_unaligned(),
      )
   };
   if data.is_null()
      || !(data as usize).is_multiple_of(8)
      || len < 2
      || len > tag
      || len > MAX_SMALLVEC_CHILDREN
   {
      return false;
   }
   // SAFETY: `data` is non-null, aligned, and holds `len` initialized `[u8;
   // 32]` elements bounded by `cap = tag` and `MAX_SMALLVEC_CHILDREN`.
   let slice =
      unsafe { std::slice::from_raw_parts_mut(data.cast::<[u8; ANY_ELEMENT_BYTES]>(), len) };
   slice.rotate_right(1);
   true
}

/// Parses `"user-mention:<snowflake>"` or `"role-mention:<snowflake>"`,
/// rejecting `"everyone"`, `"0"`, channel mentions, and malformed IDs.
#[cfg(test)]
pub(super) fn parse_mention_id(raw: &str) -> Option<MentionKind> {
   if let Some(rest) = raw.strip_prefix(USER_MENTION_PREFIX) {
      let id = rest.parse::<u64>().ok().filter(|&v| v != 0)?;
      return Some(MentionKind::User(id));
   }
   if let Some(rest) = raw.strip_prefix(ROLE_MENTION_PREFIX) {
      let id = rest.parse::<u64>().ok().filter(|&v| v != 0)?;
      return Some(MentionKind::Role(id));
   }
   None
}

/// Strips at most one leading `'@'` character from `text`.
#[cfg(test)]
#[inline]
pub(super) fn strip_leading_at(text: &str) -> &str {
   text.strip_prefix('@').unwrap_or(text)
}

/// Strips a single leading `'@'` byte in place inside an inline 24-byte
/// `gpui::SharedString` (`tag <= 0x17`). Leaves `Static` (`0x18`), `Arc<str>`
/// (`0x19`), `None` (`0xFF`), empty strings, and non-`'@'` strings untouched
/// with zero allocation.
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
pub(super) fn strip_leading_at_in_shared_string(ss: &mut [u8; 24]) -> bool {
   let tag = ss[0];
   if tag > 0 && tag <= SHARED_STR_MAX_INLINE {
      let len = usize::from(tag);
      if ss[1] != b'@' {
         return false;
      }
      ss.copy_within(2..=len, 1);
      ss[len] = 0;
      ss[0] = tag - 1;
      return true;
   }
   false
}

/// Strips a single leading `'@'` byte from a live `gpui::SharedString` pointer
/// (`inline`, `static`, or `arc`). Returns `true` when mutated.
///
/// # Safety
/// `ss` must point to a valid, uniquely writable 24-byte `gpui::SharedString`.
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
pub(super) unsafe fn strip_leading_at_shared_ptr(ss: *mut [u8; 24]) -> bool {
   if ss.is_null() {
      return false;
   }
   // SAFETY: Caller guarantees `ss` points to a writable 24-byte
   // `gpui::SharedString`.
   let raw = unsafe { &mut *ss };
   let tag = raw[0];
   if tag > 0 && tag <= SHARED_STR_MAX_INLINE {
      return strip_leading_at_in_shared_string(raw);
   }
   if tag == SHARED_STR_STATIC {
      let ptr = usize::from_ne_bytes(raw[8..16].try_into().unwrap_or([0; 8]));
      let len = usize::from_ne_bytes(raw[16..24].try_into().unwrap_or([0; 8]));
      if ptr == 0 || len == 0 || len > 1024 * 1024 {
         return false;
      }
      // SAFETY: `tag == 0x18` marks `Static(&'static str)` with valid
      // `[ptr..ptr + len]` bytes.
      let first = unsafe { *(ptr as *const u8) };
      if first != b'@' {
         return false;
      }
      let next_ptr = ptr.wrapping_add(1);
      let next_len = len - 1;
      raw[8..16].copy_from_slice(&next_ptr.to_ne_bytes());
      raw[16..24].copy_from_slice(&next_len.to_ne_bytes());
      return true;
   }
   if tag == SHARED_STR_ARC {
      let inner = usize::from_ne_bytes(raw[8..16].try_into().unwrap_or([0; 8]));
      let len = usize::from_ne_bytes(raw[16..24].try_into().unwrap_or([0; 8]));
      if inner < 0x10000 || !inner.is_multiple_of(8) || len == 0 || len > 1024 * 1024 {
         return false;
      }
      // SAFETY: `tag == 0x19` marks an owned `ArcInner<str>` with 16-byte
      // refcount header followed by `len` UTF-8 bytes.
      let bytes = unsafe { std::slice::from_raw_parts((inner + 16) as *const u8, len) };
      if bytes.first() != Some(&b'@') {
         return false;
      }
      let Ok(stripped) = std::str::from_utf8(&bytes[1..]) else {
         return false;
      };
      // Build replacement strictly before dropping the old `Arc<str>` so
      // allocation failure fails closed leaving `ss` untouched.
      let Some(replacement) = crate::ui_tap::owned_shared_string(stripped) else {
         return false;
      };
      // SAFETY: `ss` holds an owned `SharedString::ARC` and `replacement` is
      // a fully initialized 24-byte `SharedString`.
      unsafe {
         crate::ui_tap::drop_shared_string(ss.cast());
         std::ptr::copy_nonoverlapping((&raw const replacement).cast::<u8>(), ss.cast::<u8>(), 24);
      }
      return true;
   }
   false
}

/// Looks up the cached icon URL for `kind` while `POLICY_MENTION_AVATARS` is
/// active. Zero blocking I/O.
#[cfg_attr(
   not(any(test, all(target_os = "macos", target_arch = "aarch64"))),
   allow(dead_code)
)]
pub(super) fn lookup_mention_icon_url(kind: MentionKind) -> Option<String> {
   if !is_policy_enabled(POLICY_MENTION_AVATARS) {
      return None;
   }
   match kind {
      MentionKind::User(id) => mention_avatars_cache::lookup_user_avatar(id),
      MentionKind::Role(id) => {
         if mention_avatars_show_role_icons() {
            mention_avatars_cache::lookup_role_icon(id)
         } else {
            None
         }
      },
   }
}

/// Lazily attaches `mentionAvatars` detours when `attach_all ||
/// is_policy_enabled(POLICY_MENTION_AVATARS)`.
///
/// # Safety
/// Every `Some(rva)` in `targets` must point to the matching validated Discord
/// Phoenix function entry in the image loaded at `base_live`.
pub(super) unsafe fn sync_mention_avatars_hooks(
   base_live: usize,
   targets: MentionAvatarsTargets,
   attach_all: bool,
   outcome: &mut SyncOutcome,
   summary: &mut Wave3InstallSummary,
) {
   if !attach_all && !is_policy_enabled(POLICY_MENTION_AVATARS) {
      return;
   }
   if targets.is_empty() {
      summary.skipped += 1;
      return;
   }
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      // SAFETY: Delegated to macOS arm64 ABI-verified installer.
      unsafe { arm64::sync_hooks(base_live, targets, outcome, summary) };
   }
   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      let _ = (base_live, outcome);
      summary.skipped += usize::from(targets.bounds_overlay_rva.is_some())
         + usize::from(targets.div_children_rva.is_some())
         + usize::from(targets.bind_user_mention_rva.is_some());
   }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod arm64 {
   use std::{
      cell::Cell,
      ffi::c_void,
      panic::{
         self,
         AssertUnwindSafe,
      },
      sync::atomic::{
         AtomicUsize,
         Ordering,
      },
   };

   use super::{
      MentionAvatarsTargets,
      MentionKind,
      extract_mention_from_rc_pair,
      lookup_mention_icon_url,
      rotate_smallvec_last_to_front,
      strip_leading_at_shared_ptr,
   };
   use crate::plugin_bus::{
      retry::SyncOutcome,
      wave3_hooks::{
         Wave3InstallSummary,
         attach_if_needed,
      },
      wave3_policy::{
         POLICY_MENTION_AVATARS,
         is_policy_enabled,
         mention_avatars_show_at,
      },
   };

   const INLINE_NODE_TAG_OFF: usize = 0x40;
   const INLINE_NODE_TEXT_OFF: usize = 0x48;
   const DIV_CHILDREN_OFF: usize = 0x40;
   const MENTION_AVATAR_PX: f32 = 16.0;
   const MENTION_AVATAR_RADIUS: f32 = 8.0;
   const MENTION_AVATAR_GAP_PX: f32 = 4.0;

   static USER_MENTION_VTABLE: AtomicUsize = AtomicUsize::new(0);
   static ROLE_MENTION_VTABLE: AtomicUsize = AtomicUsize::new(0);
   static ORIG_BOUNDS_OVERLAY: AtomicUsize = AtomicUsize::new(0);
   static ORIG_DIV_CHILDREN: AtomicUsize = AtomicUsize::new(0);
   static ORIG_BIND_USER_MENTION: AtomicUsize = AtomicUsize::new(0);

   thread_local! {
      static PENDING_MENTION: Cell<Option<MentionKind>> = const { Cell::new(None) };
   }

   type BoundsOverlayFn = unsafe extern "C" fn(
      *mut c_void,
      *const [usize; 2],
      *const [f32; 4],
      *mut c_void,
   ) -> *mut c_void;
   type DivChildrenFn = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void;
   type BindUserMentionFn = unsafe extern "C" fn(*mut c_void, *mut u8, u64) -> *mut c_void;

   pub(super) unsafe fn sync_hooks(
      base_live: usize,
      targets: MentionAvatarsTargets,
      outcome: &mut SyncOutcome,
      summary: &mut Wave3InstallSummary,
   ) {
      let user_vtbl = targets
         .user_mention_vtable_rva
         .and_then(|rva| usize::try_from(rva).ok())
         .and_then(|rva| base_live.checked_add(rva))
         .unwrap_or(0);
      let role_vtbl = targets
         .role_mention_vtable_rva
         .and_then(|rva| usize::try_from(rva).ok())
         .and_then(|rva| base_live.checked_add(rva))
         .unwrap_or(0);
      // SAFETY: Verified `sret` ABIs on macOS `arm64` `2.0.101686`; vtable
      // addresses are published with `Release` before attaching
      // `bounds_overlay`, and `div_children` (consumer) is attached strictly
      // before `bounds_overlay` (producer) so `PENDING_MENTION` can never go
      // undrained during a partial-attach retry window.
      unsafe {
         if user_vtbl != 0
            && targets.bounds_overlay_rva.is_some()
            && targets.div_children_rva.is_some()
         {
            USER_MENTION_VTABLE.store(user_vtbl, Ordering::Release);
            ROLE_MENTION_VTABLE.store(role_vtbl, Ordering::Release);
            attach_if_needed(
               summary,
               true,
               base_live,
               targets.div_children_rva,
               detour_div_children as *const () as usize,
               &ORIG_DIV_CHILDREN,
               true,
               outcome,
            );
            if ORIG_DIV_CHILDREN.load(Ordering::Acquire) != 0 {
               attach_if_needed(
                  summary,
                  true,
                  base_live,
                  targets.bounds_overlay_rva,
                  detour_bounds_overlay as *const () as usize,
                  &ORIG_BOUNDS_OVERLAY,
                  true,
                  outcome,
               );
            }
         }
         attach_if_needed(
            summary,
            true,
            base_live,
            targets.bind_user_mention_rva,
            detour_bind_user_mention as *const () as usize,
            &ORIG_BIND_USER_MENTION,
            true,
            outcome,
         );
      }
   }

   unsafe fn prepend_any_element(smallvec_ptr: *mut u8, elem: crate::gpui::RawAnyElement) -> bool {
      if smallvec_ptr.is_null() {
         return false;
      }
      // SAFETY: `smallvec_ptr` is `Div::children` (`SmallVec<[AnyElement;
      // 2]>`); Discord's `push_child` handles any `2 -> 3` inline-to-heap
      // spill.
      if !unsafe { crate::gpui::push_child(smallvec_ptr.cast(), elem) } {
         return false;
      }
      // SAFETY: `push_child` left `smallvec_ptr` initialized with >= 1 element.
      unsafe { rotate_smallvec_last_to_front(smallvec_ptr) }
   }

   unsafe extern "C" fn detour_bounds_overlay(
      sret: *mut c_void,
      id_fn_pair: *const [usize; 2],
      inset: *const [f32; 4],
      app: *mut c_void,
   ) -> *mut c_void {
      let mention = if is_policy_enabled(POLICY_MENTION_AVATARS) {
         let user_vtbl = USER_MENTION_VTABLE.load(Ordering::Acquire);
         let role_vtbl = ROLE_MENTION_VTABLE.load(Ordering::Acquire);
         // SAFETY: `x0` is `&Rc<dyn Fn() -> SharedString>`; vtable pointers
         // were published with `Release` before attaching this detour.
         unsafe { extract_mention_from_rc_pair(id_fn_pair, user_vtbl, role_vtbl) }
      } else {
         None
      };
      PENDING_MENTION.with(|c| c.set(None));
      let tramp = ORIG_BOUNDS_OVERLAY.load(Ordering::Acquire);
      if tramp == 0 {
         return sret;
      }
      // SAFETY: Published by `InlineHook::attach_sret_into` before patching.
      let orig: BoundsOverlayFn = unsafe { std::mem::transmute(tramp) };
      // SAFETY: Forwarding Discord's original arguments unchanged.
      let ret = unsafe { orig(sret, id_fn_pair, inset, app) };
      // Arm `PENDING_MENTION` strictly after `orig` returns so no nested
      // `Div::children` call inside `bounds_overlay` consumes it.
      PENDING_MENTION.with(|c| c.set(mention));
      ret
   }

   unsafe extern "C" fn detour_div_children(
      sret: *mut c_void,
      div: *mut c_void,
      opt_elem: *mut c_void,
   ) -> *mut c_void {
      let pending = PENDING_MENTION.with(|c| c.replace(None));
      let tramp = ORIG_DIV_CHILDREN.load(Ordering::Acquire);
      if tramp == 0 {
         return sret;
      }
      // SAFETY: Published by `InlineHook::attach_sret_into` before patching.
      let orig: DivChildrenFn = unsafe { std::mem::transmute(tramp) };
      // SAFETY: Forwarding Discord's original arguments unchanged.
      let ret = unsafe { orig(sret, div, opt_elem) };
      if let Some(kind) = pending {
         if !sret.is_null() && crate::gpui::supports_img_child() {
            let _ = panic::catch_unwind(AssertUnwindSafe(|| {
               if let Some(url) = lookup_mention_icon_url(kind) {
                  if let Some(elem) =
                     crate::gpui::build_img_element(&url, MENTION_AVATAR_PX, MENTION_AVATAR_RADIUS)
                  {
                     // SAFETY: `sret` holds a live `Div` with `children` at
                     // `+0x40` and initialized `Interactivity` (`div_style_mut`
                     // verified at `0xa8a945c` on `2.0.101686`).
                     unsafe {
                        if prepend_any_element(sret.cast::<u8>().add(DIV_CHILDREN_OFF), elem) {
                           let _ =
                              crate::gpui::style_div_inline_row(sret.cast(), MENTION_AVATAR_GAP_PX);
                        }
                     }
                  }
               }
            }));
         }
      }
      ret
   }

   unsafe extern "C" fn detour_bind_user_mention(
      sret: *mut c_void,
      node: *mut u8,
      user_id: u64,
   ) -> *mut c_void {
      if is_policy_enabled(POLICY_MENTION_AVATARS) && !mention_avatars_show_at() && !node.is_null()
      {
         let _ = panic::catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: On macOS `arm64` `2.0.101686`, `bind_user_mention`
            // receives an initialized `0xa8`-byte `InlineNode` with text tag
            // at `+0x40` and `SharedString` at `+0x48`.
            unsafe {
               if *node.add(INLINE_NODE_TAG_OFF) == 0 {
                  let _ = strip_leading_at_shared_ptr(node.add(INLINE_NODE_TEXT_OFF).cast());
               }
            }
         }));
      }
      let tramp = ORIG_BIND_USER_MENTION.load(Ordering::Acquire);
      if tramp == 0 {
         return sret;
      }
      // SAFETY: Published by `InlineHook::attach_sret_into` before patching.
      let orig: BindUserMentionFn = unsafe { std::mem::transmute(tramp) };
      // SAFETY: Forwarding Discord's original arguments unchanged.
      unsafe { orig(sret, node, user_id) }
   }
}

#[cfg(test)]
pub(super) fn sync_mention_avatars_for_tests(
   targets: MentionAvatarsTargets,
   attach_all: bool,
) -> Wave3InstallSummary {
   let mut outcome = SyncOutcome::default();
   let mut summary = Wave3InstallSummary::default();
   // SAFETY: Caller passes either `attach_all = false` with policy off or empty
   // targets, so `base_live = 0` is never dereferenced or patched.
   unsafe { sync_mention_avatars_hooks(0, targets, attach_all, &mut outcome, &mut summary) };
   summary
}

#[cfg(test)]
pub(super) fn strip_arc_at_for_tests(s: &str) -> Option<String> {
   let ss = crate::ui_tap::owned_shared_string(s)?;
   // SAFETY: `ss` is a freshly allocated owned `SharedString` (inline or ARC).
   let mut raw = unsafe { std::mem::transmute::<crate::gpui::SharedString, [u8; 24]>(ss) };
   // SAFETY: `raw` owns the `SharedString` built above.
   let mutated = unsafe { strip_leading_at_shared_ptr(&raw mut raw) };
   let result = if mutated {
      let tag = raw[0];
      if tag > 0 && tag <= SHARED_STR_MAX_INLINE {
         std::str::from_utf8(&raw[1..=usize::from(tag)])
            .ok()
            .map(str::to_owned)
      } else if tag == SHARED_STR_ARC {
         let inner = usize::from_ne_bytes(raw[8..16].try_into().unwrap_or([0; 8]));
         let len = usize::from_ne_bytes(raw[16..24].try_into().unwrap_or([0; 8]));
         // SAFETY: `tag == 0x19` points to our owned `ArcInner<str>`.
         let bytes = unsafe { std::slice::from_raw_parts((inner + 16) as *const u8, len) };
         std::str::from_utf8(bytes).ok().map(str::to_owned)
      } else {
         None
      }
   } else {
      None
   };
   // SAFETY: Releasing the owned `SharedString` once so tests assert zero
   // leaks and zero double-frees.
   unsafe { crate::ui_tap::drop_shared_string(raw.as_mut_ptr()) };
   result
}

#[cfg(test)]
pub(super) fn strip_static_at_for_tests(s: &'static str) -> Option<(usize, usize)> {
   let mut raw = [0u8; 24];
   raw[0] = SHARED_STR_STATIC;
   raw[8..16].copy_from_slice(&(s.as_ptr() as usize).to_ne_bytes());
   raw[16..24].copy_from_slice(&s.len().to_ne_bytes());
   // SAFETY: `raw` is a valid stack-owned 24-byte `SharedString::Static`.
   if !unsafe { strip_leading_at_shared_ptr(&raw mut raw) } {
      return None;
   }
   let ptr = usize::from_ne_bytes(raw[8..16].try_into().unwrap_or([0; 8]));
   let len = usize::from_ne_bytes(raw[16..24].try_into().unwrap_or([0; 8]));
   Some((ptr, len))
}

#[cfg(test)]
pub(super) fn extract_mention_for_tests(
   pair: Option<&[usize; 2]>,
   user_vtbl: usize,
   role_vtbl: usize,
) -> Option<MentionKind> {
   let ptr = pair.map_or(std::ptr::null(), |p| p as *const [usize; 2]);
   // SAFETY: Callers supply either `None` (null) or a valid aligned stack pair
   // matching the selected vtable (`RcInner<u64>` when matching).
   unsafe { extract_mention_from_rc_pair(ptr, user_vtbl, role_vtbl) }
}

#[cfg(test)]
pub(super) fn rotate_smallvec_for_tests(sv: &mut [usize; 9]) -> bool {
   // SAFETY: `[usize; 9]` is 72 bytes (`0x48`), 8-byte aligned, matching
   // `SmallVec<[AnyElement; 2]>` layout.
   unsafe { rotate_smallvec_last_to_front(sv.as_mut_ptr().cast()) }
}

#[cfg(test)]
#[path = "mention_avatars_tests.rs"]
mod tests;
