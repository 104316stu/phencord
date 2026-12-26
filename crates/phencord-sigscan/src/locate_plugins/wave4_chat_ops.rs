//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for `ChatPaneOps` (`messageClickActions`):
//! - `chat_pane_ops_typeid_rva` (`TypeId::of::<ChatPaneOps>()`)
//! - `chat_pane_ops_get_rva` (`App::try_global::<ChatPaneOps>`)
//! - `chat_pane_reply_rva` (`ChatPaneOps` slot `+0x00` Reply handler)
//! - `chat_pane_edit_rva` (`ChatPaneOps` slot `+0x10` Edit handler)

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
};

use super::{
   composer_decode::{
      Func,
      size,
   },
   wave3::Wave3HookSigs,
   wave4_actions::{
      is_in_text,
      rip_or_addr_refs,
   },
   wave4_muted_badge::{
      caller_funcs_through_thunks,
      has_u32_imm_wide,
      outgoing_calls_and_tails,
   },
};
use crate::{
   func_decode::{
      self,
      StepOp,
      through_outlined,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

/// Exact `TypeId::of::<ChatPaneOps>()` bytes on Discord Phoenix `2.0.101686`
/// (u128 LE `0x591882575f8aef45a9c6d444a54c4ca2`).
const CHAT_PANE_OPS_TYPEID: [u8; 16] = [
   0xA2, 0x4C, 0x4C, 0xA5, 0x44, 0xD4, 0xC6, 0xA9, 0x45, 0xEF, 0x8A, 0x5F, 0x57, 0x82, 0x18, 0x59,
];

const CHAT_PANE_VIEW_NAME: &[u8] = b"discord_desktop_chat::chat::pane::ChatPaneView";
const CHAT_PANE_OPS_SIZE: u64 = 0xB0;
const CHAT_PANE_OPS_SLOTS: usize = 22;
const CHAT_PANE_OPS_REPLY_OFF: u64 = 0x00;
const CHAT_PANE_OPS_EDIT_OFF: u64 = 0x10;
const TYPEID_GETTER_MAX_SIZE: u64 = 0x30;
const GETTER_MIN_SIZE: u64 = 0x40;
const TRY_GLOBAL_WRAPPER_MAX_SIZE: u64 = 0x80;

/// Rodata `TypeId` constant VAs for `ChatPaneOps`, collected before the shared
/// single-pass code-reference scan.
pub(crate) struct Wave4ChatOpsAnchors {
   typeid_vas:        HashSet<u64>,
   pane_view_str_vas: HashSet<u64>,
}

impl Wave4ChatOpsAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         typeid_vas:        img
            .find_bytes_in_rodata(&CHAT_PANE_OPS_TYPEID)
            .into_iter()
            .collect(),
         pane_view_str_vas: img
            .find_bytes_in_rodata(CHAT_PANE_VIEW_NAME)
            .into_iter()
            .collect(),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.typeid_vas);
      out.extend(&self.pane_view_str_vas);
   }
}

/// Populates `chat_pane_view_typeid_rva`, `chat_pane_ops_typeid_rva`,
/// `chat_pane_ops_get_rva`, `chat_pane_reply_rva`, and `chat_pane_edit_rva` on
/// `out` when uniquely resolved.
pub(crate) fn populate_wave4_chat_ops(
   img: &BinaryImage<'_>,
   anchors: &Wave4ChatOpsAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   out.chat_pane_view_typeid_rva =
      locate_chat_pane_view_typeid(img, &anchors.pane_view_str_vas, all_refs)
         .map(|va| img.va_to_rva(va));

   if anchors.typeid_vas.len() != 1 {
      return;
   }
   let typeid_va = *anchors.typeid_vas.iter().next().unwrap();
   out.chat_pane_ops_typeid_rva = Some(img.va_to_rva(typeid_va));

   let owners = collect_typeid_owners(img, all_refs, typeid_va);
   let typeid_getters: BTreeSet<Func> = owners
      .iter()
      .copied()
      .filter(|&f| size(f) <= TYPEID_GETTER_MAX_SIZE && outgoing_calls_and_tails(img, f).is_empty())
      .collect();

   let set_fns: Vec<Func> = owners
      .iter()
      .copied()
      .filter(|&f| {
         !typeid_getters.contains(&f)
            && references_chat_ops_vtable(img, f, &typeid_getters, typeid_va)
      })
      .collect();
   let set_set: BTreeSet<Func> = set_fns.iter().copied().collect();

   let get_fns: Vec<Func> = owners
      .iter()
      .copied()
      .filter(|&f| {
         !typeid_getters.contains(&f)
            && !set_set.contains(&f)
            && size(f) >= GETTER_MIN_SIZE
            && !outgoing_calls_and_tails(img, f).is_empty()
            && copies_b0_bytes(img, f)
      })
      .collect();
   if get_fns.len() == 1 {
      out.chat_pane_ops_get_rva =
         resolve_chat_ops_getter(img, get_fns[0]).map(|va| img.va_to_rva(va));
   }

   if set_fns.len() == 1 {
      if let Some((reply_va, edit_va)) = locate_reply_and_edit(img, set_fns[0].0) {
         out.chat_pane_reply_rva = Some(img.va_to_rva(reply_va));
         out.chat_pane_edit_rva = Some(img.va_to_rva(edit_va));
      }
   }
}

