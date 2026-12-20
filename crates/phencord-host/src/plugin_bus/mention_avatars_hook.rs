//! Lazy runtime detours and pure-safe helpers for `mentionAvatars`.
//!
//! Verified `2.0.101686` macOS `arm64` target design (see
//! `wave4-mention-avatars-details.md`):
//! - `bounds_overlay_rva` (`0x9332ed8`, `sret`, 1 caller `0x9609c7c`): captures
//!   mention `(kind, id)` into TLS without breaking Discord's bounds overlay.
//! - `div_children_rva` (`0x9dcabcc`, `sret`, called immediately at
//!   `0x9609ca0`): looks up the cached CDN URL with zero blocking I/O and
//!   appends an `ImageElement` via `gpui::build_img_element` +
//!   `gpui::push_child`.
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

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MentionKind {
   User(u64),
   Role(u64),
}

/// Optional sub-function RVAs for `mentionAvatars` detours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct MentionAvatarsTargets {
   pub bounds_overlay_rva:    Option<u64>,
   pub div_children_rva:      Option<u64>,
   pub bind_user_mention_rva: Option<u64>,
}

impl MentionAvatarsTargets {
   /// Builds targets from `sigs`. Pairs `mention_bounds_overlay_rva` and
   /// `mention_div_children_rva` fail-closed because the TLS handoff requires
   /// both hooks together; `bind_user_mention_rva` operates independently.
   pub(super) const fn from_sigs(sigs: &Wave3HookSigs) -> Self {
      let (bounds_overlay_rva, div_children_rva) = match (
         sigs.mention_bounds_overlay_rva,
         sigs.mention_div_children_rva,
      ) {
         (Some(overlay), Some(children)) => (Some(overlay), Some(children)),
         _ => (None, None),
      };
      Self {
         bounds_overlay_rva,
         div_children_rva,
         bind_user_mention_rva: sigs.bind_user_mention_rva,
      }
   }

   pub(super) const fn is_empty(self) -> bool {
      self.bounds_overlay_rva.is_none()
         && self.div_children_rva.is_none()
         && self.bind_user_mention_rva.is_none()
   }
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
/// (`inline` or `static`). Returns `true` when mutated.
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
      lookup_mention_icon_url,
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
      // SAFETY: Verified `sret` ABIs on macOS `arm64` `2.0.101686`;
      // `attach_if_needed` publishes each trampoline via
      // `InlineHook::attach_sret_into` strictly before patching.
      unsafe {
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
         if ORIG_BOUNDS_OVERLAY.load(Ordering::Acquire) != 0 {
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

   unsafe extern "C" fn detour_bounds_overlay(
      sret: *mut c_void,
      id_fn_pair: *const [usize; 2],
      inset: *const [f32; 4],
      app: *mut c_void,
   ) -> *mut c_void {
      // Do not invoke Discord's unverified `id_fn_pair` closure vtable until
      // its exact drop/return ABI is verified live on `2.0.101686`. Clear any
      // stale TLS entry before forwarding untouched.
      PENDING_MENTION.with(|c| c.set(None));
      let tramp = ORIG_BOUNDS_OVERLAY.load(Ordering::Acquire);
      if tramp == 0 {
         return sret;
      }
      // SAFETY: Published by `InlineHook::attach_sret_into` before patching.
      let orig: BoundsOverlayFn = unsafe { std::mem::transmute(tramp) };
      // SAFETY: Forwarding Discord's original arguments unchanged.
      unsafe { orig(sret, id_fn_pair, inset, app) }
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
         if !sret.is_null() {
            let _ = panic::catch_unwind(AssertUnwindSafe(|| {
               if let Some(url) = lookup_mention_icon_url(kind) {
                  if let Some(elem) =
                     crate::gpui::build_img_element(&url, MENTION_AVATAR_PX, MENTION_AVATAR_RADIUS)
                  {
                     // SAFETY: `sret` holds a live `Div` with `children`
                     // (`SmallVec<[AnyElement; 2]>`) at `+0x40`.
                     let _ = unsafe {
                        crate::gpui::push_child(
                           sret.cast::<u8>().add(DIV_CHILDREN_OFF).cast(),
                           elem,
                        )
                     };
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
#[path = "mention_avatars_tests.rs"]
mod tests;
