//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for Wave 3b native plugin hook targets (part 2) and shared
//! instruction-shape helpers:
//! - `shikiCodeblocks.desktop`: `syntax_highlight_dispatch_rva`
//! - `noBlockedMessages`: `blocked_row_builder_rvas`
//! - `imageFilename`: `tooltip_builder_off`, `hoverable_tooltip_off`
//! - `imageZoom`: `media_viewer_zoom_rva`, `media_viewer_zoom_off`
//! - `betterUploadButton`: `upload_file_action_rva`, `channel_attach_open_rva`

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use super::{
   composer_decode::{
      Func,
      read_ptr,
      size,
   },
   find_location_slots_by_suffix,
   wave3::Wave3HookSigs,
   wave3b::Wave3bAnchors,
   wave3b_decode::{
      decode_media_viewer_zoom_off,
      find_closure_vtable,
      has_u32_imm,
   },
};
use crate::{
   func_decode::{
      self,
      Step,
      StepOp,
      find_callers,
      func_calls,
      through_outlined,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
};

const ANSI_TAG_U32: u32 = 0x6973_6E61; // "ansi" LE
const PLAIN_TEXT_CAP: u32 = 0x2711; // 10_001

pub(super) fn location_slots_either(
   img: &BinaryImage<'_>,
   unix: &[u8],
   win: &[u8],
) -> HashSet<u64> {
   let mut slots = find_location_slots_by_suffix(img, unix);
   if slots.is_empty() {
      slots = find_location_slots_by_suffix(img, win);
   }
   slots
}

/// Returns functions that reference every anchor set in `sets`, sorted by start
/// VA.
pub(super) fn owner_funcs_all(
   img: &BinaryImage<'_>,
   all_refs: &[CodeRef],
   sets: &[&HashSet<u64>],
) -> Vec<Func> {
   if sets.is_empty() || sets.iter().any(|s| s.is_empty()) || sets.len() > 8 {
      return Vec::new();
   }
   let full_mask = (1u8 << sets.len()) - 1;
   let mut hits: BTreeMap<Func, u8> = BTreeMap::new();
   for r in all_refs {
      let mut bit = 0u8;
      for (idx, set) in sets.iter().enumerate() {
         if set.contains(&r.target_va) {
            bit |= 1u8 << idx;
         }
      }
      if bit == 0 {
         continue;
      }
      let Some(fr) = img.find_function(r.insn_va) else {
         continue;
      };
      *hits.entry((fr.start, fr.end)).or_insert(0) |= bit;
   }
   hits
      .into_iter()
      .filter(|&(_, mask)| mask == full_mask)
      .map(|(f, _)| f)
      .collect()
}

pub(super) fn unique_owner_all(
   img: &BinaryImage<'_>,
   all_refs: &[CodeRef],
   sets: &[&HashSet<u64>],
) -> Option<Func> {
   let matches = owner_funcs_all(img, all_refs, sets);
   (matches.len() == 1).then(|| matches[0])
}

pub(super) fn func_calls_set(img: &BinaryImage<'_>, f: Func) -> HashSet<u64> {
   func_calls(img, f.0, f.1)
      .into_iter()
      .map(|(_, dst)| dst)
      .collect()
}

pub(super) fn func_call_counts(img: &BinaryImage<'_>, f: Func) -> BTreeMap<u64, usize> {
   let mut counts = BTreeMap::new();
   for (_, dst) in func_calls(img, f.0, f.1) {
      *counts.entry(dst).or_insert(0) += 1;
   }
   counts
}

pub(super) fn arg3_imm_before_call(
   img: &BinaryImage<'_>,
   steps: &[Step],
   call_idx: usize,
) -> Option<u64> {
   let arg3 = func_decode::arg3_reg(img);
   for step in steps[..call_idx].iter().rev().take(12) {
      match step.op {
         StepOp::MovImm { reg, value } if reg == arg3 => return Some(value),
         StepOp::Call { .. } | StepOp::Jump { .. } | StepOp::CondBranch { .. } | StepOp::Ret => {
            break;
         },
         _ => {},
      }
   }
   None
}

pub(super) fn populate_wave3b_part2(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
   tooltip_hover_vas: &HashSet<u64>,
   gpui_div_rs_slots: &HashSet<u64>,
   out: &mut Wave3HookSigs,
) {
   out.syntax_highlight_dispatch_rva =
      locate_syntax_highlight_dispatch(img, anchors, all_refs).map(|va| img.va_to_rva(va));

   out.blocked_row_builder_rvas = locate_blocked_row_builders(img, anchors, all_refs)
      .into_iter()
      .map(|va| img.va_to_rva(va))
      .collect();

   let (tt_off, hov_off) =
      locate_tooltip_offsets(img, tooltip_hover_vas, gpui_div_rs_slots, all_refs);
   out.tooltip_builder_off = tt_off;
   out.hoverable_tooltip_off = hov_off;

   let (mv_rva, mv_off) = locate_media_viewer_zoom(img, anchors, all_refs);
   out.media_viewer_zoom_rva = mv_rva.map(|va| img.va_to_rva(va));
   out.media_viewer_zoom_off = mv_off;

   let (upload_va, attach_va) = locate_better_upload_button(img, anchors, all_refs);
   out.upload_file_action_rva = upload_va.map(|va| img.va_to_rva(va));
   out.channel_attach_open_rva = attach_va.map(|va| img.va_to_rva(va));
}

fn locate_syntax_highlight_dispatch(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
) -> Option<u64> {
   use std::collections::VecDeque;

   let owners = owner_funcs_all(img, all_refs, &[&anchors.hlpk_magic]);
   if owners.is_empty() || owners.len() > 4 {
      return None;
   }
   let mut dispatches = BTreeSet::new();
   for owner in owners {
      let mut visited = HashSet::from([owner.0]);
      let mut queue = VecDeque::from([(owner.0, 0u8)]);
      while let Some((cur, depth)) = queue.pop_front() {
         if depth >= 5 {
            continue;
         }
         for next in caller_func_set(img, &HashSet::from([cur])) {
            if !visited.insert(next.0) {
               continue;
            }
            if has_u32_imm(img, next, ANSI_TAG_U32) && has_u32_imm(img, next, PLAIN_TEXT_CAP) {
               dispatches.insert(next.0);
            } else {
               queue.push_back((next.0, depth + 1));
            }
         }
      }
   }
   (dispatches.len() == 1).then(|| *dispatches.iter().next().unwrap())
}

fn locate_blocked_row_builders(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
) -> Vec<u64> {
   let Some(fmt_func) = unique_owner_all(img, all_refs, &[
      &anchors.blocked_msg_count,
      &anchors.ignored_msg_count,
   ]) else {
      return Vec::new();
   };
   let fmt_callers = caller_func_set(img, &HashSet::from([fmt_func.0]));
   if fmt_callers.len() != 2 {
      return Vec::new();
   }

   let wrapper_list: Vec<Func> = fmt_callers.into_iter().collect();
   let per_wrapper: Vec<BTreeSet<Func>> = wrapper_list
      .iter()
      .map(|w| caller_func_set(img, &HashSet::from([w.0])))
      .collect();
   let (single_idx, multi_idx) = match (per_wrapper[0].len(), per_wrapper[1].len()) {
      (1, n) if n >= 2 => (0, 1),
      (n, 1) if n >= 2 => (1, 0),
      _ => return Vec::new(),
   };
   let row_2 = *per_wrapper[single_idx].iter().next().unwrap();

   // Among the remaining callers of the multi-caller wrapper, find the unique
   // caller owning an exclusive high-fan-in hidden-group classifier (`0x18` /
   // `0xff` check).
   let mut remaining: Vec<Func> = per_wrapper[multi_idx]
      .iter()
      .copied()
      .filter(|f| f.0 != row_2.0)
      .collect();
   remaining.sort_unstable();

   let mut callee_owners: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
   for f in &remaining {
      for dst in func_calls_set(img, *f) {
         if let Some(fr) = img.find_function(dst) {
            if (0x80..=0x300).contains(&size((fr.start, fr.end)))
               && is_hidden_group_classifier(img, (fr.start, fr.end))
            {
               callee_owners.entry(fr.start).or_default().insert(f.0);
            }
         }
      }
   }
   let exclusive: HashSet<u64> = callee_owners
      .iter()
      .filter(|(_, owners)| owners.len() == 1)
      .map(|(&va, _)| va)
      .collect();
   let mut fan_in: BTreeMap<u64, usize> = BTreeMap::new();
   for (_, dst_va) in find_callers(img, &exclusive) {
      *fan_in.entry(dst_va).or_insert(0) += 1;
   }
   let row_1_matches: BTreeSet<u64> = fan_in
      .into_iter()
      .filter(|&(_, count)| count >= 10)
      .filter_map(|(va, _)| callee_owners.get(&va)?.iter().next().copied())
      .collect();

   let mut out = vec![row_2.0];
   if row_1_matches.len() == 1 {
      let r1 = *row_1_matches.iter().next().unwrap();
      if r1 != row_2.0 {
         out.push(r1);
      }
   }
   out.sort_unstable();
   out
}

fn is_hidden_group_classifier(img: &BinaryImage<'_>, f: Func) -> bool {
   let steps = func_decode::decode_func(img, f.0, f.1);
   let has_ff = steps
      .iter()
      .any(|s| matches!(s.op, StepOp::MovImm { value: 0xFF, .. }));
   has_ff && has_u32_imm(img, f, 0x18) && has_u32_imm(img, f, 0xFF)
}

pub(super) fn caller_func_set(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> BTreeSet<Func> {
   let mut out = BTreeSet::new();
   for (site_va, dst_va) in find_callers(img, targets) {
      if !targets.contains(&dst_va) {
         continue;
      }
      if let Some(fr) = img.find_function(site_va) {
         if !targets.contains(&fr.start) {
            out.insert((fr.start, fr.end));
         }
      }
   }
   out
}

fn locate_tooltip_offsets(
   img: &BinaryImage<'_>,
   tooltip_hover_vas: &HashSet<u64>,
   gpui_div_rs_slots: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> (Option<usize>, Option<usize>) {
   let owners = owner_funcs_all(img, all_refs, &[tooltip_hover_vas]);
   let mut setter_offs = BTreeSet::new();
   for owner in owners {
      for callee_va in func_calls_set(img, owner) {
         let Some(fr) = img.find_function(callee_va) else {
            continue;
         };
         if !(0x80..=0x220).contains(&size((fr.start, fr.end))) {
            continue;
         }
         if let Some(off) = decode_tooltip_setter_off(img, (fr.start, fr.end)) {
            setter_offs.insert(off);
         }
      }
   }
   let Some(tt_off) = (setter_offs.len() == 1).then(|| *setter_offs.iter().next().unwrap()) else {
      return (None, None);
   };

   let mut hover_offs = BTreeSet::new();
   for owner in owner_funcs_all(img, all_refs, &[gpui_div_rs_slots]) {
      if size(owner) < 0x400 {
         continue;
      }
      let steps = func_decode::decode_func(img, owner.0, owner.1);
      for i in 0..steps.len() {
         let StepOp::Load {
            base,
            offset,
            size: 8,
            ..
         } = steps[i].op
         else {
            continue;
         };
         if offset != tt_off as i64 || func_decode::is_stack_reg(img.arch, base) {
            continue;
         }
         let window = &steps[i + 1..steps.len().min(i + 8)];
         let has_vtable_load = window.iter().any(|s| {
            matches!(
               s.op,
               StepOp::Load { base: b2, offset: o2, size: 8, .. }
                  if b2 == base && o2 == tt_off as i64 + 8
            )
         });
         let zero_idx = window.iter().position(|s| {
            matches!(
               s.op,
               StepOp::Store { base: b2, offset: o2, size: 8, imm: Some(0), .. }
                  if b2 == base && o2 == tt_off as i64
            )
         });
         if !has_vtable_load {
            continue;
         }
         let Some(z_rel) = zero_idx else {
            continue;
         };
         let z_abs = i + 1 + z_rel;
         for s in steps[z_abs + 1..].iter().take(80) {
            if let StepOp::Load {
               base: b2,
               offset: h_off,
               size: 1,
               ..
            } = s.op
            {
               if b2 == base && h_off > tt_off as i64 + 0x10 && h_off <= tt_off as i64 + 0x40 {
                  hover_offs.insert(h_off as usize);
               }
            }
         }
      }
   }
   let hover_off = (hover_offs.len() == 1).then(|| *hover_offs.iter().next().unwrap());
   (Some(tt_off), hover_off)
}

fn decode_tooltip_setter_off(img: &BinaryImage<'_>, f: Func) -> Option<usize> {
   let steps = func_decode::decode_func(img, f.0, f.1);
   let arg0 = func_decode::arg0_reg(img);
   let has_alloc = steps.windows(3).any(|w| {
      let (a0, a1) = (func_decode::arg0_reg(img), func_decode::arg1_reg(img));
      matches!(
         [w[0].op, w[1].op, w[2].op],
         [
            StepOp::MovImm { reg: r0, value: sz },
            StepOp::MovImm { reg: r1, value: 8 },
            StepOp::Call { .. }
         ] if r0 == a0 && r1 == a1 && (0x20..=0x80).contains(&sz)
      ) || matches!(
         [w[0].op, w[1].op, w[2].op],
         [
            StepOp::MovImm { reg: r0, value: 8 },
            StepOp::MovImm { reg: r1, value: sz },
            StepOp::Call { .. }
         ] if r0 == a1 && r1 == a0 && (0x20..=0x80).contains(&sz)
      )
   });
   if !has_alloc {
      return None;
   }
   let mut base_regs: HashSet<u8> = HashSet::from([arg0]);
   let mut matched = BTreeSet::new();
   for (i, s) in steps.iter().enumerate() {
      match s.op {
         StepOp::MovReg { rd, rm } => {
            if base_regs.contains(&rm) {
               base_regs.insert(rd);
            } else {
               base_regs.remove(&rd);
            }
         },
         StepOp::Load {
            base,
            offset,
            size: 8,
            ..
         } if base_regs.contains(&base) && (0x400..=0x600).contains(&offset) && offset % 8 == 0 => {
            let tail = &steps[i + 1..];
            let loads_vt = tail.iter().take(8).any(|n| {
               matches!(
                  n.op,
                  StepOp::Load { base: b2, offset: o2, size: 8, .. }
                     if base_regs.contains(&b2) && o2 == offset + 8
               )
            });
            let stores_data = tail.iter().take(32).any(|n| {
               matches!(
                  n.op,
                  StepOp::Store { base: b2, offset: o2, size: 8, .. }
                     if base_regs.contains(&b2) && o2 == offset
               )
            });
            let stores_vt = tail.iter().take(36).any(|n| {
               matches!(
                  n.op,
                  StepOp::Store { base: b2, offset: o2, size: 8, .. }
                     if base_regs.contains(&b2) && o2 == offset + 8
               )
            });
            if loads_vt && stores_data && stores_vt {
               matched.insert(offset as usize);
            }
         },
         StepOp::Call { .. } => {
            base_regs.retain(|&r| {
               match (img.arch, img.format) {
                  (Arch::Arm64, _) => (19..=28).contains(&r),
                  (Arch::X64, BinaryFormat::Pe) => matches!(r, 3 | 6 | 7 | 12..=15),
                  (Arch::X64, _) => matches!(r, 3 | 12..=15),
               }
            });
         },
         _ => {},
      }
   }
   (matched.len() == 1).then(|| *matched.iter().next().unwrap())
}

fn locate_media_viewer_zoom(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
) -> (Option<u64>, Option<usize>) {
   let Some(owner) = unique_owner_all(img, all_refs, &[
      &anchors.media_viewer_zoom,
      &anchors.media_viewer_zoom_out,
      &anchors.media_viewer_zoom_in,
   ]) else {
      return (None, None);
   };
   let zoom_off = decode_media_viewer_zoom_off(img, owner);
   (Some(owner.0), zoom_off)
}

fn locate_better_upload_button(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
) -> (Option<u64>, Option<u64>) {
   let Some(menu_builder) = unique_owner_all(img, all_refs, &[
      &anchors.upload_file,
      &anchors.upload_file_label,
      &anchors.channel_attach,
   ]) else {
      return (None, None);
   };

   let attach_callers = caller_func_set(img, &HashSet::from([menu_builder.0]));
   let attach_open_va =
      (attach_callers.len() == 1).then(|| attach_callers.iter().next().unwrap().0);

   let mut label_va = None;
   let mut id_va = None;
   for r in all_refs {
      let Some(fr) = img.find_function(r.insn_va) else {
         continue;
      };
      if fr.start != menu_builder.0 {
         continue;
      }
      if anchors.upload_file_label.contains(&r.target_va) {
         label_va = Some(label_va.map_or(r.insn_va, |prev: u64| prev.min(r.insn_va)));
      }
      if anchors.upload_file.contains(&r.target_va) {
         id_va = Some(id_va.map_or(r.insn_va, |prev: u64| prev.min(r.insn_va)));
      }
   }
   let (Some(lva), Some(iva)) = (label_va, id_va) else {
      return (None, attach_open_va);
   };
   let (lo, hi) = if lva < iva { (lva, iva) } else { (iva, lva) };
   let upload_action_va = func_calls(img, menu_builder.0, menu_builder.1)
      .into_iter()
      .filter(|&(site, _)| site > lo && site < hi)
      .map(|(_, dst)| dst)
      .next_back()
      .and_then(|item_builder| follow_upload_action_chain(img, item_builder));
   (upload_action_va, attach_open_va)
}

fn follow_upload_action_chain(img: &BinaryImage<'_>, item_builder: u64) -> Option<u64> {
   let ib = img.find_function(item_builder)?;
   let (_, ctor_va) = func_decode::decode_func(img, ib.start, ib.end)
      .into_iter()
      .take_while(|s| !matches!(s.op, StepOp::Ret))
      .filter_map(|s| {
         match s.op {
            StepOp::Call { target } => Some((s.va, through_outlined(img, target))),
            _ => None,
         }
      })
      .last()?;
   let vt_outer = find_closure_vtable(img, ctor_va, 0x20..=0x100)?;
   let call_once_outer = read_ptr(img, vt_outer.checked_add(0x18)?)?;
   let co = img.find_function(call_once_outer)?;
   let (_, runner_va) = func_decode::decode_func(img, co.start, co.end)
      .into_iter()
      .take_while(|s| !matches!(s.op, StepOp::Ret))
      .filter_map(|s| {
         match s.op {
            StepOp::Call { target } => Some((s.va, through_outlined(img, target))),
            _ => None,
         }
      })
      .next()?;
   let vt_inner = find_closure_vtable(img, runner_va, 0x8..=0x80)?;
   let call_mut_inner = read_ptr(img, vt_inner.checked_add(0x20)?)?;
   let text_hi = img.text.va.saturating_add(img.text.bytes.len() as u64);
   (call_mut_inner >= img.text.va && call_mut_inner < text_hi)
      .then(|| through_outlined(img, call_mut_inner))
}
