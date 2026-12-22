//! Standalone AccessGate, ManaTheme, and Gateway signature locators.

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use super::{
   ACCESS_EXPERIMENTS,
   AccessGateSigs,
   GatewaySigs,
   ManaThemeSigs,
   find_access_gate_slots,
   find_code_refs,
   fn_returns_loaded_u32,
};
use crate::{
   func_decode::{
      self,
      Step,
      StepOp,
   },
   image::BinaryImage,
};

/// Locates Phoenix access-gate evaluator functions in the binary.
pub fn locate_access_gate(img: &BinaryImage<'_>) -> Result<AccessGateSigs, String> {
   let mut direct_slots = HashSet::new();
   let mut struct_slots = HashSet::new();
   let mut matched = Vec::new();

   for &exp in ACCESS_EXPERIMENTS {
      let vas: HashSet<u64> = img
         .find_bytes_in_rodata(exp.as_bytes())
         .into_iter()
         .collect();
      if vas.is_empty() {
         continue;
      }
      matched.push(exp.to_owned());
      let (direct, structs) = find_access_gate_slots(img, &vas, exp.len() as u64);
      direct_slots.extend(direct);
      struct_slots.extend(structs);
   }

   if matched.is_empty() {
      return Err("no phoenix-app-access experiment strings found".to_owned());
   }
   if direct_slots.is_empty() && struct_slots.is_empty() {
      return Err("experiment strings found, but no descriptor table slots matched".to_owned());
   }

   let mut targets = direct_slots.clone();
   targets.extend(&struct_slots);
   let refs = find_code_refs(img, &targets);
   let mut direct_funcs = BTreeSet::new();
   let mut struct_funcs = BTreeSet::new();
   for r in refs {
      if let Some(range) = img.find_function(r.insn_va) {
         let rva = img.va_to_rva(range.start);
         if direct_slots.contains(&r.target_va) {
            direct_funcs.insert(rva);
         } else {
            struct_funcs.insert(rva);
         }
      }
   }
   let direct_bool: BTreeSet<u64> = direct_funcs
      .into_iter()
      .filter(|&rva| is_bool_access_gate(img, rva))
      .collect();
   let struct_bool: BTreeSet<u64> = struct_funcs
      .into_iter()
      .filter(|&rva| is_bool_access_gate(img, rva))
      .collect();
   let funcs = if direct_bool.is_empty() {
      struct_bool
   } else {
      direct_bool
   };

   if funcs.is_empty() {
      return Err(
         "descriptor slots found, but no bool-returning access gate functions matched".to_owned(),
      );
   }

   Ok(AccessGateSigs {
      evaluator_rvas:      funcs.into_iter().collect(),
      matched_experiments: matched,
   })
}

