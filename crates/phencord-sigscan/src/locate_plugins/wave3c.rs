//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for Wave 3c native plugin hook targets:
//! - `sortFriendRequests`: `friend_requests_sort_rva`
//! - `betterFolders`: `folder_toggle_rva`, `folder_collapse_all_rva`
//! - `showHiddenThings` (Gates 1 & 3): `timeout_perm_gate_rva`,
//!   `mod_view_perm_gate_rva`

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use super::{
   composer_decode::{
      Func,
      size,
   },
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_part2::{
      caller_func_set,
      owner_funcs_all,
      unique_owner_all,
   },
};
use crate::{
   func_decode::{
      self,
      Step,
      StepOp,
      through_outlined,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

const FRIEND_REQS_YOUR_REQUESTS: &[u8] = b"Friends.FRIEND_REQUESTS_YOUR_REQUESTS";
const FSB_MORPH_REQUESTS: &[u8] = b"fsb-morph-requests";

const EXPANDED_FOLDERS_KEY: &[u8] = b"guilds_bar.expanded_folders";

const REPORTED_TIMEOUT_ICON: &[u8] = b"reported-timeout-icon";
const PB_MOD: &[u8] = b"pb-mod";
const MOD_VIEW_TITLE: &[u8] = b"GUILD_MEMBER_MOD_VIEW_TITLE";

const MODERATE_MEMBERS_MASK: u64 = 1u64 << 40;
const MOD_VIEW_PERM_MASK: u64 = 0x0000_0100_1800_002E;

/// Rodata string VAs and `(&str)` descriptor slots collected before the shared
/// single-pass code-reference scan.
pub(crate) struct Wave3cAnchors {
   friend_reqs_yours:    HashSet<u64>,
   fsb_morph_requests:   HashSet<u64>,
   expanded_folders_key: HashSet<u64>,
   reported_timeout:     HashSet<u64>,
   pb_mod:               HashSet<u64>,
   mod_view_title:       HashSet<u64>,
}

impl Wave3cAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         friend_reqs_yours:    direct_and_slots(img, FRIEND_REQS_YOUR_REQUESTS),
         fsb_morph_requests:   direct_and_slots(img, FSB_MORPH_REQUESTS),
         expanded_folders_key: direct_and_slots(img, EXPANDED_FOLDERS_KEY),
         reported_timeout:     direct_and_slots(img, REPORTED_TIMEOUT_ICON),
         pb_mod:               direct_and_slots(img, PB_MOD),
         mod_view_title:       direct_and_slots(img, MOD_VIEW_TITLE),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      for set in [
         &self.friend_reqs_yours,
         &self.fsb_morph_requests,
         &self.expanded_folders_key,
         &self.reported_timeout,
         &self.pb_mod,
         &self.mod_view_title,
      ] {
         out.extend(set);
      }
   }
}

/// Populates all Wave 3c fields on `out` from the shared reference scan.
pub(crate) fn populate_wave3c(
   img: &BinaryImage<'_>,
   anchors: &Wave3cAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   out.friend_requests_sort_rva =
      locate_friend_requests_sort(img, anchors, all_refs).map(|va| img.va_to_rva(va));

   let (toggle_va, collapse_va) =
      locate_expanded_folders(img, &anchors.expanded_folders_key, all_refs);
   out.folder_toggle_rva = toggle_va.map(|va| img.va_to_rva(va));
   out.folder_collapse_all_rva = collapse_va.map(|va| img.va_to_rva(va));

   out.timeout_perm_gate_rva = locate_timeout_perm_gate(img, &anchors.reported_timeout, all_refs)
      .map(|va| img.va_to_rva(va));
   out.mod_view_perm_gate_rva =
      locate_mod_view_perm_gate(img, anchors, all_refs).map(|va| img.va_to_rva(va));
}

fn calls_before_ret(img: &BinaryImage<'_>, f: Func) -> Vec<u64> {
   func_decode::decode_func(img, f.0, f.1)
      .into_iter()
      .take_while(|s| !matches!(s.op, StepOp::Ret))
      .filter_map(|s| {
         match s.op {
            StepOp::Call { target } => Some(through_outlined(img, target)),
            _ => None,
         }
      })
      .collect()
}

fn calls_and_tail_jumps_before_ret(img: &BinaryImage<'_>, f: Func) -> Vec<u64> {
   func_decode::decode_func(img, f.0, f.1)
      .into_iter()
      .take_while(|s| !matches!(s.op, StepOp::Ret))
      .filter_map(|s| {
         match s.op {
            StepOp::Call { target } => Some(through_outlined(img, target)),
            StepOp::Jump { target } if target < f.0 || target >= f.1 => {
               Some(through_outlined(img, target))
            },
            _ => None,
         }
      })
      .collect()
}

