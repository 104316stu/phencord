//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for `favEmojiFirst` and `noServerEmojis`:
//! - `emoji_sort_truncate_rva` (`sort_and_truncate_emojis`)
//! - `emoji_drop_slice_rva` (`drop_in_place::<[ScoredEmoji]>`)
//! - `emoji_frecency_lookup_rva` (`State::frecency_lookup`)
//! - `state_frecency_off` (`State.frecency_settings`, `0x7bb0` on `2.0.101686`)
//! - `state_favorite_emojis_off` (`State.favorite_emojis`, `0x7c18` on
//!   `2.0.101686`)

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
   find_location_slots_by_suffix,
   wave3::Wave3HookSigs,
   wave3b_part2::owner_funcs_all,
   wave4_muted_badge::{
      caller_funcs_through_thunks,
      has_u32_imm_wide,
      ordered_outgoing_calls_and_tails,
      outgoing_calls_and_tails,
   },
};
use crate::{
   func_decode,
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
};

const EMOJI_SEARCH_SUFFIXES: &[&[u8]] = &[
   b"crates/markup/src/emoji/search.rs",
   b"crates/markup/src\\emoji\\search.rs",
   b"crates\\markup\\src\\emoji\\search.rs",
];
const AUTOCOMPLETE_SUFFIXES: &[&[u8]] = &[
   b"crates/expressions/src/autocomplete.rs",
   b"crates/expressions/src\\autocomplete.rs",
   b"crates\\expressions\\src\\autocomplete.rs",
];

const SORT_TRUNCATE_MAX_SIZE: u64 = 0x90;
const DROP_SLICE_MAX_SIZE: u64 = 0x90;
const SCORED_EMOJI_STRIDE_IMM: u32 = 0x50;
const STATE_OFF_RANGE: std::ops::RangeInclusive<u32> = 0x4000..=0xC000;
const FAVORITE_EMOJIS_DELTA: u32 = 0x68;

/// `core::panic::Location` descriptor slots for emoji autocomplete locators.
pub(crate) struct Wave4EmojiAnchors {
   search_slots:       HashSet<u64>,
   autocomplete_slots: HashSet<u64>,
}

impl Wave4EmojiAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         search_slots:       collect_suffix_slots(img, EMOJI_SEARCH_SUFFIXES),
         autocomplete_slots: collect_suffix_slots(img, AUTOCOMPLETE_SUFFIXES),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.search_slots);
      out.extend(&self.autocomplete_slots);
   }
}

fn collect_suffix_slots(img: &BinaryImage<'_>, suffixes: &[&[u8]]) -> HashSet<u64> {
   let mut out = HashSet::new();
   for suffix in suffixes {
      out.extend(find_location_slots_by_suffix(img, suffix));
   }
   out
}

/// Populates `favEmojiFirst` / `noServerEmojis` RVAs and `State` offsets on
/// `out`.
pub(crate) fn populate_wave4_emoji(
   img: &BinaryImage<'_>,
   anchors: &Wave4EmojiAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   let Some(ac_func) = locate_emoji_autocomplete(img, anchors, all_refs) else {
      return;
   };

   if let Some((sort_va, drop_va)) = locate_sort_and_drop(img, ac_func) {
      out.emoji_sort_truncate_rva = Some(img.va_to_rva(sort_va));
      out.emoji_drop_slice_rva = Some(img.va_to_rva(drop_va));
   }

   if let Some((frec_va, frec_off, fav_off)) = locate_frecency_and_offsets(img, ac_func) {
      out.emoji_frecency_lookup_rva = Some(img.va_to_rva(frec_va));
      out.state_frecency_off = Some(frec_off);
      out.state_favorite_emojis_off = Some(fav_off);
   }
}

fn locate_emoji_autocomplete(
   img: &BinaryImage<'_>,
   anchors: &Wave4EmojiAnchors,
   all_refs: &[CodeRef],
) -> Option<Func> {
   let search_owners = owner_funcs_all(img, all_refs, &[&anchors.search_slots]);
   if search_owners.len() != 1 {
      return None;
   }
   let search_match_va = search_owners[0].0;

   let score_callers = caller_funcs_through_thunks(img, search_match_va);
   if score_callers.len() != 1 {
      return None;
   }
   let score_va = score_callers.iter().next().unwrap().0;

   let ac_owners: BTreeSet<Func> = owner_funcs_all(img, all_refs, &[&anchors.autocomplete_slots])
      .into_iter()
      .collect();
   let matches: Vec<Func> = caller_funcs_through_thunks(img, score_va)
      .into_iter()
      .filter(|f| ac_owners.contains(f))
      .collect();
   (matches.len() == 1).then(|| matches[0])
}