/// Returns `true` when the function at `rva` only produces `Option<bool>`
/// values (`0`, `1`, or `2`) in its return register (`w0`/`x0` on arm64,
/// `al`/`eax`/`rax` on x64) across all reachable `ret` paths.
///
/// Rejects non-bool enum evaluators such as `2.0.101991`'s `0xb06f4a4`, which
/// returns enum variants `3`/`4`/`5`/`0xff` (`mov w19, #4; ...; mov x0, x19;
/// ret`) and would be corrupted by `patch_return_true`.
pub(super) fn is_bool_access_gate(img: &BinaryImage<'_>, rva: u64) -> bool {
   let va = img.base_va.wrapping_add(rva);
   let Some(range) = img.find_function(va) else {
      return false;
   };
   let steps = func_decode::decode_func(img, range.start, range.end);
   if steps.is_empty() {
      return false;
   }
   let va_to_idx: BTreeMap<u64, usize> = steps
      .iter()
      .enumerate()
      .map(|(idx, s)| (s.va, idx))
      .collect();
   let callee_saved_mask: u32 = match (img.arch, img.format) {
      (crate::image::Arch::Arm64, _) => (19..=28).fold(0u32, |m, r| m | (1u32 << r)),
      (crate::image::Arch::X64, crate::image::BinaryFormat::Pe) => {
         [3, 5, 6, 7, 12, 13, 14, 15]
            .into_iter()
            .fold(0u32, |m, r| m | (1u32 << r))
      },
      (crate::image::Arch::X64, _) => {
         [3, 5, 12, 13, 14, 15]
            .into_iter()
            .fold(0u32, |m, r| m | (1u32 << r))
      },
   };
   let mut in_mask = vec![0u32; steps.len()];
   let mut visited = vec![false; steps.len()];
   let mut worklist = vec![0usize];
   visited[0] = true;

   let mut saw_ret = false;
   while let Some(idx) = worklist.pop() {
      let step = steps[idx];
      let mut out_mask = in_mask[idx];
      let bit = |r: u8| -> u32 { if r < 32 { 1u32 << r } else { 0 } };
      match step.op {
         StepOp::MovImm { reg, value } => {
            let b = bit(reg);
            if value >= 3 {
               out_mask |= b;
            } else {
               out_mask &= !b;
            }
         },
         StepOp::MovReg { rd, rm } => {
            let db = bit(rd);
            if (out_mask & bit(rm)) != 0 {
               out_mask |= db;
            } else {
               out_mask &= !db;
            }
         },
         StepOp::Load { reg, .. } | StepOp::Addr { reg, .. } | StepOp::AddImm { rd: reg, .. } => {
            out_mask &= !bit(reg);
         },
         StepOp::Call { .. } => {
            out_mask &= callee_saved_mask;
         },
         StepOp::Ret => {
            saw_ret = true;
            if (out_mask & 1) != 0 {
               return false;
            }
            continue;
         },
         StepOp::Jump { target } => {
            if let Some(&dst) = va_to_idx.get(&target) {
               if !visited[dst] || (out_mask & !in_mask[dst]) != 0 {
                  visited[dst] = true;
                  in_mask[dst] |= out_mask;
                  worklist.push(dst);
               }
            }
            continue;
         },
         StepOp::CondBranch { target } => {
            if let Some(&dst) = va_to_idx.get(&target) {
               if !visited[dst] || (out_mask & !in_mask[dst]) != 0 {
                  visited[dst] = true;
                  in_mask[dst] |= out_mask;
                  worklist.push(dst);
               }
            }
         },
         StepOp::IndirectBranch => continue,
         StepOp::PreIdxLoad { .. } | StepOp::Store { .. } | StepOp::Other => {},
      }
      let next = idx + 1;
      if next < steps.len() && (!visited[next] || (out_mask & !in_mask[next]) != 0) {
         visited[next] = true;
         in_mask[next] |= out_mask;
         worklist.push(next);
      }
   }
   saw_ret
}

/// Locates `ManaTheme` global accessors and `SemanticColors::get` / `get_mut`.
pub fn locate_mana_theme(img: &BinaryImage<'_>) -> Result<ManaThemeSigs, String> {
   let mana_anchor = b"mana_gpui::theme::ManaTheme";
   let tok_a = b"activity-timebar-progress-background";
   let tok_b = b"android-navigation-bar-background";
   let tok_c = b"android-navigation-scrim-background";

   let mana_vas: HashSet<u64> = img.find_bytes_in_rodata(mana_anchor).into_iter().collect();
   let tok_a_vas: HashSet<u64> = img.find_bytes_in_rodata(tok_a).into_iter().collect();
   let tok_b_vas: HashSet<u64> = img.find_bytes_in_rodata(tok_b).into_iter().collect();
   let tok_c_vas: HashSet<u64> = img.find_bytes_in_rodata(tok_c).into_iter().collect();

   if mana_vas.is_empty() {
      return Err("missing mana_gpui::theme::ManaTheme string anchor".to_owned());
   }

   // Batch all target VAs into a SINGLE linear code pass for speed (~120ms on
   // 340MB binary).
   let mut all_targets = HashSet::new();
   all_targets.extend(&mana_vas);
   all_targets.extend(&tok_a_vas);
   all_targets.extend(&tok_b_vas);
   all_targets.extend(&tok_c_vas);

   let refs = find_code_refs(img, &all_targets);

   let mut mana_funcs = BTreeSet::new();
   let mut tok_hits: BTreeMap<u64, (u64, u8)> = BTreeMap::new();

   for r in refs {
      let Some(range) = img.find_function(r.insn_va) else {
         continue;
      };
      if mana_vas.contains(&r.target_va) {
         mana_funcs.insert(img.va_to_rva(range.start));
      }
      let mut bit = 0u8;
      if tok_a_vas.contains(&r.target_va) {
         bit |= 1;
      }
      if tok_b_vas.contains(&r.target_va) {
         bit |= 2;
      }
      if tok_c_vas.contains(&r.target_va) {
         bit |= 4;
      }
      if bit != 0 {
         let entry = tok_hits.entry(range.start).or_insert((range.end, 0));
         entry.1 |= bit;
      }
   }

   let semantic_candidates: Vec<(u64, u64)> = tok_hits
      .into_iter()
      .filter(|(_, (_, mask))| *mask == 0b111)
      .map(|(start, (end, _))| (start, end))
      .collect();

   let mut semantic_get_rva = None;
   let mut semantic_get_mut_rva = None;
   for &(start, end) in &semantic_candidates {
      if fn_returns_loaded_u32(img, start, end) {
         semantic_get_rva = Some(img.va_to_rva(start));
      } else {
         semantic_get_mut_rva = Some(img.va_to_rva(start));
      }
   }

   Ok(build_mana_theme_sigs(
      img,
      &mana_funcs,
      semantic_get_mut_rva,
      semantic_get_rva,
      semantic_candidates.len(),
   ))
}