fn arg2_imm_before_call(img: &BinaryImage<'_>, steps: &[Step], call_idx: usize) -> Option<u64> {
   let arg2 = func_decode::arg2_reg(img);
   for step in steps[..call_idx].iter().rev().take(12) {
      match step.op {
         StepOp::MovImm { reg, value } if reg == arg2 => return Some(value),
         StepOp::Call { .. } | StepOp::Jump { .. } | StepOp::CondBranch { .. } | StepOp::Ret => {
            break;
         },
         _ => {},
      }
   }
   None
}

fn find_friend_request_sort_matches(
   img: &BinaryImage<'_>,
   wrappers: impl IntoIterator<Item = u64>,
) -> BTreeSet<u64> {
   let mut matches = BTreeSet::new();

   for wrap_va in wrappers {
      let Some(wfr) = img.find_function(wrap_va) else {
         continue;
      };
      let wf = (wfr.start, wfr.end);
      if !(0x60..=0x600).contains(&size(wf)) {
         continue;
      }
      let steps = func_decode::decode_func(img, wf.0, wf.1);
      let mut by_callee: BTreeMap<u64, Vec<Option<u64>>> = BTreeMap::new();
      for (idx, step) in steps.iter().enumerate() {
         match step.op {
            StepOp::Ret => break,
            StepOp::Call { target } => {
               let dst = through_outlined(img, target);
               let arg2 = arg2_imm_before_call(img, &steps, idx);
               by_callee.entry(dst).or_default().push(arg2);
            },
            _ => {},
         }
      }
      for (callee_va, args) in by_callee {
         if args.len() != 2 || !args.contains(&Some(3)) || !args.contains(&Some(4)) {
            continue;
         }
         let Some(cfr) = img.find_function(callee_va) else {
            continue;
         };
         if (0x60..=0x400).contains(&size((cfr.start, cfr.end))) {
            matches.insert(cfr.start);
         }
      }
   }
   matches
}

/// Locates the pending friend-request sorter called twice by its wrapper with
/// `rel_type = 3` (incoming) and `rel_type = 4` (outgoing).
fn locate_friend_requests_sort(
   img: &BinaryImage<'_>,
   anchors: &Wave3cAnchors,
   all_refs: &[CodeRef],
) -> Option<u64> {
   let yours_owners = owner_funcs_all(img, all_refs, &[&anchors.friend_reqs_yours]);
   let morph_owners = owner_funcs_all(img, all_refs, &[&anchors.fsb_morph_requests]);
   if yours_owners.is_empty() || morph_owners.is_empty() {
      return None;
   }

   let mut yours_calls = BTreeSet::new();
   for owner in &yours_owners {
      yours_calls.extend(calls_before_ret(img, *owner));
   }
   let mut morph_calls = BTreeSet::new();
   for owner in &morph_owners {
      morph_calls.extend(calls_before_ret(img, *owner));
   }

   // On Mach-O/ELF both anchors share one owner (intersection == that owner's
   // callees); on Win PE x64 the two separate owners both call the wrapper.
   let shared_matches =
      find_friend_request_sort_matches(img, yours_calls.intersection(&morph_calls).copied());
   if !shared_matches.is_empty() {
      return (shared_matches.len() == 1).then(|| *shared_matches.iter().next().unwrap());
   }
   let union_matches =
      find_friend_request_sort_matches(img, yours_calls.union(&morph_calls).copied());
   (union_matches.len() == 1).then(|| *union_matches.iter().next().unwrap())
}

