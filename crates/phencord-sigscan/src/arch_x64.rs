use std::collections::HashSet;

use crate::image::{
   CodeRef,
   Section,
};

/// Scans x86-64 code for RIP-relative `LEA` / `MOV` / SSE load references to
/// any VA in `targets`.
pub fn find_references(code: &Section<'_>, targets: &HashSet<u64>) -> Vec<CodeRef> {
   if targets.is_empty() || code.bytes.len() < 7 {
      return Vec::new();
   }

   let min_t = *targets.iter().min().unwrap();
   let max_t = *targets.iter().max().unwrap();

   let mut refs = Vec::new();
   let bytes = code.bytes;
   let base_va = code.va;

   // Fast byte scan for RIP-relative addressing (ModRM mod=00, rm=101 ->
   // (b & 0xc7) == 0x05):
   // - REX.W (0x48/0x4c) + LEA (0x8d) / MOV (0x8b)
   // - [66|F2|F3] [REX] 0F (10|28) (movups/movupd/movss/movsd/movaps/movapd)
   // - (66|F3) [REX] 0F 6F (movdqa/movdqu)
   // SSE forms match at the `0F` byte so preceding prefixes cannot emit
   // duplicate hits.
   for i in 0..bytes.len() - 6 {
      let b0 = bytes[i];
      let insn_start = if b0 == 0x48 || b0 == 0x4C {
         let op = bytes[i + 1];
         if op != 0x8D && op != 0x8B {
            continue;
         }
         i
      } else if b0 == 0x0F {
         let op = bytes[i + 1];
         if op != 0x10 && op != 0x28 && op != 0x6F {
            continue;
         }
         let Some(start) = sse_insn_start(bytes, i, op) else {
            continue;
         };
         start
      } else {
         continue;
      };
      let modrm = bytes[i + 2];
      if (modrm & 0xC7) != 0x05 {
         continue;
      }
      let disp = i32::from_le_bytes(bytes[i + 3..i + 7].try_into().unwrap()) as i64;
      let next_rip = base_va + (i + 7) as u64;
      let cand = (next_rip as i64).wrapping_add(disp) as u64;
      if cand >= min_t && cand <= max_t && targets.contains(&cand) {
         refs.push(CodeRef {
            insn_va:   base_va + insn_start as u64,
            target_va: cand,
         });
      }
   }

   refs
}

#[inline]
fn sse_insn_start(bytes: &[u8], op_0f_idx: usize, op: u8) -> Option<usize> {
   let mut start = op_0f_idx;
   if start >= 1 && (0x40..=0x4F).contains(&bytes[start - 1]) {
      start -= 1;
   }
   match op {
      0x10 | 0x28 => {
         if start >= 1 && matches!(bytes[start - 1], 0x66 | 0xF2 | 0xF3) {
            start -= 1;
         }
         Some(start)
      },
      0x6F => {
         if start >= 1 && matches!(bytes[start - 1], 0x66 | 0xF3) {
            Some(start - 1)
         } else {
            None
         }
      },
      _ => None,
   }
}

/// Checks if an x86-64 function's epilogue dereferences a 32-bit color value
/// (`mov eax, [reg]`) vs returning `&mut u32` pointer directly.
pub fn function_returns_loaded_u32(code: &Section<'_>, func_start: u64, func_end: u64) -> bool {
   let Some(bytes) = code.slice_at(func_start, (func_end - func_start) as usize) else {
      return false;
   };
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   {
      use iced_x86::{
         Decoder,
         DecoderOptions,
         Mnemonic,
         OpKind,
         Register,
      };
      let mut dec = Decoder::with_ip(64, bytes, func_start, DecoderOptions::NONE);
      let mut insns = Vec::new();
      while dec.can_decode() {
         insns.push(dec.decode());
      }
      for (i, insn) in insns.iter().enumerate() {
         if insn.mnemonic() == Mnemonic::Ret && i >= 1 {
            let win_start = i.saturating_sub(32);
            for prev in &insns[win_start..i] {
               if prev.mnemonic() == Mnemonic::Mov
                  && prev.op0_kind() == OpKind::Register
                  && matches!(prev.op0_register(), Register::EAX | Register::EDX)
                  && prev.op1_kind() == OpKind::Memory
                  && prev.memory_base() != Register::RSP
                  && prev.memory_base() != Register::RBP
               {
                  return true;
               }
            }
         }
      }
      false
   }
   #[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
   {
      let _ = bytes;
      false
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn emit_rip_rel(out: &mut Vec<u8>, base_va: u64, prefix: &[u8], target_va: u64) -> u64 {
      let insn_va = base_va + out.len() as u64;
      out.extend_from_slice(prefix);
      let next_rip = base_va + out.len() as u64 + 4;
      let disp = (target_va as i64 - next_rip as i64) as i32;
      out.extend_from_slice(&disp.to_le_bytes());
      insn_va
   }

   #[test]
   fn finds_sse_rip_relative_loads_without_duplicates() {
      let base_va = 0x10_0000;
      let t1 = 0x20_0100;
      let t2 = 0x20_0200;
      let t3 = 0x20_0300;
      let t4 = 0x20_0400;
      let t5 = 0x20_0500;
      let t6 = 0x20_0600;
      let t_ignored = 0x20_0700;
      let mut bytes = Vec::new();
      let va1 = emit_rip_rel(&mut bytes, base_va, &[0x0F, 0x10, 0x05], t1);
      let va2 = emit_rip_rel(&mut bytes, base_va, &[0x0F, 0x28, 0x05], t2);
      let va3 = emit_rip_rel(&mut bytes, base_va, &[0x66, 0x0F, 0x6F, 0x05], t3);
      let va4 = emit_rip_rel(&mut bytes, base_va, &[0xF3, 0x44, 0x0F, 0x6F, 0x05], t4);
      let va5 = emit_rip_rel(&mut bytes, base_va, &[0x66, 0x44, 0x0F, 0x10, 0x0D], t5);
      let va6 = emit_rip_rel(&mut bytes, base_va, &[0xF2, 0x0F, 0x10, 0x15], t6);
      // Unprefixed `0F 6F 05` (MMX movq) must not match.
      emit_rip_rel(&mut bytes, base_va, &[0x0F, 0x6F, 0x05], t_ignored);
      // `F2` prefix on `0F 6F 05` must not match.
      emit_rip_rel(&mut bytes, base_va, &[0xF2, 0x0F, 0x6F, 0x05], t_ignored);
      // REX without `66`/`F3` on `0F 6F 05` must not match.
      emit_rip_rel(&mut bytes, base_va, &[0x44, 0x0F, 0x6F, 0x05], t_ignored);

      let sec = Section {
         name:       ".text".to_owned(),
         va:         base_va,
         bytes:      &bytes,
         executable: true,
      };
      let targets = HashSet::from([t1, t2, t3, t4, t5, t6, t_ignored]);
      let refs = find_references(&sec, &targets);
      assert_eq!(refs, vec![
         CodeRef {
            insn_va:   va1,
            target_va: t1,
         },
         CodeRef {
            insn_va:   va2,
            target_va: t2,
         },
         CodeRef {
            insn_va:   va3,
            target_va: t3,
         },
         CodeRef {
            insn_va:   va4,
            target_va: t4,
         },
         CodeRef {
            insn_va:   va5,
            target_va: t5,
         },
         CodeRef {
            insn_va:   va6,
            target_va: t6,
         },
      ]);
   }
}
