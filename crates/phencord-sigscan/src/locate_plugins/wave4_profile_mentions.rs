//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for `accountPanelServerProfile`:
//! - `view_server_profile_menu_rva` (menu builder referencing both
//!   `"view-server-profile"` and `"view-main-profile"`)
//! - `user_panel_account_trigger_rva` (account panel builder referencing both
//!   `"user-panel-account-trigger"` and `"account-target"`)
//! - `mention_pill_builder_rvas` (monomorphized mention icon builders
//!   referencing `"mention-icon"`, `"mention-guild-icon"`, and
//!   `"game-mention-icon"`)

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
};

use super::{
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_decode::find_closure_vtable,
   wave3b_part2::{
      owner_funcs_all,
      unique_owner_all,
   },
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
      Arch,
      BinaryImage,
      CodeRef,
   },
};

const VIEW_SERVER_PROFILE: &[u8] = b"view-server-profile";
const VIEW_MAIN_PROFILE: &[u8] = b"view-main-profile";
const USER_PANEL_ACCOUNT_TRIGGER: &[u8] = b"user-panel-account-trigger";
const ACCOUNT_TARGET: &[u8] = b"account-target";
const OPEN_PROFILE_VTABLE_SLOT: i64 = 0x190;
const CLICK_VTABLE_SLOTS: [u64; 3] = [0x20, 0x28, 0x30];
const UPDATE_WINDOW_VTABLE_SLOTS: [u64; 4] = [0x18, 0x20, 0x28, 0x30];
const MENTION_ICON: &[u8] = b"mention-icon";
const MENTION_GUILD_ICON: &[u8] = b"mention-guild-icon";
const GAME_MENTION_ICON: &[u8] = b"game-mention-icon";

/// Rodata string VAs and `(&str)` descriptor slots for
/// `accountPanelServerProfile` and `mentionAvatars` locators collected before
/// the shared code-ref scan.
pub(crate) struct Wave4ProfileMentionsAnchors {
   view_server_profile: HashSet<u64>,
   view_main_profile:   HashSet<u64>,
   account_trigger:     HashSet<u64>,
   account_target:      HashSet<u64>,
   mention_icon:        HashSet<u64>,
   mention_guild_icon:  HashSet<u64>,
   game_mention_icon:   HashSet<u64>,
}

impl Wave4ProfileMentionsAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         view_server_profile: direct_and_slots(img, VIEW_SERVER_PROFILE),
         view_main_profile:   direct_and_slots(img, VIEW_MAIN_PROFILE),
         account_trigger:     direct_and_slots(img, USER_PANEL_ACCOUNT_TRIGGER),
         account_target:      direct_and_slots(img, ACCOUNT_TARGET),
         mention_icon:        direct_and_slots(img, MENTION_ICON),
         mention_guild_icon:  direct_and_slots(img, MENTION_GUILD_ICON),
         game_mention_icon:   direct_and_slots(img, GAME_MENTION_ICON),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.view_server_profile);
      out.extend(&self.view_main_profile);
      out.extend(&self.account_trigger);
      out.extend(&self.account_target);
      out.extend(&self.mention_icon);
      out.extend(&self.mention_guild_icon);
      out.extend(&self.game_mention_icon);
   }
}

/// Returns `true` when `bytes` at `va` decode to an indirect x86-64
/// `jmp/call qword ptr [base + slot]` with a non-stack, non-RIP base register
/// and no index register.
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn is_x64_indirect_slot_branch(bytes: &[u8], va: u64, slot: i64) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   let mut dec = Decoder::with_ip(64, bytes, va, DecoderOptions::NONE);
   if !dec.can_decode() {
      return false;
   }
   let insn = dec.decode();
   if insn.is_invalid() || !matches!(insn.mnemonic(), Mnemonic::Jmp | Mnemonic::Call) {
      return false;
   }
   if insn.op0_kind() != OpKind::Memory {
      return false;
   }
   !matches!(
      insn.memory_base(),
      Register::None
         | Register::RIP
         | Register::EIP
         | Register::RSP
         | Register::ESP
         | Register::RBP
         | Register::EBP
   ) && insn.memory_index() == Register::None
      && insn.memory_size().size() == 8
      && insn.memory_displacement64() as i64 == slot
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn is_x64_indirect_slot_branch(_bytes: &[u8], _va: u64, _slot: i64) -> bool {
   false
}

/// Returns `true` when `va` (after following outlined tail thunks) calls a
/// lookup helper and loads or indirectly branches through
/// `[non_stack_reg + 0x190]`.
fn is_open_user_profile_thunk(img: &BinaryImage<'_>, va: u64) -> bool {
   let target = through_outlined(img, va);
   let Some(fr) = img.find_function(target).filter(|fr| fr.start == target) else {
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
         _ if saw_call
            && img.arch == Arch::X64
            && img
               .text
               .slice_at(step.va, step.len as usize)
               .is_some_and(|b| {
                  is_x64_indirect_slot_branch(b, step.va, OPEN_PROFILE_VTABLE_SLOT)
               }) =>
         {
            return true;
         },
         _ => {},
      }
   }
   false
}