/// Locates `toggle_expanded_folder` and `collapse_all_folders` from the
/// call-graph structure of `"guilds_bar.expanded_folders"` store methods.
fn locate_expanded_folders(
   img: &BinaryImage<'_>,
   key_vas: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> (Option<u64>, Option<u64>) {
   let methods: Vec<Func> = owner_funcs_all(img, all_refs, &[key_vas])
      .into_iter()
      .filter(|f| (0x30..=0x300).contains(&size(*f)))
      .collect();
   if methods.len() < 3 {
      return (None, None);
   }

   let method_starts: HashSet<u64> = methods.iter().map(|f| f.0).collect();
   let call_lists: BTreeMap<u64, Vec<u64>> = methods
      .iter()
      .map(|&f| (f.0, calls_and_tail_jumps_before_ret(img, f)))
      .collect();
   let call_sets: BTreeMap<u64, HashSet<u64>> = call_lists
      .iter()
      .map(|(&va, list)| (va, list.iter().copied().collect()))
      .collect();

   // `save` is the unique store method called by exactly 2 sibling methods
   // (`toggle` and `set`).
   let mut callers_of: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
   for (&src, callees) in &call_sets {
      for &dst in callees {
         if dst != src && method_starts.contains(&dst) {
            callers_of.entry(dst).or_default().push(src);
         }
      }
   }
   let save_candidates: Vec<(u64, Vec<u64>)> = callers_of
      .into_iter()
      .filter(|(_, callers)| callers.len() == 2)
      .collect();
   if save_candidates.is_empty() {
      return locate_expanded_folders_inlined_save(img, &methods, &call_lists, &call_sets);
   }
   if methods.len() < 4 {
      return (None, None);
   }
   let [(save_va, save_callers)] = save_candidates.as_slice() else {
      return (None, None);
   };
   let save_calls = &call_sets[save_va];

   // `toggle` makes a post-save telemetry/hook call before returning; `set`
   // returns immediately after calling `save`.
   let mut with_post_save = Vec::new();
   let mut without_post_save = Vec::new();
   for &caller_va in save_callers {
      let list = &call_lists[&caller_va];
      let Some(pos) = list.iter().rposition(|&dst| dst == *save_va) else {
         return (None, None);
      };
      if list[pos + 1..].is_empty() {
         without_post_save.push(caller_va);
      } else {
         with_post_save.push(caller_va);
      }
   }
   let ([toggle_va], [_set_va]) = (with_post_save.as_slice(), without_post_save.as_slice()) else {
      return (None, None);
   };
   let toggle_calls = &call_sets[toggle_va];

   // `collapse_all` writes an empty vec and notifies via `save`'s shared
   // write/notify helpers, without calling `toggle`'s getter helpers or `save`.
   let collapse_candidates: Vec<u64> = methods
      .iter()
      .map(|f| f.0)
      .filter(|&va| va != *save_va && !save_callers.contains(&va))
      .filter(|va| {
         let cset = &call_sets[va];
         let shared_with_save = cset.intersection(save_calls).count();
         let shared_with_toggle = cset.intersection(toggle_calls).count();
         shared_with_save >= 2 && shared_with_toggle == 0
      })
      .collect();
   let collapse_va = (collapse_candidates.len() == 1).then(|| collapse_candidates[0]);
   (Some(*toggle_va), collapse_va)
}

/// Fallback for `2.0.101991+` where `save` is inlined into the mutator
/// (`0xbb9ca40`), leaving 3 `"guilds_bar.expanded_folders"` methods
/// (`mutator`, `get`, `collapse_all`) while `toggle` (`0xbb9c8bc`) calls
/// `mutator` followed by a post-save hook.
fn locate_expanded_folders_inlined_save(
   img: &BinaryImage<'_>,
   methods: &[Func],
   call_lists: &BTreeMap<u64, Vec<u64>>,
   call_sets: &BTreeMap<u64, HashSet<u64>>,
) -> (Option<u64>, Option<u64>) {
   let mut triples = Vec::new();
   for &m in methods {
      let m_set = &call_sets[&m.0];
      let m_list = &call_lists[&m.0];
      let sibs: Vec<u64> = methods
         .iter()
         .map(|f| f.0)
         .filter(|&va| va != m.0 && call_sets[&va].intersection(m_set).count() >= 2)
         .collect();
      if sibs.len() != 2 {
         continue;
      }
      let (a, b) = (sibs[0], sibs[1]);
      if call_sets[&a].intersection(&call_sets[&b]).count() != 0 {
         continue;
      }
      let min_pos = |sib: u64| {
         m_list
            .iter()
            .position(|c| call_sets[&sib].contains(c))
            .unwrap_or(usize::MAX)
      };
      let (pa, pb) = (min_pos(a), min_pos(b));
      if pa == pb {
         continue;
      }
      // `mutator` reads (`get` helpers) first, then writes/notifies
      // (`collapse_all` helpers).
      let collapse_va = if pa > pb { a } else { b };
      triples.push((m.0, collapse_va));
   }
   let [(mutator_va, collapse_va)] = triples.as_slice() else {
      return (None, None);
   };
   let toggle_candidates: Vec<u64> = caller_func_set(img, &HashSet::from([*mutator_va]))
      .into_iter()
      .filter(|&f| (0x28..=0x100).contains(&size(f)))
      .filter(|&f| {
         let calls = calls_and_tail_jumps_before_ret(img, f);
         calls
            .iter()
            .rposition(|&dst| dst == *mutator_va)
            .is_some_and(|pos| !calls[pos + 1..].is_empty())
      })
      .map(|f| f.0)
      .collect();
   let toggle_va = (toggle_candidates.len() == 1).then(|| toggle_candidates[0]);
   (toggle_va, Some(*collapse_va))
}

/// Locates the `MODERATE_MEMBERS` (`1 << 40`) timeout icon permission gate
/// within 2 call hops of the `"reported-timeout-icon"` render function.
fn locate_timeout_perm_gate(
   img: &BinaryImage<'_>,
   reported_timeout: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> Option<u64> {
   let owner = unique_owner_all(img, all_refs, &[reported_timeout])?;
   let mut visited = HashSet::from([owner.0]);
   let mut matches = BTreeSet::new();

   for hop1_va in calls_before_ret(img, owner) {
      if !visited.insert(hop1_va) {
         continue;
      }
      let Some(fr1) = img.find_function(hop1_va) else {
         continue;
      };
      let f1 = (fr1.start, fr1.end);
      if (0x40..=0x200).contains(&size(f1)) {
         let calls1 = calls_before_ret(img, f1);
         if calls1.len() >= 2 && has_u64_imm(img, f1, MODERATE_MEMBERS_MASK) {
            matches.insert(f1.0);
            continue;
         }
         for hop2_va in calls1 {
            if !visited.insert(hop2_va) {
               continue;
            }
            let Some(fr2) = img.find_function(hop2_va) else {
               continue;
            };
            let f2 = (fr2.start, fr2.end);
            if (0x40..=0x200).contains(&size(f2))
               && calls_before_ret(img, f2).len() >= 2
               && has_u64_imm(img, f2, MODERATE_MEMBERS_MASK)
            {
               matches.insert(f2.0);
            }
         }
      }
   }
   (matches.len() == 1).then(|| *matches.iter().next().unwrap())
}

/// Locates the shared Mod View guild-permission gate masking
/// `0x0000_0100_1800_002e`, reachable from `"GUILD_MEMBER_MOD_VIEW_TITLE"`
/// owners and the caller of `"pb-mod"`.
fn locate_mod_view_perm_gate(
   img: &BinaryImage<'_>,
   anchors: &Wave3cAnchors,
   all_refs: &[CodeRef],
) -> Option<u64> {
   let mut seeds: BTreeSet<Func> = owner_funcs_all(img, all_refs, &[&anchors.mod_view_title])
      .into_iter()
      .collect();
   let pb_owners: HashSet<u64> = owner_funcs_all(img, all_refs, &[&anchors.pb_mod])
      .into_iter()
      .map(|f| f.0)
      .collect();
   if !pb_owners.is_empty() {
      seeds.extend(caller_func_set(img, &pb_owners));
   }

   let mut seen = HashSet::new();
   let mut matches = BTreeSet::new();
   for seed in seeds {
      for (_, callee_va) in func_decode::func_calls(img, seed.0, seed.1) {
         if !seen.insert(callee_va) {
            continue;
         }
         let Some(fr) = img.find_function(callee_va) else {
            continue;
         };
         let f = (fr.start, fr.end);
         if (0x14..=0x80).contains(&size(f))
            && calls_before_ret(img, f).len() == 1
            && has_u64_imm(img, f, MOD_VIEW_PERM_MASK)
         {
            matches.insert(f.0);
         }
      }
   }
   (matches.len() == 1).then(|| *matches.iter().next().unwrap())
}

pub(super) fn has_u64_imm(img: &BinaryImage<'_>, f: Func, needle: u64) -> bool {
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return false;
   };
   match img.arch {
      Arch::Arm64 => has_u64_imm_arm64(img, f.0, bytes, needle),
      Arch::X64 => has_u64_imm_x64(img, f.0, bytes, needle),
   }
}

fn decode_arm64_bitmask64(n: u32, immr: u32, imms: u32) -> Option<u64> {
   let combined = (n << 6) | (!imms & 0x3F);
   if combined == 0 {
      return None;
   }
   let len = 31 - combined.leading_zeros();
   if !(1..=6).contains(&len) {
      return None;
   }
   let levels = (1u32 << len) - 1;
   let s = imms & levels;
   if s == levels {
      return None;
   }
   let r = immr & levels;
   let esize = 1u32 << len;
   let welem = if s + 1 == 64 {
      u64::MAX
   } else {
      (1u64 << (s + 1)) - 1
   };
   if esize == 64 {
      Some(welem.rotate_right(r))
   } else {
      let emask = (1u64 << esize) - 1;
      let mut elem = ((welem >> r) | (welem << (esize - r))) & emask;
      let mut shift = esize;
      while shift < 64 {
         elem |= elem << shift;
         shift += esize;
      }
      Some(elem)
   }
}

fn has_u64_imm_arm64(img: &BinaryImage<'_>, start: u64, bytes: &[u8], needle: u64) -> bool {
   let mut vals = [None::<u64>; 32];
   let mut pages = [None::<u64>; 32];
   for (idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
      let w = u32::from_le_bytes(*chunk);
      let pc = start + (idx as u64) * 4;
      let rd = (w & 31) as usize;
      if (w & 0xFF80_0000) == 0xD280_0000 {
         // MOVZ Xd, #imm16, LSL #(hw*16)
         let hw = ((w >> 21) & 3) * 16;
         let v = (((w >> 5) & 0xFFFF) as u64) << hw;
         vals[rd] = Some(v);
         pages[rd] = None;
         if v == needle {
            return true;
         }
      } else if (w & 0xFF80_0000) == 0xF280_0000 {
         // MOVK Xd, #imm16, LSL #(hw*16)
         let hw = ((w >> 21) & 3) * 16;
         let mask = !(0xFFFFu64 << hw);
         let v = (vals[rd].unwrap_or(0) & mask) | ((((w >> 5) & 0xFFFF) as u64) << hw);
         vals[rd] = Some(v);
         pages[rd] = None;
         if v == needle {
            return true;
         }
      } else if (w & 0xFF80_03E0) == 0xB200_03E0 {
         // ORR Xd, XZR, #bitmask (`mov Xd, #imm`)
         let n = (w >> 22) & 1;
         let immr = (w >> 16) & 0x3F;
         let imms = (w >> 10) & 0x3F;
         if let Some(v) = decode_arm64_bitmask64(n, immr, imms) {
            vals[rd] = Some(v);
            pages[rd] = None;
            if v == needle {
               return true;
            }
         }
      } else if (w & 0x9F00_0000) == 0x9000_0000 {
         let immlo = ((w >> 29) & 3) as u64;
         let immhi = ((w >> 5) & 0x7_FFFF) as u64;
         let imm = func_decode::sign_extend((immhi << 2) | immlo, 21);
         pages[rd] = Some(((pc & !0xFFF) as i64).wrapping_add(imm << 12) as u64);
         vals[rd] = None;
      } else if (w & 0xFFC0_0000) == 0xF940_0000 {
         let rn = ((w >> 5) & 31) as usize;
         let imm = (((w >> 10) & 0xFFF) as u64) * 8;
         if let Some(page) = pages[rn] {
            if let Some(b) = img.read_va(page.wrapping_add(imm), 8) {
               if u64::from_le_bytes(b.try_into().unwrap()) == needle {
                  return true;
               }
            }
         }
         pages[rd] = None;
         vals[rd] = None;
      } else if (w & 0x7C00_0000) == 0x1400_0000 || w == 0xD65F_03C0 {
         vals = [None; 32];
         pages = [None; 32];
      }
   }
   false
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn has_u64_imm_x64(img: &BinaryImage<'_>, start: u64, bytes: &[u8], needle: u64) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   for insn in Decoder::with_ip(64, bytes, start, DecoderOptions::NONE) {
      let mn = insn.mnemonic();
      if mn == Mnemonic::Mov
         && insn.op_count() == 2
         && insn.op1_kind() == OpKind::Immediate64
         && insn.immediate64() == needle
      {
         return true;
      }
      if needle.is_power_of_two()
         && matches!(mn, Mnemonic::Bt | Mnemonic::Bts | Mnemonic::Btr)
         && insn.op_count() == 2
         && insn.op1_kind() == OpKind::Immediate8
         && insn.immediate8() as u32 == needle.trailing_zeros()
      {
         return true;
      }
      if insn.is_ip_rel_memory_operand()
         && insn.memory_base() == Register::RIP
         && insn.memory_size().size() == 8
         && matches!(
            mn,
            Mnemonic::Mov | Mnemonic::Test | Mnemonic::And | Mnemonic::Cmp
         )
      {
         if let Some(b) = img.read_va(insn.ip_rel_memory_address(), 8) {
            if u64::from_le_bytes(b.try_into().unwrap()) == needle {
               return true;
            }
         }
      }
   }
   false
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn has_u64_imm_x64(_img: &BinaryImage<'_>, _start: u64, _bytes: &[u8], _needle: u64) -> bool {
   false
}
