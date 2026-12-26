use std::{
   collections::HashSet,
   ops::Range,
};

use crate::image::{
   CodeRef,
   Section,
};

#[inline]
fn sign_extend(val: u64, bits: u32) -> i64 {
   let shift = 64 - bits;
   ((val << shift) as i64) >> shift
}

/// Decoded AArch64 instructions relevant to reference and layout scanning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm64Insn {
   Adrp {
      rd:   u8,
      page: u64,
   },
   Adr {
      rd:     u8,
      target: u64,
   },
   AddImm {
      rd:  u8,
      rn:  u8,
      imm: u64,
   },
   LdrImm {
      rt:     u8,
      rn:     u8,
      offset: u64,
      size:   u8,
   },
   StrImm {
      rt:     u8,
      rn:     u8,
      offset: u64,
      size:   u8,
   },
   Bl {
      target: u64,
   },
   B {
      target: u64,
   },
   Ret,
   Other,
}

#[inline]
pub fn decode_insn(pc: u64, word: u32) -> Arm64Insn {
   // ADRP / ADR: bits[28:24] == 0b10000
   if (word & 0x1F00_0000) == 0x1000_0000 {
      let rd = (word & 0x1F) as u8;
      let immlo = ((word >> 29) & 0x3) as u64;
      let immhi = ((word >> 5) & 0x7FFFF) as u64;
      let imm = sign_extend((immhi << 2) | immlo, 21);
      return if (word >> 31) != 0 {
         Arm64Insn::Adrp {
            rd,
            page: ((pc & !0xFFF) as i64).wrapping_add(imm << 12) as u64,
         }
      } else {
         Arm64Insn::Adr {
            rd,
            target: (pc as i64).wrapping_add(imm) as u64,
         }
      };
   }

   // ADD (immediate, 64-bit): bits[31:23] == 0b100100010 (sf=1, op=0, S=0,
   // 100010)
   if (word & 0xFF80_0000) == 0x9100_0000 {
      let shift = ((word >> 22) & 1) * 12;
      let imm12 = ((word >> 10) & 0xFFF) as u64;
      let rn = ((word >> 5) & 0x1F) as u8;
      let rd = (word & 0x1F) as u8;
      return Arm64Insn::AddImm {
         rd,
         rn,
         imm: imm12 << shift,
      };
   }

   // LDR/STR unsigned immediate (32-bit or 64-bit): bits[29:24] == 0b111001
   if (word & 0x3F00_0000) == 0x3900_0000 {
      let size_code = (word >> 30) & 3;
      let opc = (word >> 22) & 3;
      let imm12 = ((word >> 10) & 0xFFF) as u64;
      let rn = ((word >> 5) & 0x1F) as u8;
      let rt = (word & 0x1F) as u8;
      let byte_size = 1u8 << size_code;
      let offset = imm12 * (byte_size as u64);
      if opc == 1 {
         return Arm64Insn::LdrImm {
            rt,
            rn,
            offset,
            size: byte_size,
         };
      } else if opc == 0 {
         return Arm64Insn::StrImm {
            rt,
            rn,
            offset,
            size: byte_size,
         };
      }
   }

   // BL / B: bits[30:26] == 0b00101
   if (word & 0x7C00_0000) == 0x1400_0000 {
      let imm26 = sign_extend((word & 0x03FF_FFFF) as u64, 26) << 2;
      let target = (pc as i64).wrapping_add(imm26) as u64;
      return if (word >> 31) != 0 {
         Arm64Insn::Bl { target }
      } else {
         Arm64Insn::B { target }
      };
   }

   if word == 0xD65F_03C0 {
      return Arm64Insn::Ret;
   }

   Arm64Insn::Other
}

/// Scans `code` for `ADRP+ADD`, `ADRP+LDR`, and `ADR` references to any address
/// in `targets`.
pub fn find_references(code: &Section<'_>, targets: &HashSet<u64>) -> Vec<CodeRef> {
   find_references_with(code, targets, crate::index::workers_for(code.bytes.len()))
}

