//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for `mutedServersActivityBadge`:
//! - `guild_activity_badge_rva` (`GuildActivityBadge` builder containing
//!   `0x100400`)
//! - `guild_muted_badge_rva` (`State::is_guild_muted`)

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashMap,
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
   wave3b_part2::owner_funcs_all,
   wave4::is_small_pure_leaf_max,
};
use crate::{
   func_decode::{
      StepOp,
      decode_func,
      find_callers,
      through_outlined,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

const GUILD_FOLDER_MEDIA_BADGE: &[u8] = b"guild-folder-media-badge";

const FOLDER_MEDIA_BADGE_MAX_SIZE: u64 = 0x100;
const BADGE_PRIORITY_MAX_SIZE: u64 = 0x80;
const BADGE_PRIORITY_LEAF_MIN_SIZE: u64 = 0x40;
const IS_GUILD_MUTED_MAX_SIZE: u64 = 0x90;
const UGS_IS_MUTED_MAX_SIZE: u64 = 0x30;
const THUNK_MAX_SIZE: u64 = 32;

const NO_BADGE_PRIORITY_IMM: u32 = 0xFF;
const VIEW_CHANNEL_OR_CONNECT_IMM: u32 = 0x10_0400;

/// Rodata string VAs and `(&str)` descriptor slots for
/// `mutedServersActivityBadge`.
pub(crate) struct Wave4MutedBadgeAnchors {
   folder_media_badge: HashSet<u64>,
}

impl Wave4MutedBadgeAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         folder_media_badge: direct_and_slots(img, GUILD_FOLDER_MEDIA_BADGE),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.folder_media_badge);
   }
}

/// Populates `guild_activity_badge_rva` and `guild_muted_badge_rva` on `out`
/// only when both resolve uniquely.
pub(crate) fn populate_wave4_muted_badge(
   img: &BinaryImage<'_>,
   anchors: &Wave4MutedBadgeAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   if let Some((activity_va, muted_va)) =
      locate_muted_servers_badge(img, &anchors.folder_media_badge, all_refs)
   {
      out.guild_activity_badge_rva = Some(img.va_to_rva(activity_va));
      out.guild_muted_badge_rva = Some(img.va_to_rva(muted_va));
   }
}