fn collect_typeid_owners(
   img: &BinaryImage<'_>,
   all_refs: &[CodeRef],
   typeid_va: u64,
) -> BTreeSet<Func> {
   let mut owners = BTreeSet::new();
   for r in all_refs {
      if r.target_va != typeid_va {
         continue;
      }
      if let Some(fr) = img.find_function(r.insn_va) {
         owners.insert((fr.start, fr.end));
      }
   }
   owners
}

/// Locates `TypeId::of::<ChatPaneView>()` (`u128`) dynamically by finding a
/// code reference to `"discord_desktop_chat::chat::pane::ChatPaneView"` paired
/// with length `0x2e` (`46`) and an adjacent 16-byte rodata `TypeId` load.
fn locate_chat_pane_view_typeid(
   img: &BinaryImage<'_>,
   str_vas: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> Option<u64> {
   if str_vas.is_empty() {
      return None;
   }
   let arg2 = func_decode::arg2_reg(img);
   let in_rodata = |va: u64| {
      img.rodata
         .iter()
         .any(|sec| va >= sec.va && va.saturating_add(16) <= sec.end_va())
   };
   let mut adjacent = BTreeSet::new();
   let mut general = BTreeSet::new();
   for r in all_refs {
      if !str_vas.contains(&r.target_va) {
         continue;
      }
      let Some(fr) = img.find_function(r.insn_va) else {
         continue;
      };
      let steps = func_decode::decode_func(img, fr.start, fr.end);
      let Some(pos) = steps.iter().position(|s| s.va == r.insn_va) else {
         continue;
      };
      let lo = pos.saturating_sub(12);
      let hi = (pos + 8).min(steps.len());
      let passes_len_46 = steps[pos.saturating_sub(4)..hi].iter().any(|s| {
         matches!(
            s.op,
            StepOp::MovImm { reg, value } if reg == arg2 && value == CHAT_PANE_VIEW_NAME.len() as u64
         )
      });
      if !passes_len_46 {
         continue;
      }
      let adj_va = r.target_va.checked_sub(16);
      for s in &steps[lo..pos.saturating_add(4).min(steps.len())] {
         let StepOp::Addr { target, .. } = s.op else {
            continue;
         };
         if target == r.target_va || !in_rodata(target) {
            continue;
         }
         if Some(target) == adj_va {
            adjacent.insert(target);
         } else {
            general.insert(target);
         }
      }
   }
   if !adjacent.is_empty() {
      return (adjacent.len() == 1).then(|| *adjacent.iter().next().unwrap());
   }
   (general.len() == 1).then(|| *general.iter().next().unwrap())
}

/// Checks whether `f` references a `dyn Any` vtable `[drop, size=0xB0, align=8,
/// type_id_fn]` whose `type_id_fn` belongs to `ChatPaneOps`.
fn references_chat_ops_vtable(
   img: &BinaryImage<'_>,
   f: Func,
   typeid_getters: &BTreeSet<Func>,
   typeid_va: u64,
) -> bool {
   for target in rip_or_addr_refs(img, f) {
      if !target.is_multiple_of(8) {
         continue;
      }
      let drop_ok = match img.read_ptr(target) {
         Some(va) => is_in_text(img, va),
         None => img.read_u64(target) == Some(0),
      };
      if !drop_ok {
         continue;
      }
      let (Some(sz), Some(align), Some(type_id_fn_va)) = (
         target.checked_add(8).and_then(|v| img.read_u64(v)),
         target.checked_add(16).and_then(|v| img.read_u64(v)),
         target.checked_add(24).and_then(|v| img.read_ptr(v)),
      ) else {
         continue;
      };
      if sz != CHAT_PANE_OPS_SIZE || align != 8 || !is_in_text(img, type_id_fn_va) {
         continue;
      }
      let Some(fr) = img.find_function(type_id_fn_va) else {
         continue;
      };
      let tf = (fr.start, fr.end);
      if typeid_getters.contains(&tf) || rip_or_addr_refs(img, tf).contains(&typeid_va) {
         return true;
      }
   }
   false
}

/// Checks whether `f` copies a `0xB0`-byte struct (`memcpy(..., 0xB0)` or
/// load/store at trailing offset `0xA0`/`0xA8` on a non-stack base).
fn copies_b0_bytes(img: &BinaryImage<'_>, f: Func) -> bool {
   if has_u32_imm_wide(img, f, CHAT_PANE_OPS_SIZE as u32) {
      return true;
   }
   let has_step_copy = func_decode::decode_func(img, f.0, f.1)
      .into_iter()
      .any(|s| {
         match s.op {
            StepOp::Store { base, offset, .. } | StepOp::Load { base, offset, .. } => {
               !func_decode::is_stack_reg(img.arch, base) && matches!(offset, 0xA0 | 0xA8)
            },
            _ => false,
         }
      });
   if has_step_copy {
      return true;
   }
   img.arch == Arch::X64 && has_sse_tail_copy_x64(img, f)
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn has_sse_tail_copy_x64(img: &BinaryImage<'_>, f: Func) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return false;
   };
   Decoder::with_ip(64, bytes, f.0, DecoderOptions::NONE)
      .into_iter()
      .any(|insn| {
         if !matches!(
            insn.mnemonic(),
            Mnemonic::Movups | Mnemonic::Movdqu | Mnemonic::Movdqa | Mnemonic::Movaps
         ) {
            return false;
         }
         (0..insn.op_count()).any(|i| {
            insn.op_kind(i) == OpKind::Memory
               && !matches!(
                  insn.memory_base(),
                  Register::RSP | Register::RBP | Register::RIP | Register::None
               )
               && matches!(insn.memory_displacement64(), 0xA0 | 0xA8)
         })
      })
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn has_sse_tail_copy_x64(_img: &BinaryImage<'_>, _f: Func) -> bool {
   false
}

/// Follows `App::set_global::<ChatPaneOps>` callers to extract the static
/// 22-slot `ChatPaneOps` table passed in `arg1`, then resolves `+0x00` Reply
/// and `+0x10` Edit handlers through any tiny jump stubs.
fn locate_reply_and_edit(img: &BinaryImage<'_>, set_va: u64) -> Option<(u64, u64)> {
   let callers = caller_funcs_through_thunks(img, set_va);
   let mut tables = BTreeSet::new();
   for caller in callers {
      for table_va in find_table_arg1_at_calls(img, caller, set_va) {
         if is_valid_chat_pane_ops_table(img, table_va) {
            tables.insert(table_va);
         }
      }
   }
   if tables.len() != 1 {
      return None;
   }
   let table_va = *tables.iter().next().unwrap();
   let reply_raw = img.read_ptr(table_va.checked_add(CHAT_PANE_OPS_REPLY_OFF)?)?;
   let edit_raw = img.read_ptr(table_va.checked_add(CHAT_PANE_OPS_EDIT_OFF)?)?;
   let reply_va = through_outlined(img, reply_raw);
   let edit_va = through_outlined(img, edit_raw);
   (reply_va != edit_va && is_in_text(img, reply_va) && is_in_text(img, edit_va))
      .then_some((reply_va, edit_va))
}

fn find_table_arg1_at_calls(img: &BinaryImage<'_>, caller: Func, set_va: u64) -> Vec<u64> {
   let steps = func_decode::decode_func(img, caller.0, caller.1);
   let arg1 = func_decode::arg1_reg(img);
   let mut out = Vec::new();
   for (idx, s) in steps.iter().enumerate() {
      let target = match s.op {
         StepOp::Call { target } => target,
         StepOp::Jump { target } if target < caller.0 || target >= caller.1 => target,
         _ => continue,
      };
      if through_outlined(img, target) != set_va {
         continue;
      }
      let mut tracked = arg1;
      for prev in steps[..idx].iter().rev().take(16) {
         match prev.op {
            StepOp::Addr { reg, target } if reg == tracked => {
               out.push(target);
               break;
            },
            StepOp::MovReg { rd, rm } if rd == tracked => {
               tracked = rm;
            },
            StepOp::Call { .. } | StepOp::Jump { .. } | StepOp::CondBranch { .. } | StepOp::Ret => {
               break;
            },
            _ => {},
         }
      }
   }
   out
}

fn is_valid_chat_pane_ops_table(img: &BinaryImage<'_>, table_va: u64) -> bool {
   if !table_va.is_multiple_of(8) {
      return false;
   }
   for slot in 0..CHAT_PANE_OPS_SLOTS {
      let Some(slot_va) = table_va.checked_add((slot as u64) * 8) else {
         return false;
      };
      if !img.read_ptr(slot_va).is_some_and(|va| is_in_text(img, va)) {
         return false;
      }
   }
   true
}

#[inline]
fn reg_bit(reg: u8) -> u64 {
   if reg < 32 { 1u64 << reg } else { 0 }
}

/// First non-`sret` pointer argument register (`&App` or `&GlobalMap`):
/// `x0` on arm64 (`sret` is `x8`), `rsi`/`rdx` on x64 (`sret` occupies `arg0`).
#[inline]
fn self_arg_reg(img: &BinaryImage<'_>) -> u8 {
   match img.arch {
      Arch::Arm64 => func_decode::arg0_reg(img),
      Arch::X64 => func_decode::arg1_reg(img),
   }
}

/// Resolves the callable `App::try_global::<ChatPaneOps>(sret, &App)` entry
/// from the `TypeId`-anchoring `get_fn`.
///
/// Legacy builds index `App::globals` directly inside `get_fn` (offsetting or
/// dereferencing `self_arg_reg` before calling `HashMap::get`). Newer builds
/// store `ChatPaneOps` in a nested `GlobalMap`, so `get_fn` is
/// `GlobalMap::get_cloned::<ChatPaneOps>(sret, &GlobalMap)` and must be called
/// through its unique `App::try_global::<ChatPaneOps>` wrapper; failing closed
/// to `None` if no unique wrapper exists avoids passing `&App` to `&GlobalMap`.
fn resolve_chat_ops_getter(img: &BinaryImage<'_>, get_fn: Func) -> Option<u64> {
   if offsets_or_loads_reg_before_first_call(img, get_fn, self_arg_reg(img)) {
      return Some(get_fn.0);
   }
   let wrappers: Vec<Func> = caller_funcs_through_thunks(img, get_fn.0)
      .into_iter()
      .filter(|&caller| is_app_try_global_wrapper(img, caller, get_fn.0))
      .collect();
   (wrappers.len() == 1).then(|| wrappers[0].0)
}

/// Returns `true` when `f` offsets (`imm != 0`) or loads (`offset > 0`) from
/// `start_reg` (or an alias of it) before its first outgoing call.
fn offsets_or_loads_reg_before_first_call(img: &BinaryImage<'_>, f: Func, start_reg: u8) -> bool {
   let mut aliases = reg_bit(start_reg);
   for s in func_decode::decode_func(img, f.0, f.1) {
      match s.op {
         StepOp::AddImm { rd, rn, imm } => {
            if (aliases & reg_bit(rn)) != 0 {
               if imm != 0 {
                  return true;
               }
               aliases |= reg_bit(rd);
            } else {
               aliases &= !reg_bit(rd);
            }
         },
         StepOp::Load {
            reg, base, offset, ..
         } => {
            if (aliases & reg_bit(base)) != 0 && offset > 0 {
               return true;
            }
            aliases &= !reg_bit(reg);
         },
         StepOp::PreIdxLoad { base, .. } => {
            if (aliases & reg_bit(base)) != 0 {
               return true;
            }
         },
         StepOp::MovReg { rd, rm } => {
            if (aliases & reg_bit(rm)) != 0 {
               aliases |= reg_bit(rd);
            } else {
               aliases &= !reg_bit(rd);
            }
         },
         StepOp::Addr { reg, .. } | StepOp::MovImm { reg, .. } => {
            aliases &= !reg_bit(reg);
         },
         StepOp::Call { .. } | StepOp::IndirectBranch | StepOp::Ret => break,
         _ => {},
      }
   }
   false
}

/// Verifies that `caller` is the small `App::try_global::<ChatPaneOps>` wrapper
/// that saves `sret`, passes `&App` to `App::try_global::<GlobalMap>`, checks
/// the returned pointer for null, forwards it to `get_va`, and takes a distinct
/// null branch (fallback call/tail-jump or inline zero store).
fn is_app_try_global_wrapper(img: &BinaryImage<'_>, caller: Func, get_va: u64) -> bool {
   if size(caller) == 0 || size(caller) > TRY_GLOBAL_WRAPPER_MAX_SIZE {
      return false;
   }
   let steps = func_decode::decode_func(img, caller.0, caller.1);
   let self_reg = self_arg_reg(img);
   let arg0 = func_decode::arg0_reg(img);
   let sret = func_decode::sret_reg(img);
   let mut self_aliases = reg_bit(self_reg);
   let mut sret_saved = false;
   let mut lookup: Option<(usize, u64)> = None;

   for (idx, s) in steps.iter().enumerate() {
      match s.op {
         StepOp::MovReg { rd, rm } => {
            if rm == sret {
               sret_saved = true;
            }
            if (self_aliases & reg_bit(rm)) != 0 {
               self_aliases |= reg_bit(rd);
            } else {
               self_aliases &= !reg_bit(rd);
            }
         },
         StepOp::Store { reg: Some(r), .. } if r == sret => {
            sret_saved = true;
         },
         StepOp::AddImm { rd, .. } => self_aliases &= !reg_bit(rd),
         StepOp::Load { reg, .. } | StepOp::Addr { reg, .. } | StepOp::MovImm { reg, .. } => {
            self_aliases &= !reg_bit(reg);
         },
         StepOp::Call { target } => {
            if !sret_saved || (self_aliases & reg_bit(arg0)) == 0 {
               return false;
            }
            let lookup_va = through_outlined(img, target);
            if lookup_va == get_va || lookup_va == caller.0 {
               return false;
            }
            let Some(fr) = img.find_function(lookup_va) else {
               return false;
            };
            if fr.start != lookup_va
               || !offsets_or_loads_reg_before_first_call(img, (fr.start, fr.end), arg0)
            {
               return false;
            }
            lookup = Some((idx, lookup_va));
            break;
         },
         StepOp::Jump { .. } | StepOp::CondBranch { .. } | StepOp::IndirectBranch | StepOp::Ret => {
            return false;
         },
         _ => {},
      }
   }
   let Some((lookup_idx, lookup_va)) = lookup else {
      return false;
   };

   // Return register (`x0` on arm64, `rax` on x64) is reg id 0 on both arches.
   let mut ret_aliases = reg_bit(0);
   let mut saw_cond = false;
   let mut called_get_with_ret = false;
   let mut saw_null_branch = false;

   for s in &steps[lookup_idx + 1..] {
      match s.op {
         StepOp::CondBranch { .. } => saw_cond = true,
         StepOp::MovReg { rd, rm } => {
            if (ret_aliases & reg_bit(rm)) != 0 {
               ret_aliases |= reg_bit(rd);
            } else {
               ret_aliases &= !reg_bit(rd);
            }
         },
         StepOp::AddImm { rd, .. } => ret_aliases &= !reg_bit(rd),
         StepOp::Load { reg, .. } | StepOp::Addr { reg, .. } | StepOp::MovImm { reg, .. } => {
            ret_aliases &= !reg_bit(reg);
         },
         StepOp::Call { target } => {
            let dst = through_outlined(img, target);
            if dst == get_va {
               if saw_cond && (ret_aliases & reg_bit(self_reg)) != 0 {
                  called_get_with_ret = true;
               } else {
                  return false;
               }
            } else if dst != lookup_va {
               saw_null_branch = true;
            }
         },
         StepOp::Jump { target } if target < caller.0 || target >= caller.1 => {
            let dst = through_outlined(img, target);
            if dst == get_va {
               if saw_cond && (ret_aliases & reg_bit(self_reg)) != 0 {
                  called_get_with_ret = true;
               } else {
                  return false;
               }
            } else if dst != lookup_va {
               saw_null_branch = true;
            }
         },
         StepOp::Store {
            base,
            offset: 0,
            imm: Some(0),
            ..
         } if saw_cond && !func_decode::is_stack_reg(img.arch, base) => {
            saw_null_branch = true;
         },
         _ => {},
      }
   }
   saw_cond && called_get_with_ret && saw_null_branch
}