pub(crate) fn find_references_with(
   code: &Section<'_>,
   targets: &HashSet<u64>,
   workers: usize,
) -> Vec<CodeRef> {
   if targets.is_empty() {
      return Vec::new();
   }

   let words = code.bytes.as_chunks::<4>().0;
   if words.is_empty() {
      return Vec::new();
   }

   let mut target_pages = HashSet::with_capacity(targets.len());
   let mut min_t = u64::MAX;
   let mut max_t = 0u64;
   for &t in targets {
      min_t = min_t.min(t);
      max_t = max_t.max(t);
      target_pages.insert(t & !0xFFF);
   }
   let min_page = min_t & !0xFFF;
   let max_page = max_t & !0xFFF;

   let base_va = code.va;
   let parts = crate::index::split_work_with(words.len(), workers, |range: Range<usize>| {
      scan_arm64_refs_range(
         base_va,
         words,
         range,
         targets,
         &target_pages,
         min_t,
         max_t,
         min_page,
         max_page,
      )
   });
   parts.into_iter().flatten().collect()
}

/// Finds the earliest word index `<= start` whose `ADRP` state could still be
/// live at `start`.
///
/// Every non-`ADRP`/`ADR` instruction either resets `active_mask = 0`
/// (`B`/`BL`/`RET`) or decays every active register's TTL by 1 (from at most
/// 12). Therefore, walking back past a `B`/`BL`/`RET` or past 12
/// non-`ADRP`/`ADR` instructions guarantees an identical register state at
/// `start` to scanning sequentially from word 0.
fn find_warmup_start(words: &[[u8; 4]], start: usize) -> usize {
   let mut non_adr = 0u8;
   let mut idx = start;
   while idx > 0 {
      idx -= 1;
      let word = u32::from_le_bytes(words[idx]);
      if (word & 0x1F00_0000) == 0x1000_0000 {
         continue;
      }
      if (word & 0x7C00_0000) == 0x1400_0000 || word == 0xD65F_03C0 {
         return idx + 1;
      }
      non_adr += 1;
      if non_adr >= 12 {
         return idx + 1;
      }
   }
   0
}