pub(super) fn build_mana_theme_sigs(
   img: &BinaryImage<'_>,
   mana_funcs: &BTreeSet<u64>,
   semantic_get_mut_rva: Option<u64>,
   semantic_get_rva: Option<u64>,
   semantic_anchor_count: usize,
) -> ManaThemeSigs {
   fn find_mana_stride(img: &BinaryImage<'_>, steps: &[Step]) -> Option<usize> {
      steps.iter().find_map(|s| {
         match s.op {
            StepOp::MovImm { value, .. } if (0x100..=0x300).contains(&value) && value % 8 == 0 => {
               Some(value as usize)
            },
            // x64 computes last element of `Vec<ManaTheme>` via `add rax,
            // -0x180` (never stack `sub rsp`).
            StepOp::AddImm { rd, rn, imm }
               if !func_decode::is_stack_reg(img.arch, rd)
                  && !func_decode::is_stack_reg(img.arch, rn)
                  && (-0x300..=-0x100).contains(&imm)
                  && (-imm) % 8 == 0 =>
            {
               Some((-imm) as usize)
            },
            _ => None,
         }
      })
   }

   let arg0 = func_decode::arg0_reg(img);
   let mut active_theme_rva = None;
   let mut global_theme_rva = None;
   let mut mana_theme_bytes = 0x180usize;

   for &rva in mana_funcs {
      let va = img.base_va + rva;
      let Some(range) = img.find_function(va) else {
         continue;
      };
      let fn_size = range.end.saturating_sub(range.start);
      let steps = func_decode::decode_func(img, range.start, range.end);

      // `active_theme` & `App::global::<ManaTheme>` both take `app: &App` in
      // arg0 (`x0` on arm64, `rcx` on Win64, `rdi` on SysV x64) and inspect
      // `app.globals` at `+0x380..=0x680`.
      let mut app_regs = HashSet::new();
      app_regs.insert(arg0);
      let mut arg0_is_app = false;
      for s in steps.iter().take(32) {
         match s.op {
            StepOp::MovReg { rd, rm } => {
               if app_regs.contains(&rm) {
                  app_regs.insert(rd);
               } else {
                  app_regs.remove(&rd);
               }
            },
            StepOp::Load {
               base,
               offset,
               size: 8,
               ..
            } if app_regs.contains(&base) && (0x380..=0x680).contains(&offset) => {
               arg0_is_app = true;
               break;
            },
            _ => {},
         }
      }
      if !arg0_is_app {
         continue;
      }

      // `active_theme` checks the `Vec<ManaTheme>` override stack (stride
      // `0x100..=0x300`, `0x180` in 2.0.101081).
      if let Some(st) = find_mana_stride(img, &steps) {
         if active_theme_rva.is_none() {
            active_theme_rva = Some(rva);
            mana_theme_bytes = st;
         }
      } else if fn_size <= 0x240 && global_theme_rva.is_none() {
         global_theme_rva = Some(rva);
      }
   }

   // On Windows x64, `active_theme(app)` calls `App::global::<ManaTheme>(app)`
   // instead of inlining its panic string, so locate `active_theme` among
   // compact callers of `global_theme`.
   if active_theme_rva.is_none() {
      if let Some(grva) = global_theme_rva {
         let mut targets = HashSet::new();
         targets.insert(img.base_va + grva);
         let callers = func_decode::find_callers(img, &targets);
         let mut seen = HashSet::new();
         for (site, _) in callers {
            let Some(range) = img.find_function(site) else {
               continue;
            };
            if !seen.insert(range.start) {
               continue;
            }
            let fn_size = range.end.saturating_sub(range.start);
            if fn_size > 0x300 {
               continue;
            }
            let steps = func_decode::decode_func(img, range.start, range.end);
            if let Some(st) = find_mana_stride(img, &steps) {
               active_theme_rva = Some(img.va_to_rva(range.start));
               mana_theme_bytes = st;
               break;
            }
         }
      }
   }

   // Measure `SemanticColors` table byte length from the largest `AddImm`
   // offset in `get_mut` / `get`. Behind the last `u32` colour sits the table's
   // `f32` saturation. A copy that stops before it reads as saturation 0, and
   // Discord then paints presence dots, badges and other fixed colours grey.
   let mut max_off = 0usize;
   for rva in [semantic_get_mut_rva, semantic_get_rva]
      .into_iter()
      .flatten()
   {
      let va = img.base_va + rva;
      for s in func_decode::decode_func_at(img, va) {
         if let StepOp::AddImm { imm, .. } = s.op {
            if imm > 0 && imm <= 0x3FFC && imm % 4 == 0 {
               max_off = max_off.max(imm as usize);
            }
         }
      }
      if max_off > 0 {
         break;
      }
   }
   let semantic_table_bytes = if max_off > 0 { max_off + 8 } else { 0xBC0 };

   // Decode tag-1 semantic storage offset (`0x40` on 2.0.101081, `0x70` on
   // 2.0.101686) from callers of `active_theme` (`ldp/mov tag, ptr, [theme +
   // 0x10]; tag == 1 => ptr + off`).
   let mut tag1_votes: BTreeMap<usize, usize> = BTreeMap::new();
   if let Some(arva) = active_theme_rva.or(global_theme_rva) {
      let mut targets = HashSet::new();
      targets.insert(img.base_va + arva);
      let callers = func_decode::find_callers(img, &targets);
      for &(site, _) in callers.iter().take(48) {
         let Some(range) = img.find_function(site) else {
            continue;
         };
         let steps = func_decode::decode_func(img, range.start, range.end);
         let Some(pos) = steps.iter().position(|s| s.va == site) else {
            continue;
         };
         let mut saw_0x10 = false;
         let mut cand_off = None;
         for s in steps[pos + 1..].iter().take(16) {
            if let StepOp::AddImm { rd, rn, imm } = s.op {
               if !func_decode::is_stack_reg(img.arch, rd)
                  && !func_decode::is_stack_reg(img.arch, rn)
                  && imm > 0
                  && imm % 8 == 0
               {
                  if imm == 0x10 {
                     saw_0x10 = true;
                  } else if (0x20..=0x200).contains(&imm) && cand_off.is_none() {
                     cand_off = Some(imm as usize);
                  }
               }
            }
         }
         if saw_0x10 {
            if let Some(off) = cand_off {
               *tag1_votes.entry(off).or_insert(0) += 1;
            }
         }
      }
   }
   let semantic_tag1_offset = tag1_votes
      .into_iter()
      .max_by_key(|&(_, count)| count)
      .map(|(off, _)| off)
      .unwrap_or(0x40);

   ManaThemeSigs {
      mana_theme_ref_rvas: mana_funcs.iter().copied().collect(),
      active_theme_rva,
      global_theme_rva,
      mana_theme_bytes,
      semantic_get_mut_rva,
      semantic_get_rva,
      semantic_table_bytes,
      semantic_anchor_count,
      semantic_tag1_offset,
   }
}

