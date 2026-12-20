//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for `accountPanelServerProfile`:
//! - `view_server_profile_menu_rva` (menu builder referencing both
//!   `"view-server-profile"` and `"view-main-profile"`)
//! - `user_panel_account_trigger_rva` (account panel builder referencing both
//!   `"user-panel-account-trigger"` and `"account-target"`)

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
};

use super::{
   composer_decode::read_ptr,
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_decode::find_closure_vtable,
   wave3b_part2::unique_owner_all,
};
use crate::{
   func_decode::{
      self,
      StepOp,
      func_calls,
      is_stack_reg,
      through_outlined,
   },
   image::{
      BinaryImage,
      CodeRef,
   },
};

const VIEW_SERVER_PROFILE: &[u8] = b"view-server-profile";
const VIEW_MAIN_PROFILE: &[u8] = b"view-main-profile";
const USER_PANEL_ACCOUNT_TRIGGER: &[u8] = b"user-panel-account-trigger";
const ACCOUNT_TARGET: &[u8] = b"account-target";
const OPEN_PROFILE_VTABLE_SLOT: i64 = 0x190;

/// Rodata string VAs and `(&str)` descriptor slots for
/// `accountPanelServerProfile` locators collected before the shared code-ref
/// scan.
pub(crate) struct Wave4ProfileMentionsAnchors {
   view_server_profile: HashSet<u64>,
   view_main_profile:   HashSet<u64>,
   account_trigger:     HashSet<u64>,
   account_target:      HashSet<u64>,
}

impl Wave4ProfileMentionsAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         view_server_profile: direct_and_slots(img, VIEW_SERVER_PROFILE),
         view_main_profile:   direct_and_slots(img, VIEW_MAIN_PROFILE),
         account_trigger:     direct_and_slots(img, USER_PANEL_ACCOUNT_TRIGGER),
         account_target:      direct_and_slots(img, ACCOUNT_TARGET),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.view_server_profile);
      out.extend(&self.view_main_profile);
      out.extend(&self.account_trigger);
      out.extend(&self.account_target);
   }
}

/// Returns `true` when `va` (after following outlined tail thunks) calls a
/// lookup helper and loads a function pointer from `[non_stack_reg + 0x190]`.
fn is_open_user_profile_thunk(img: &BinaryImage<'_>, va: u64) -> bool {
   let target = through_outlined(img, va);
   let Some(fr) = img.find_function(target) else {
      return false;
   };
   if !(0x28..=0x140).contains(&fr.end.saturating_sub(fr.start)) {
      return false;
   }
   let mut saw_call = false;
   for step in func_decode::decode_func(img, fr.start, fr.end) {
      match step.op {
         StepOp::Call { .. } => saw_call = true,
         StepOp::Load {
            base,
            offset: OPEN_PROFILE_VTABLE_SLOT,
            size: 8,
            ..
         } if saw_call && !is_stack_reg(img.arch, base) => return true,
         _ => {},
      }
   }
   false
}

/// Derives `(open_user_profile_va, open_user_profile_drop_va)` uniquely from
/// `view_server_profile_menu` by walking:
/// 1. `menu_fn` -> unique callee referencing closure vtable (`size` in
///    `0x100..=0x180`, `call_mut` at `+0x20`).
/// 2. `call_mut` -> unique callee referencing closure vtable (`size` in
///    `0x10..=0x40`, `call_once` at `+0x18`).
/// 3. `handler` (`through_outlined(call_once)`) -> unique adjacent call pair
///    `(open_va, drop_va)` where `open_va` matches
///    [`is_open_user_profile_thunk`] and `drop_va` is a compact drop helper.
pub(crate) fn locate_open_user_profile(
   img: &BinaryImage<'_>,
   menu_fn: (u64, u64),
) -> (Option<u64>, Option<u64>) {
   let mut call_muts = BTreeSet::new();
   for (_, callee) in func_calls(img, menu_fn.0, menu_fn.1) {
      if let Some(vt) = find_closure_vtable(img, through_outlined(img, callee), 0x100..=0x180) {
         if let Some(call_mut) = vt.checked_add(32).and_then(|v| read_ptr(img, v)) {
            call_muts.insert(through_outlined(img, call_mut));
         }
      }
   }
   if call_muts.len() != 1 {
      return (None, None);
   }
   let call_mut_va = *call_muts.iter().next().unwrap();
   let Some(cm_fr) = img.find_function(call_mut_va) else {
      return (None, None);
   };

   let mut handlers = BTreeSet::new();
   for (_, callee) in func_calls(img, cm_fr.start, cm_fr.end) {
      if let Some(vt) = find_closure_vtable(img, through_outlined(img, callee), 0x10..=0x40) {
         if let Some(call_once) = vt.checked_add(24).and_then(|v| read_ptr(img, v)) {
            handlers.insert(through_outlined(img, call_once));
         }
      }
   }
   if handlers.len() != 1 {
      return (None, None);
   }
   let handler_va = *handlers.iter().next().unwrap();
   let Some(h_fr) = img.find_function(handler_va) else {
      return (None, None);
   };

   let calls = func_calls(img, h_fr.start, h_fr.end);
   let mut pairs = BTreeSet::new();
   for pair in calls.windows(2) {
      let open_va = pair[0].1;
      let drop_va = pair[1].1;
      if open_va == drop_va || !is_open_user_profile_thunk(img, open_va) {
         continue;
      }
      let Some(d_fr) = img.find_function(through_outlined(img, drop_va)) else {
         continue;
      };
      if (0x10..=0x80).contains(&d_fr.end.saturating_sub(d_fr.start)) {
         pairs.insert((open_va, drop_va));
      }
   }
   if pairs.len() != 1 {
      return (None, None);
   }
   let (open_va, drop_va) = *pairs.iter().next().unwrap();
   (Some(open_va), Some(drop_va))
}

/// Populates `view_server_profile_menu_rva`, `open_user_profile_rva`,
/// `open_user_profile_drop_rva`, and `user_panel_account_trigger_rva` on `out`.
pub(crate) fn populate_wave4_profile_mentions(
   img: &BinaryImage<'_>,
   anchors: &Wave4ProfileMentionsAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   let menu_fn = unique_owner_all(img, all_refs, &[
      &anchors.view_server_profile,
      &anchors.view_main_profile,
   ]);
   out.view_server_profile_menu_rva = menu_fn.map(|(start, _)| img.va_to_rva(start));
   if let Some(mf) = menu_fn {
      let (open_va, drop_va) = locate_open_user_profile(img, mf);
      out.open_user_profile_rva = open_va.map(|va| img.va_to_rva(va));
      out.open_user_profile_drop_rva = drop_va.map(|va| img.va_to_rva(va));
   }

   out.user_panel_account_trigger_rva = unique_owner_all(img, all_refs, &[
      &anchors.account_trigger,
      &anchors.account_target,
   ])
   .map(|(start, _)| img.va_to_rva(start));
}