fn locate_sort_and_drop(img: &BinaryImage<'_>, ac_func: Func) -> Option<(u64, u64)> {
   let mut pairs = BTreeSet::new();
   for s_va in outgoing_calls_and_tails(img, ac_func) {
      let Some(fr_s) = img.find_function(s_va) else {
         continue;
      };
      let s = (fr_s.start, fr_s.end);
      if fr_s.start != s_va || size(s) > SORT_TRUNCATE_MAX_SIZE {
         continue;
      }
      let s_callees = ordered_outgoing_calls_and_tails(img, s);
      if s_callees.len() < 2 || !has_scored_emoji_stride(img, s) {
         continue;
      }
      let drop_va = *s_callees.last().unwrap();
      let Some(fr_d) = img.find_function(drop_va) else {
         continue;
      };
      let d = (fr_d.start, fr_d.end);
      if fr_d.start == drop_va && size(d) <= DROP_SLICE_MAX_SIZE && has_scored_emoji_stride(img, d)
      {
         pairs.insert((s_va, drop_va));
      }
   }
   (pairs.len() == 1).then(|| *pairs.iter().next().unwrap())
}

fn has_scored_emoji_stride(img: &BinaryImage<'_>, f: Func) -> bool {
   has_u32_imm_wide(img, f, SCORED_EMOJI_STRIDE_IMM)
      || (img.arch == Arch::X64 && has_x64_scored_emoji_stride(img, f))
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn x64_reg_id(r: iced_x86::Register) -> Option<usize> {
   use iced_x86::Register;
   match r {
      Register::RAX | Register::EAX => Some(0),
      Register::RCX | Register::ECX => Some(1),
      Register::RDX | Register::EDX => Some(2),
      Register::RBX | Register::EBX => Some(3),
      Register::RSP | Register::ESP => Some(4),
      Register::RBP | Register::EBP => Some(5),
      Register::RSI | Register::ESI => Some(6),
      Register::RDI | Register::EDI => Some(7),
      Register::R8 | Register::R8D => Some(8),
      Register::R9 | Register::R9D => Some(9),
      Register::R10 | Register::R10D => Some(10),
      Register::R11 | Register::R11D => Some(11),
      Register::R12 | Register::R12D => Some(12),
      Register::R13 | Register::R13D => Some(13),
      Register::R14 | Register::R14D => Some(14),
      Register::R15 | Register::R15D => Some(15),
      _ => None,
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn x64_imm_signed(insn: &iced_x86::Instruction, op: u32) -> Option<i64> {
   use iced_x86::OpKind;
   match insn.op_kind(op) {
      OpKind::Immediate8 => Some(insn.immediate8() as i8 as i64),
      OpKind::Immediate8to16 => Some(insn.immediate8to16() as i64),
      OpKind::Immediate8to32 => Some(insn.immediate8to32() as i64),
      OpKind::Immediate8to64 => Some(insn.immediate8to64()),
      OpKind::Immediate32 => Some(insn.immediate32() as i32 as i64),
      OpKind::Immediate32to64 => Some(insn.immediate32to64()),
      OpKind::Immediate64 => Some(insn.immediate64() as i64),
      _ => None,
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn has_x64_scored_emoji_stride(img: &BinaryImage<'_>, f: Func) -> bool {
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
   let mut factor = [0u8; 16];
   for insn in Decoder::with_ip(64, bytes, f.0, DecoderOptions::NONE) {
      let mn = insn.mnemonic();
      match mn {
         Mnemonic::Ret => factor = [0; 16],
         Mnemonic::Call => {
            let clobbered: &[usize] = if img.format == BinaryFormat::Pe {
               &[0, 1, 2, 8, 9, 10, 11]
            } else {
               &[0, 1, 2, 6, 7, 8, 9, 10, 11]
            };
            for &r in clobbered {
               factor[r] = 0;
            }
         },
         Mnemonic::Lea
            if insn.op0_kind() == OpKind::Register && insn.op1_kind() == OpKind::Memory =>
         {
            let base = insn.memory_base();
            let idx = insn.memory_index();
            let disp = insn.memory_displacement64();
            if !matches!(
               base,
               Register::None | Register::RIP | Register::EIP | Register::RSP | Register::ESP
            ) && idx == Register::None
               && disp == u64::from(SCORED_EMOJI_STRIDE_IMM)
            {
               return true;
            }
            let Some(rd) = x64_reg_id(insn.op0_register()) else {
               continue;
            };
            if base != Register::None && base == idx && insn.memory_index_scale() == 4 && disp == 0
            {
               if let Some(rn) = x64_reg_id(base) {
                  if factor[rn] == 16 {
                     return true;
                  }
                  factor[rd] = 5;
               } else {
                  factor[rd] = 0;
               }
            } else {
               factor[rd] = 0;
            }
         },
         Mnemonic::Shl if insn.op_count() == 2 && insn.op0_kind() == OpKind::Register => {
            let Some(rd) = x64_reg_id(insn.op0_register()) else {
               continue;
            };
            if x64_imm_signed(&insn, 1) == Some(4) {
               if factor[rd] == 5 {
                  return true;
               }
               factor[rd] = 16;
            } else {
               factor[rd] = 0;
            }
         },
         Mnemonic::Mov if insn.op0_kind() == OpKind::Register => {
            let Some(rd) = x64_reg_id(insn.op0_register()) else {
               continue;
            };
            factor[rd] = if insn.op1_kind() == OpKind::Register {
               x64_reg_id(insn.op1_register()).map_or(0, |rm| factor[rm])
            } else {
               0
            };
         },
         Mnemonic::Mul | Mnemonic::Div | Mnemonic::Idiv => {
            factor[0] = 0;
            factor[2] = 0;
         },
         Mnemonic::Cmp | Mnemonic::Test | Mnemonic::Push | Mnemonic::Bt | Mnemonic::Jmp => {},
         _ if insn.op_count() >= 1 && insn.op0_kind() == OpKind::Register => {
            if let Some(rd) = x64_reg_id(insn.op0_register()) {
               factor[rd] = 0;
            }
         },
         _ => {},
      }
   }
   false
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn has_x64_scored_emoji_stride(_img: &BinaryImage<'_>, _f: Func) -> bool {
   false
}

fn locate_frecency_and_offsets(img: &BinaryImage<'_>, ac_func: Func) -> Option<(u64, u32, u32)> {
   let frec_va = ordered_outgoing_calls_and_tails(img, ac_func)
      .into_iter()
      .next()?;
   let fr = img.find_function(frec_va)?;
   if fr.start != frec_va {
      return None;
   }
   let frec_func = (fr.start, fr.end);
   let idx = img.function_starts.binary_search(&frec_va).ok()?;
   if idx == 0 {
      return None;
   }
   let prev_start = img.function_starts[idx - 1];
   let prev_func = (prev_start, frec_va);

   let frec_seeds: &[u8] = match img.arch {
      Arch::Arm64 => &[func_decode::arg0_reg(img)],
      Arch::X64 => &[func_decode::arg1_reg(img)],
   };
   let prev_seeds: &[u8] = match img.arch {
      Arch::Arm64 => &[func_decode::arg0_reg(img)],
      Arch::X64 => &[func_decode::arg0_reg(img), func_decode::arg1_reg(img)],
   };
   let (frec_neg2, _) = state_off_cmps(img, frec_func, frec_seeds);
   let (prev_neg2, prev_neg1) = state_off_cmps(img, prev_func, prev_seeds);

   let matches: Vec<u32> = frec_neg2
      .into_iter()
      .filter(|off| {
         prev_neg2.contains(off)
            && off
               .checked_add(FAVORITE_EMOJIS_DELTA)
               .is_some_and(|fav| prev_neg1.contains(&fav))
      })
      .collect();
   let [frec_off] = matches.as_slice() else {
      return None;
   };
   Some((frec_va, *frec_off, *frec_off + FAVORITE_EMOJIS_DELTA))
}

/// Extracts `State` field offsets in `STATE_OFF_RANGE` loaded from `seed_regs`
/// (or aliases / split base offsets) and compared against `-2` or `-1`.
fn state_off_cmps(
   img: &BinaryImage<'_>,
   f: Func,
   seed_regs: &[u8],
) -> (BTreeSet<u32>, BTreeSet<u32>) {
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return (BTreeSet::new(), BTreeSet::new());
   };
   match img.arch {
      Arch::Arm64 => state_off_cmps_arm64(bytes, seed_regs),
      Arch::X64 => state_off_cmps_x64(f.0, bytes, img.format, seed_regs),
   }
}

fn state_off_cmps_arm64(bytes: &[u8], seed_regs: &[u8]) -> (BTreeSet<u32>, BTreeSet<u32>) {
   let mut neg2 = BTreeSet::new();
   let mut neg1 = BTreeSet::new();
   let mut base_offs = [None::<u32>; 32];
   for &r in seed_regs {
      if (r as usize) < 32 {
         base_offs[r as usize] = Some(0);
      }
   }
   let mut loaded_off = [None::<u32>; 32];

   for chunk in bytes.as_chunks::<4>().0 {
      let w = u32::from_le_bytes(*chunk);
      let rd = (w & 31) as usize;
      if (w & 0xFFE0_FFE0) == 0xAA00_03E0 {
         // MOV Xd, Xm
         let rm = ((w >> 16) & 31) as usize;
         base_offs[rd] = base_offs[rm];
         loaded_off[rd] = loaded_off[rm];
      } else if (w & 0xFF80_0000) == 0x9100_0000 && rd < 31 {
         // ADD Xd, Xn, #imm12[, lsl #12]
         let rn = ((w >> 5) & 31) as usize;
         let shift = if ((w >> 22) & 1) != 0 { 12 } else { 0 };
         let imm = ((w >> 10) & 0xFFF) << shift;
         base_offs[rd] = base_offs[rn].and_then(|b| b.checked_add(imm));
         loaded_off[rd] = None;
      } else if (w & 0xFFC0_0000) == 0xF940_0000 {
         // LDR Xt, [Xn, #imm12 * 8]
         let rn = ((w >> 5) & 31) as usize;
         let imm = ((w >> 10) & 0xFFF) * 8;
         loaded_off[rd] = base_offs[rn]
            .and_then(|b| b.checked_add(imm))
            .filter(|off| STATE_OFF_RANGE.contains(off) && off.is_multiple_of(8));
         base_offs[rd] = None;
      } else if (w & 0xFFC0_0000) == 0xA940_0000 {
         // LDP Xt1, Xt2, [Xn, #imm7 * 8] (signed offset, 64-bit)
         let rn = ((w >> 5) & 31) as usize;
         let rt2 = ((w >> 10) & 31) as usize;
         let pair = base_offs[rn].map(|base| {
            let imm7 = ((((w >> 15) & 0x7F) as i32) << 25) >> 25;
            let in_range = |d: i32| {
               base
                  .checked_add_signed(d)
                  .filter(|off| STATE_OFF_RANGE.contains(off) && off.is_multiple_of(8))
            };
            (in_range(imm7 * 8), in_range(imm7 * 8 + 8))
         });
         if pair.is_some() || !func_decode::is_stack_reg(Arch::Arm64, rn as u8) {
            let (off1, off2) = pair.unwrap_or((None, None));
            for (r, off) in [(rd, off1), (rt2, off2)] {
               if r < 31 {
                  loaded_off[r] = off;
                  base_offs[r] = None;
               }
            }
         }
      } else if (w & 0xFFE0_001F) == 0xB100_001F {
         // CMN Xn, #imm12 (sh == 0, Rd == XZR)
         let rn = ((w >> 5) & 31) as usize;
         let imm12 = (w >> 10) & 0xFFF;
         if let Some(off) = loaded_off[rn] {
            if imm12 == 2 {
               neg2.insert(off);
            } else if imm12 == 1 {
               neg1.insert(off);
            }
         }
      } else if (w & 0xFC00_0000) == 0x9400_0000 {
         // BL clears caller-saved state registers
         for r in 0..19 {
            base_offs[r] = None;
            loaded_off[r] = None;
         }
      } else if w == 0xD65F_03C0 {
         // Keep callee-saved aliases across early-return blocks and re-seed
         // entry argument regs for subsequent leaves in a gap.
         loaded_off = [None; 32];
         for &r in seed_regs {
            if (r as usize) < 32 {
               base_offs[r as usize] = Some(0);
            }
         }
      } else if (w & 0x7F80_0000) == 0x5280_0000 || (w & 0x7F80_0000) == 0x1280_0000 {
         base_offs[rd] = None;
         loaded_off[rd] = None;
      }
   }
   (neg2, neg1)
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn state_off_cmps_x64(
   start: u64,
   bytes: &[u8],
   format: BinaryFormat,
   seed_regs: &[u8],
) -> (BTreeSet<u32>, BTreeSet<u32>) {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };

   fn base_disp_off(insn: &iced_x86::Instruction, base_offs: &[Option<u32>; 16]) -> Option<u32> {
      if insn.memory_index() != Register::None || insn.memory_base() == Register::RIP {
         return None;
      }
      let base = x64_reg_id(insn.memory_base())?;
      let base_off = base_offs[base]?;
      let disp = u32::try_from(insn.memory_displacement64()).ok()?;
      base_off.checked_add(disp)
   }

   let mut neg2 = BTreeSet::new();
   let mut neg1 = BTreeSet::new();
   let mut base_offs = [None::<u32>; 16];
   for &r in seed_regs {
      if (r as usize) < 16 {
         base_offs[r as usize] = Some(0);
      }
   }
   let mut loaded_off = [None::<u32>; 16];

   for insn in Decoder::with_ip(64, bytes, start, DecoderOptions::NONE) {
      let mn = insn.mnemonic();
      match mn {
         Mnemonic::Ret => {
            loaded_off = [None; 16];
            for &r in seed_regs {
               if (r as usize) < 16 {
                  base_offs[r as usize] = Some(0);
               }
            }
         },
         Mnemonic::Call => {
            let clobbered: &[usize] = if format == BinaryFormat::Pe {
               &[0, 1, 2, 8, 9, 10, 11]
            } else {
               &[0, 1, 2, 6, 7, 8, 9, 10, 11]
            };
            for &r in clobbered {
               base_offs[r] = None;
               loaded_off[r] = None;
            }
         },
         Mnemonic::Lea
            if insn.op0_kind() == OpKind::Register && insn.op1_kind() == OpKind::Memory =>
         {
            let Some(rd) = x64_reg_id(insn.op0_register()) else {
               continue;
            };
            base_offs[rd] = base_disp_off(&insn, &base_offs);
            loaded_off[rd] = None;
         },
         Mnemonic::Mov if insn.op0_kind() == OpKind::Register => {
            let Some(rd) = x64_reg_id(insn.op0_register()) else {
               continue;
            };
            match insn.op1_kind() {
               OpKind::Register => {
                  if let Some(rm) = x64_reg_id(insn.op1_register()) {
                     base_offs[rd] = base_offs[rm];
                     loaded_off[rd] = loaded_off[rm];
                  } else {
                     base_offs[rd] = None;
                     loaded_off[rd] = None;
                  }
               },
               OpKind::Memory => {
                  loaded_off[rd] = (insn.memory_size().size() == 8)
                     .then(|| base_disp_off(&insn, &base_offs))
                     .flatten()
                     .filter(|off| STATE_OFF_RANGE.contains(off) && off.is_multiple_of(8));
                  base_offs[rd] = None;
               },
               _ => {
                  base_offs[rd] = None;
                  loaded_off[rd] = None;
               },
            }
         },
         Mnemonic::Cmp if insn.op_count() == 2 => {
            let Some(imm) = x64_imm_signed(&insn, 1) else {
               continue;
            };
            if imm != -2 && imm != -1 {
               continue;
            }
            let off_opt = match insn.op0_kind() {
               OpKind::Register => x64_reg_id(insn.op0_register()).and_then(|r| loaded_off[r]),
               OpKind::Memory => {
                  (insn.memory_size().size() == 8)
                     .then(|| base_disp_off(&insn, &base_offs))
                     .flatten()
                     .filter(|off| STATE_OFF_RANGE.contains(off) && off.is_multiple_of(8))
               },
               _ => None,
            };
            if let Some(off) = off_opt {
               if imm == -2 {
                  neg2.insert(off);
               } else {
                  neg1.insert(off);
               }
            }
         },
         _ => {},
      }
   }
   (neg2, neg1)
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn state_off_cmps_x64(
   _start: u64,
   _bytes: &[u8],
   _format: BinaryFormat,
   _seed_regs: &[u8],
) -> (BTreeSet<u32>, BTreeSet<u32>) {
   (BTreeSet::new(), BTreeSet::new())
}