#[allow(clippy::too_many_arguments)]
fn scan_arm64_refs_range(
   base_va: u64,
   words: &[[u8; 4]],
   range: Range<usize>,
   targets: &HashSet<u64>,
   target_pages: &HashSet<u64>,
   min_t: u64,
   max_t: u64,
   min_page: u64,
   max_page: u64,
) -> Vec<CodeRef> {
   let mut refs = Vec::new();
   // Track last ADRP page per register (x0..x30) + remaining window (in insns).
   let mut reg_page = [0u64; 32];
   let mut reg_ttl = [0u8; 32];
   let mut active_mask: u32 = 0;

   let emit_from = range.start;
   let warmup_start = find_warmup_start(words, emit_from);

   for (off, chunk) in words[warmup_start..range.end].iter().enumerate() {
      let idx = warmup_start + off;
      let word = u32::from_le_bytes(*chunk);
      let pc = base_va + (idx as u64) * 4;

      // Fast check for ADRP / ADR (bits[28:24] == 0x10).
      if (word & 0x1F00_0000) == 0x1000_0000 {
         let rd = (word & 0x1F) as usize;
         let immlo = ((word >> 29) & 0x3) as u64;
         let immhi = ((word >> 5) & 0x7FFFF) as u64;
         let imm = sign_extend((immhi << 2) | immlo, 21);
         if (word >> 31) != 0 {
            let page = ((pc & !0xFFF) as i64).wrapping_add(imm << 12) as u64;
            if page >= min_page && page <= max_page && target_pages.contains(&page) {
               reg_page[rd] = page;
               reg_ttl[rd] = 12;
               active_mask |= 1u32 << rd;
            } else if (active_mask & (1u32 << rd)) != 0 {
               reg_ttl[rd] = 0;
               active_mask &= !(1u32 << rd);
            }
         } else if idx >= emit_from {
            let target = (pc as i64).wrapping_add(imm) as u64;
            if target >= min_t && target <= max_t && targets.contains(&target) {
               refs.push(CodeRef {
                  insn_va:   pc,
                  target_va: target,
               });
            }
         }
         continue;
      }

      if active_mask == 0 {
         continue;
      }

      // ADD (immediate, 64-bit)
      if (word & 0xFF80_0000) == 0x9100_0000 {
         let rn = ((word >> 5) & 0x1F) as usize;
         let rd = (word & 0x1F) as usize;
         if idx >= emit_from && (active_mask & (1u32 << rn)) != 0 {
            let shift = ((word >> 22) & 1) * 12;
            let imm12 = ((word >> 10) & 0xFFF) as u64;
            let cand = reg_page[rn].wrapping_add(imm12 << shift);
            if cand >= min_t && cand <= max_t && targets.contains(&cand) {
               refs.push(CodeRef {
                  insn_va:   pc,
                  target_va: cand,
               });
            }
         }
         if rd != rn && (active_mask & (1u32 << rd)) != 0 {
            reg_ttl[rd] = 0;
            active_mask &= !(1u32 << rd);
         }
      } else if (word & 0x3FC0_0000) == 0x3940_0000 {
         // LDR unsigned immediate (1/2/4/8 byte)
         let rn = ((word >> 5) & 0x1F) as usize;
         let rt = (word & 0x1F) as usize;
         if idx >= emit_from && (active_mask & (1u32 << rn)) != 0 {
            let size_code = (word >> 30) & 3;
            let imm12 = ((word >> 10) & 0xFFF) as u64;
            let cand = reg_page[rn].wrapping_add(imm12 << size_code);
            if cand >= min_t && cand <= max_t && targets.contains(&cand) {
               refs.push(CodeRef {
                  insn_va:   pc,
                  target_va: cand,
               });
            }
         }
         if rt != rn && (active_mask & (1u32 << rt)) != 0 {
            reg_ttl[rt] = 0;
            active_mask &= !(1u32 << rt);
         }
      } else if (word & 0x7C00_0000) == 0x1400_0000 || word == 0xD65F_03C0 {
         // Branch / Call / Ret resets ADRP tracking.
         active_mask = 0;
         continue;
      }

      // Decay active ADRP TTLs.
      let mut m = active_mask;
      while m != 0 {
         let r = m.trailing_zeros() as usize;
         m &= m - 1;
         reg_ttl[r] = reg_ttl[r].saturating_sub(1);
         if reg_ttl[r] == 0 {
            active_mask &= !(1u32 << r);
         }
      }
   }

   refs
}

/// Checks if a function's tail loads a 32-bit value from the returned pointer
/// (`SemanticColors::get`) vs returning the `&mut u32` pointer directly
/// (`SemanticColors::get_mut`).
pub fn function_returns_loaded_u32(code: &Section<'_>, func_start: u64, func_end: u64) -> bool {
   let Some(bytes) = code.slice_at(func_start, (func_end - func_start) as usize) else {
      return false;
   };
   let mut saw_ldr_w0_from_x0_or_x8 = false;
   let insns: Vec<u32> = bytes
      .as_chunks::<4>()
      .0
      .iter()
      .map(|c| u32::from_le_bytes(*c))
      .collect();
   for (i, &w) in insns.iter().enumerate() {
      if w == 0xD65F_03C0 && i >= 1 {
         // Inspect up to 24 instructions before RET for 32-bit load into w0/w1
         // (epilogue can restore 6+ register pairs).
         let win_start = i.saturating_sub(24);
         for &prev in &insns[win_start..i] {
            // `ldr w0, [xn, #imm]` or `ldr w1, [xn, #imm]`: bits[31:22] ==
            // 0b1011100101 (0x2e5)
            if (prev & 0xFFC0_0000) == 0xB940_0000 {
               let rt = prev & 0x1F;
               let rn = (prev >> 5) & 0x1F;
               // Ignore stack restores (rn == sp == 31).
               if (rt == 0 || rt == 1) && rn != 31 {
                  saw_ldr_w0_from_x0_or_x8 = true;
               }
            }
         }
      }
   }
   saw_ldr_w0_from_x0_or_x8
}