/// Locates Gateway `SocketSink` and `DispatchObserver` anchor functions.
pub fn locate_gateway(img: &BinaryImage<'_>) -> Result<GatewaySigs, String> {
   let adopt_vas: HashSet<u64> = img
      .find_bytes_in_rodata(b"gateway connect adopted the early socket")
      .into_iter()
      .collect();
   let dispatch_vas: HashSet<u64> = img
      .find_bytes_in_rodata(b"dispatch observer panicked")
      .into_iter()
      .collect();

   if adopt_vas.is_empty() && dispatch_vas.is_empty() {
      return Err("missing gateway string anchors".to_owned());
   }

   let mut all = HashSet::new();
   all.extend(&adopt_vas);
   all.extend(&dispatch_vas);
   let refs = find_code_refs(img, &all);

   let mut adopt_funcs = BTreeSet::new();
   let mut dispatch_funcs = BTreeSet::new();
   for r in refs {
      let Some(range) = img.find_function(r.insn_va) else {
         continue;
      };
      if adopt_vas.contains(&r.target_va) {
         adopt_funcs.insert(img.va_to_rva(range.start));
      }
      if dispatch_vas.contains(&r.target_va) {
         dispatch_funcs.insert(img.va_to_rva(range.start));
      }
   }

   Ok(GatewaySigs {
      socket_adopt_rvas:      adopt_funcs.into_iter().collect(),
      dispatch_observer_rvas: dispatch_funcs.into_iter().collect(),
   })
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::image::{
      Arch,
      BinaryFormat,
      PointerMode,
      Section,
   };

   fn single_fn_img(arch: Arch, format: BinaryFormat, code: &[u8]) -> BinaryImage<'_> {
      let base = 0x1_0000_1000u64;
      BinaryImage {
         format,
         arch,
         base_va: base,
         slide: 0,
         text: Section {
            name:       ".text".to_owned(),
            va:         base,
            bytes:      code,
            executable: true,
         },
         rodata: Vec::new(),
         data: Vec::new(),
         function_starts: vec![base, base + code.len() as u64],
         pointer_mode: PointerMode::Direct,
         relocs: Vec::new(),
         build_id: None,
      }
   }

   #[test]
   fn is_bool_access_gate_accepts_option_bool_and_rejects_enums_arm64() {
      // Option<bool> returning 2 or `and w0, w9, #1` -> accepted.
      let good: Vec<u8> = [
         0x5280_0040u32, // mov w0, #2
         0xD65F_03C0,    // ret
      ]
      .iter()
      .flat_map(|w| w.to_le_bytes())
      .collect();
      assert!(is_bool_access_gate(
         &single_fn_img(Arch::Arm64, BinaryFormat::MachO, &good),
         0
      ));

      // `mov w0, #0x40; bl +8; mov w0, #1; ret` -> call clears w0, accepted.
      let call_then_bool: Vec<u8> = [
         0x5280_0800u32, // mov w0, #0x40
         0x9400_0003,    // bl +12 (skip to nop)
         0x5280_0020,    // mov w0, #1
         0xD65F_03C0,    // ret
         0xD65F_03C0,    // ret (dummy callee)
      ]
      .iter()
      .flat_map(|w| w.to_le_bytes())
      .collect();
      assert!(is_bool_access_gate(
         &single_fn_img(Arch::Arm64, BinaryFormat::MachO, &call_then_bool),
         0
      ));

      // Enum returning 4, 5, or 0xff directly or via callee-saved x19 ->
      // rejected.
      for (name, mov_w19) in [
         ("4", 0x5280_0093u32),
         ("5", 0x5280_00B3u32),
         ("0xff", 0x5280_1FF3u32),
      ] {
         let indirect: Vec<u8> = [
            mov_w19,     // mov w19, #(4|5|0xff)
            0x9400_0003, // bl +12 (drop)
            0xAA13_03E0, // mov x0, x19
            0xD65F_03C0, // ret
            0xD65F_03C0, // ret (dummy drop)
         ]
         .iter()
         .flat_map(|w| w.to_le_bytes())
         .collect();
         assert!(
            !is_bool_access_gate(
               &single_fn_img(Arch::Arm64, BinaryFormat::MachO, &indirect),
               0
            ),
            "arm64 indirect enum {name} must be rejected"
         );
      }

      for (name, mov_w0) in [
         ("4", 0x5280_0080u32),
         ("5", 0x5280_00A0u32),
         ("0xff", 0x5280_1FE0u32),
      ] {
         let direct: Vec<u8> = [mov_w0, 0xD65F_03C0]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
         assert!(
            !is_bool_access_gate(&single_fn_img(Arch::Arm64, BinaryFormat::MachO, &direct), 0),
            "arm64 direct enum {name} must be rejected"
         );
      }
   }

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   #[test]
   fn is_bool_access_gate_accepts_option_bool_and_rejects_enums_x64() {
      for format in [BinaryFormat::Pe, BinaryFormat::Elf] {
         let good = [0xB8, 0x02, 0x00, 0x00, 0x00, 0xC3]; // mov eax, 2; ret
         assert!(
            is_bool_access_gate(&single_fn_img(Arch::X64, format, &good), 0),
            "{format:?} bool evaluator must pass"
         );
         for val in [4u8, 5, 0xFF] {
            let direct = [0xB8, val, 0x00, 0x00, 0x00, 0xC3]; // mov eax, val; ret
            assert!(
               !is_bool_access_gate(&single_fn_img(Arch::X64, format, &direct), 0),
               "{format:?} direct enum {val:#x} must be rejected"
            );
            let indirect = [
               0x41, 0xBE, val, 0x00, 0x00, 0x00, // mov r14d, val
               0xE8, 0x04, 0x00, 0x00, 0x00, // call +4 (drop)
               0x44, 0x89, 0xF0, // mov eax, r14d
               0xC3, // ret
               0xC3, // drop: ret
            ];
            assert!(
               !is_bool_access_gate(&single_fn_img(Arch::X64, format, &indirect), 0),
               "{format:?} indirect enum {val:#x} must be rejected"
            );
         }
      }
   }

   /// Builds sigs for an image whose only function is
   /// `SemanticColors::get_mut`.
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   fn table_bytes(arch: Arch, get_mut: &[u8]) -> usize {
      let base = 0x1_4000_1000u64;
      let img = BinaryImage {
         format: BinaryFormat::Pe,
         arch,
         base_va: base,
         slide: 0,
         text: Section {
            name:       ".text".to_owned(),
            va:         base,
            bytes:      get_mut,
            executable: true,
         },
         rodata: Vec::new(),
         data: Vec::new(),
         function_starts: vec![base],
         pointer_mode: PointerMode::Direct,
         relocs: Vec::new(),
         build_id: None,
      };
      build_mana_theme_sigs(&img, &BTreeSet::new(), Some(0), None, 1).semantic_table_bytes
   }

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   #[test]
   fn semantic_table_covers_the_saturation_behind_the_last_colour() {
      let x64 = [
         0x48, 0x8D, 0x41, 0x64, // lea rax, [rcx + 0x64]
         0xC3, // ret
         0x48, 0x8D, 0x81, 0xB0, 0x0B, 0x00, 0x00, // lea rax, [rcx + 0xbb0]
         0xC3, // ret
      ];
      assert_eq!(table_bytes(Arch::X64, &x64), 0xBB8);

      let arm64: Vec<u8> = [
         0x9101_9000u32, // add x0, x0, #0x64
         0xD65F_03C0,    // ret
         0x912E_C000,    // add x0, x0, #0xbb0
         0xD65F_03C0,    // ret
      ]
      .iter()
      .flat_map(|insn| insn.to_le_bytes())
      .collect();
      assert_eq!(table_bytes(Arch::Arm64, &arm64), 0xBB8);
   }
}