/// Follows only pure single-instruction unconditional jump stubs (zero prior
/// instructions that could adjust pointer arguments such as `sret` or `self`).
fn unwrap_pure_jump_stub(img: &BinaryImage<'_>, mut target: u64) -> u64 {
   for _ in 0..3 {
      let Some(range) = img.find_function(target).filter(|fr| fr.start == target) else {
         break;
      };
      let steps = func_decode::decode_func(img, range.start, range.end);
      match steps.first().map(|s| s.op) {
         Some(StepOp::Jump { target: dst })
            if dst != target
               && !(range.start..range.end).contains(&dst)
               && img.find_function(dst).is_some_and(|fr| fr.start == dst) =>
         {
            target = dst;
         },
         _ => break,
      }
   }
   target
}

fn collect_vtable_fns(img: &BinaryImage<'_>, vt: u64, slots: &[u64], out: &mut BTreeSet<u64>) {
   for &off in slots {
      let Some(ptr) = vt.checked_add(off).and_then(|v| img.read_ptr(v)) else {
         continue;
      };
      if !img.find_function(ptr).is_some_and(|fr| fr.start == ptr) {
         continue;
      }
      let target = through_outlined(img, ptr);
      if img
         .find_function(target)
         .is_some_and(|fr| fr.start == target)
      {
         out.insert(target);
      }
   }
}

fn collect_open_drop_pairs(img: &BinaryImage<'_>, handler_va: u64, out: &mut BTreeSet<(u64, u64)>) {
   let Some(h_fr) = img.find_function(handler_va) else {
      return;
   };
   let calls: Vec<u64> = func_decode::decode_func(img, h_fr.start, h_fr.end)
      .into_iter()
      .filter_map(|s| {
         match s.op {
            StepOp::Call { target } => Some(unwrap_pure_jump_stub(img, target)),
            _ => None,
         }
      })
      .collect();
   for pair in calls.windows(2) {
      let open_va = pair[0];
      let drop_va = pair[1];
      if open_va == drop_va || !is_open_user_profile_thunk(img, open_va) {
         continue;
      }
      let Some(d_fr) = img.find_function(drop_va).filter(|fr| fr.start == drop_va) else {
         continue;
      };
      if (0x10..=0x80).contains(&d_fr.end.saturating_sub(d_fr.start)) {
         out.insert((open_va, drop_va));
      }
   }
}

/// Derives `(open_user_profile_va, open_user_profile_drop_va)` uniquely from
/// `view_server_profile_menu` by walking:
/// 1. `menu_fn` -> callees referencing closure vtable (`size` in
///    `0x100..=0x180`, candidate `call_mut` slots `[0x20, 0x28, 0x30]`).
/// 2. candidate `call_mut`s -> callees referencing closure vtable (`size` in
///    `0x10..=0x40`, candidate fn slots `[0x18, 0x20, 0x28, 0x30]`).
/// 3. candidate handlers -> unique adjacent call pair `(open_va, drop_va)`
///    where `open_va` matches [`is_open_user_profile_thunk`] and `drop_va` is a
///    compact drop helper.
pub(crate) fn locate_open_user_profile(
   img: &BinaryImage<'_>,
   menu_fn: (u64, u64),
) -> (Option<u64>, Option<u64>) {
   let mut call_muts = BTreeSet::new();
   for (_, callee) in func_calls(img, menu_fn.0, menu_fn.1) {
      if let Some(vt) = find_closure_vtable(img, through_outlined(img, callee), 0x100..=0x180) {
         collect_vtable_fns(img, vt, &CLICK_VTABLE_SLOTS, &mut call_muts);
      }
   }

   let mut handlers = BTreeSet::new();
   for call_mut_va in call_muts {
      let Some(cm_fr) = img.find_function(call_mut_va) else {
         continue;
      };
      for (_, callee) in func_calls(img, cm_fr.start, cm_fr.end) {
         if let Some(vt) = find_closure_vtable(img, through_outlined(img, callee), 0x10..=0x40) {
            collect_vtable_fns(img, vt, &UPDATE_WINDOW_VTABLE_SLOTS, &mut handlers);
         }
      }
   }

   let mut pairs = BTreeSet::new();
   for handler_va in handlers {
      collect_open_drop_pairs(img, handler_va, &mut pairs);
   }
   if pairs.len() != 1 {
      return (None, None);
   }
   let (open_va, drop_va) = *pairs.iter().next().unwrap();
   (Some(open_va), Some(drop_va))
}

/// Populates `view_server_profile_menu_rva`, `open_user_profile_rva`,
/// `open_user_profile_drop_rva`, `user_panel_account_trigger_rva`, and
/// `mention_pill_builder_rvas` on `out`.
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

   out.mention_pill_builder_rvas = owner_funcs_all(img, all_refs, &[
      &anchors.mention_icon,
      &anchors.mention_guild_icon,
      &anchors.game_mention_icon,
   ])
   .into_iter()
   .map(|(start, _)| img.va_to_rva(start))
   .collect();
}