fn locate_muted_servers_badge(
   img: &BinaryImage<'_>,
   folder_media_badge: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> Option<(u64, u64)> {
   let owners = owner_funcs_all(img, all_refs, &[folder_media_badge]);
   if owners.is_empty() {
      return None;
   }

   // Collect string xref owners and their depth-1 callees (handles both direct
   // calls and depth-1 wrappers across Mach-O, Win64 PE, and Linux ELF).
   let mut scope: BTreeSet<Func> = BTreeSet::new();
   for owner in owners {
      scope.insert(owner);
      for callee_va in outgoing_calls_and_tails(img, owner) {
         if let Some(fr) = img.find_function(callee_va) {
            if fr.start == callee_va {
               scope.insert((fr.start, fr.end));
            }
         }
      }
   }

   let c_candidates = find_badge_priority_candidates(img, &scope);
   if c_candidates.is_empty() {
      return None;
   }

   let mut pairs: BTreeSet<(u64, u64)> = BTreeSet::new();
   let mut target_cache: HashMap<u64, BTreeSet<u64>> = HashMap::new();
   for c_va in c_candidates {
      for g in caller_funcs_through_thunks(img, c_va) {
         if !has_u32_imm_wide(img, g, VIEW_CHANNEL_OR_CONNECT_IMM) {
            continue;
         }
         let g_callees = outgoing_calls_and_tails(img, g);
         for &m_va in &g_callees {
            if is_guild_muted_candidate(img, m_va, &g_callees, &mut target_cache) {
               pairs.insert((g.0, m_va));
            }
         }
      }
   }

   (pairs.len() == 1).then(|| *pairs.iter().next().unwrap())
}

fn find_badge_priority_candidates(img: &BinaryImage<'_>, scope: &BTreeSet<Func>) -> BTreeSet<u64> {
   let mut seen_f = HashSet::new();
   let mut c_candidates = BTreeSet::new();

   for &s in scope {
      for f_va in outgoing_calls_and_tails(img, s) {
         if !seen_f.insert(f_va) {
            continue;
         }
         let Some(fr_f) = img.find_function(f_va) else {
            continue;
         };
         let f = (fr_f.start, fr_f.end);
         if fr_f.start != f_va || size(f) > FOLDER_MEDIA_BADGE_MAX_SIZE {
            continue;
         }
         let f_callees = outgoing_calls_and_tails(img, f);
         if f_callees.len() != 1 {
            continue;
         }
         let c_va = *f_callees.iter().next().unwrap();
         let Some(fr_c) = img.find_function(c_va) else {
            continue;
         };
         let c = (fr_c.start, fr_c.end);
         if fr_c.start != c_va || size(c) > BADGE_PRIORITY_MAX_SIZE {
            continue;
         }
         let c_callees = outgoing_calls_and_tails(img, c);
         if c_callees.len() != 1 {
            continue;
         }
         let p_va = *c_callees.iter().next().unwrap();
         let Some(fr_p) = img.find_function(p_va) else {
            continue;
         };
         let p = (fr_p.start, fr_p.end);
         if fr_p.start == p_va
            && size(p) >= BADGE_PRIORITY_LEAF_MIN_SIZE
            && outgoing_calls_and_tails(img, p).is_empty()
            && has_u32_imm_wide(img, p, NO_BADGE_PRIORITY_IMM)
         {
            c_candidates.insert(c_va);
         }
      }
   }
   c_candidates
}

fn is_guild_muted_candidate(
   img: &BinaryImage<'_>,
   m_va: u64,
   g_callees: &BTreeSet<u64>,
   cache: &mut HashMap<u64, BTreeSet<u64>>,
) -> bool {
   let Some(fr_m) = img.find_function(m_va) else {
      return false;
   };
   let m = (fr_m.start, fr_m.end);
   if fr_m.start != m_va || size(m) > IS_GUILD_MUTED_MAX_SIZE {
      return false;
   }
   let m_targets = cached_outgoing(img, m_va, cache);
   if m_targets.len() != 3 {
      return false;
   }

   let mut small_leaves = 0usize;
   let mut non_leaves = Vec::with_capacity(2);
   for &t_va in &m_targets {
      if is_small_pure_leaf_max(img, t_va, UGS_IS_MUTED_MAX_SIZE) {
         small_leaves += 1;
      } else if is_non_leaf_cached(img, t_va, cache) {
         non_leaves.push(t_va);
      } else {
         return false;
      }
   }
   if small_leaves != 1 || non_leaves.len() != 2 {
      return false;
   }

   // `ugs_get` is shared with at least one sibling callee of `G` (namely
   // `is_channel_muted`).
   g_callees.iter().any(|&other_va| {
      if other_va == m_va {
         return false;
      }
      let other_targets = cached_outgoing(img, other_va, cache);
      non_leaves.iter().any(|u_va| other_targets.contains(u_va))
   })
}

fn cached_outgoing(
   img: &BinaryImage<'_>,
   fn_va: u64,
   cache: &mut HashMap<u64, BTreeSet<u64>>,
) -> BTreeSet<u64> {
   if let Some(existing) = cache.get(&fn_va) {
      return existing.clone();
   }
   let targets = match img.find_function(fn_va) {
      Some(fr) if fr.start == fn_va => outgoing_calls_and_tails(img, (fr.start, fr.end)),
      _ => BTreeSet::new(),
   };
   cache.insert(fn_va, targets.clone());
   targets
}

fn is_non_leaf_cached(
   img: &BinaryImage<'_>,
   fn_va: u64,
   cache: &mut HashMap<u64, BTreeSet<u64>>,
) -> bool {
   !cached_outgoing(img, fn_va, cache).is_empty()
}

/// Collects all unique unwrapped outgoing calls and external tail-jumps inside
/// `f` (scanning past early `ret` instructions so `if null { ret 0 } jmp leaf`
/// patterns are preserved).
pub(super) fn outgoing_calls_and_tails(img: &BinaryImage<'_>, f: Func) -> BTreeSet<u64> {
   ordered_outgoing_calls_and_tails(img, f)
      .into_iter()
      .collect()
}

/// Collects unwrapped outgoing calls and external tail-jumps inside `f` in
/// instruction order.
pub(super) fn ordered_outgoing_calls_and_tails(img: &BinaryImage<'_>, f: Func) -> Vec<u64> {
   let mut out = Vec::new();
   for s in decode_func(img, f.0, f.1) {
      match s.op {
         StepOp::Call { target } => out.push(through_outlined(img, target)),
         StepOp::Jump { target } if target < f.0 || target >= f.1 => {
            out.push(through_outlined(img, target));
         },
         _ => {},
      }
   }
   out
}

/// Finds all non-thunk caller functions targeting `target_va`, following up to
/// 3 hops of tiny jump thunks (and ELF GOT slots handled by `find_callers`).
pub(super) fn caller_funcs_through_thunks(img: &BinaryImage<'_>, target_va: u64) -> BTreeSet<Func> {
   let mut active = HashSet::from([target_va]);
   let mut visited_thunks = HashSet::from([target_va]);
   let mut callers = BTreeSet::new();

   for _hop in 0..3 {
      if active.is_empty() {
         break;
      }
      let mut next_thunks = HashSet::new();
      for (site_va, dst_va) in find_callers(img, &active) {
         if !active.contains(&dst_va) {
            continue;
         }
         let Some(fr) = img.find_function(site_va) else {
            continue;
         };
         if fr.start == target_va {
            continue;
         }
         let f = (fr.start, fr.end);
         if is_jump_thunk(img, f, dst_va) {
            if visited_thunks.insert(f.0) {
               next_thunks.insert(f.0);
            }
         } else {
            callers.insert(f);
         }
      }
      active = next_thunks;
   }
   callers
}

fn is_jump_thunk(img: &BinaryImage<'_>, f: Func, expected_dst: u64) -> bool {
   if size(f) == 0 || size(f) > THUNK_MAX_SIZE {
      return false;
   }
   for (i, s) in decode_func(img, f.0, f.1).iter().enumerate() {
      if i > 6 {
         return false;
      }
      match s.op {
         StepOp::Jump { target } => return target == expected_dst,
         StepOp::Call { .. } | StepOp::Ret | StepOp::CondBranch { .. } => return false,
         _ => {},
      }
   }
   false
}

/// Checks whether function `f` contains the 32-bit immediate `needle` across
/// `MOVZ`/`MOVK`/`ADD`/`ADDS`/`SUB`/`SUBS` on AArch64 and
/// `MOV`/`CMP`/`TEST`/`AND`/`OR`/`ADD`/`SUB`/`IMUL` on x86-64.
pub(super) fn has_u32_imm_wide(img: &BinaryImage<'_>, f: Func, needle: u32) -> bool {
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return false;
   };
   match img.arch {
      Arch::Arm64 => has_u32_imm_wide_arm64(bytes, needle),
      Arch::X64 => has_u32_imm_wide_x64(f.0, bytes, needle),
   }
}

fn has_u32_imm_wide_arm64(bytes: &[u8], needle: u32) -> bool {
   let mut vals = [None::<u32>; 32];
   for chunk in bytes.as_chunks::<4>().0 {
      let w = u32::from_le_bytes(*chunk);
      if (w & 0x7F80_0000) == 0x5280_0000 {
         // MOVZ (32-bit or 64-bit)
         let hw = ((w >> 21) & 3) * 16;
         let imm16 = (w >> 5) & 0xFFFF;
         let rd = (w & 31) as usize;
         if hw <= 16 {
            let v = imm16 << hw;
            vals[rd] = Some(v);
            if v == needle {
               return true;
            }
         } else {
            vals[rd] = None;
         }
      } else if (w & 0x7F80_0000) == 0x7280_0000 {
         // MOVK (32-bit or 64-bit)
         let hw = ((w >> 21) & 3) * 16;
         let imm16 = (w >> 5) & 0xFFFF;
         let rd = (w & 31) as usize;
         if hw <= 16 {
            let mask = !(0xFFFFu32 << hw);
            let v = (vals[rd].unwrap_or(0) & mask) | (imm16 << hw);
            vals[rd] = Some(v);
            if v == needle {
               return true;
            }
         }
      } else if (w & 0x1F80_0000) == 0x1100_0000 {
         // ADD / ADDS (CMN) / SUB / SUBS (CMP) immediate (32-bit or 64-bit)
         let imm12 = (w >> 10) & 0xFFF;
         let shift = if ((w >> 22) & 1) != 0 { 12 } else { 0 };
         if (imm12 << shift) == needle {
            return true;
         }
      } else if (w & 0x7C00_0000) == 0x1400_0000 || w == 0xD65F_03C0 {
         vals = [None; 32];
      }
   }
   false
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn has_u32_imm_wide_x64(start: u64, bytes: &[u8], needle: u32) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
   };
   Decoder::with_ip(64, bytes, start, DecoderOptions::NONE)
      .into_iter()
      .any(|insn| {
         let mn = insn.mnemonic();
         let imm_op = if mn == Mnemonic::Imul && insn.op_count() == 3 {
            2
         } else if matches!(
            mn,
            Mnemonic::Cmp
               | Mnemonic::Mov
               | Mnemonic::Test
               | Mnemonic::And
               | Mnemonic::Or
               | Mnemonic::Add
               | Mnemonic::Sub
         ) && insn.op_count() == 2
         {
            1
         } else {
            return false;
         };
         matches!(
            insn.op_kind(imm_op),
            OpKind::Immediate8
               | OpKind::Immediate8to16
               | OpKind::Immediate8to32
               | OpKind::Immediate8to64
               | OpKind::Immediate16
               | OpKind::Immediate32
               | OpKind::Immediate32to64
         ) && insn.immediate(imm_op) == u64::from(needle)
      })
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn has_u32_imm_wide_x64(_start: u64, _bytes: &[u8], _needle: u32) -> bool {
   false
}
