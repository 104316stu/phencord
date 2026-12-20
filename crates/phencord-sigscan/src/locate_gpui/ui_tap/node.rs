#![forbid(unsafe_code)]

//! Phase 2 layout-node locators: `svg_request_layout_rva`,
//! `taffy_request_layout_rva`, `div_emit_layout_rva`,
//! `div_children_layout_rva`, and `ResolvedStyleOffsets` decoded from
//! `Style::refine`.

use std::collections::{
   HashMap,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use super::{
   node_refine::decode_resolved_style,
   node_svg::locate_svg_request_layout,
   paint::functions_referencing,
   real_calls,
};
use crate::{
   func_decode::{
      self,
      Step,
      StepOp,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
   locate_gpui::StyleOffsets,
   locate_settings::resolve_real_call,
};

/// `DivLayoutEmitEnv` tail size (`child_ids_out` + `children` + `app`).
const DIV_EMIT_ENV_EXTRA_BYTES: u64 = 0x18;
/// Plausible `size_of::<gpui::Style>()` bounds.
const MIN_STYLE_SIZE: u64 = 0x180;
const MAX_STYLE_SIZE: u64 = 0x600;

/// Decoded resolved `gpui::Style` field offsets (`0x278` bytes on
/// `2.0.101686`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ResolvedStyleOffsets {
   pub size_bytes:      usize,
   #[serde(default)]
   pub border_widths:   Option<usize>,
   #[serde(default)]
   pub corner_radii:    Option<usize>,
   #[serde(default)]
   pub opacity:         Option<usize>,
   #[serde(default)]
   pub padding:         Option<usize>,
   #[serde(default)]
   pub gap:             Option<usize>,
   #[serde(default)]
   pub background:      Option<usize>,
   #[serde(default)]
   pub inset:           Option<usize>,
   #[serde(default)]
   pub size:            Option<usize>,
   #[serde(default)]
   pub min_size:        Option<usize>,
   #[serde(default)]
   pub max_size:        Option<usize>,
   #[serde(default)]
   pub margin:          Option<usize>,
   #[serde(default)]
   pub border_color:    Option<usize>,
   #[serde(default)]
   pub flex_grow:       Option<usize>,
   #[serde(default)]
   pub flex_shrink:     Option<usize>,
   #[serde(default)]
   pub overflow:        Option<usize>,
   #[serde(default)]
   pub position:        Option<usize>,
   #[serde(default)]
   pub flex_wrap:       Option<usize>,
   #[serde(default)]
   pub display:         Option<usize>,
   #[serde(default)]
   pub flex_direction:  Option<usize>,
   #[serde(default)]
   pub align_items:     Option<usize>,
   #[serde(default)]
   pub align_self:      Option<usize>,
   #[serde(default)]
   pub justify_content: Option<usize>,
}

impl ResolvedStyleOffsets {
   /// Returns `true` when `size_bytes` and every present field span fit inside
   /// `size` bytes without arithmetic overflow.
   pub fn fits_in(&self, size: usize) -> bool {
      if size == 0 || self.size_bytes > size {
         return false;
      }
      let fits = |off: Option<usize>, span: usize| {
         off.is_none_or(|o| o.checked_add(span).is_some_and(|end| end <= size))
      };

      fits(self.border_widths, 0x20)
         && fits(self.corner_radii, 0x20)
         && fits(self.opacity, 0x08)
         && fits(self.padding, 0x20)
         && fits(self.gap, 0x10)
         && fits(self.background, 0x48)
         && fits(self.inset, 0x20)
         && fits(self.size, 0x10)
         && fits(self.min_size, 0x10)
         && fits(self.max_size, 0x10)
         && fits(self.margin, 0x20)
         && fits(self.border_color, 0x14)
         && fits(self.flex_grow, 0x04)
         && fits(self.flex_shrink, 0x04)
         && fits(self.overflow, 0x02)
         && fits(self.position, 0x01)
         && fits(self.flex_wrap, 0x01)
         && fits(self.display, 0x01)
         && fits(self.flex_direction, 0x01)
         && fits(self.align_items, 0x01)
         && fits(self.align_self, 0x01)
         && fits(self.justify_content, 0x01)
   }
}

/// Phase 2 `svg` / `node` / `taffy` / `div_emit` locators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ThemeNodeSigs {
   #[serde(default)]
   pub svg_request_layout_rva:   Option<u64>,
   #[serde(default)]
   pub taffy_request_layout_rva: Option<u64>,
   #[serde(default)]
   pub div_emit_layout_rva:      Option<u64>,
   #[serde(default)]
   pub div_children_layout_rva:  Option<u64>,
   #[serde(default)]
   pub resolved_style:           Option<ResolvedStyleOffsets>,
}

impl ThemeNodeSigs {
   pub fn any_found(&self) -> bool {
      self.svg_request_layout_rva.is_some()
         || self.taffy_request_layout_rva.is_some()
         || self.div_emit_layout_rva.is_some()
         || self.div_children_layout_rva.is_some()
         || self.resolved_style.is_some()
   }
}

pub(crate) struct ThemeNodeAnchors<'a> {
   pub(crate) svg_rs_slots:   &'a HashSet<u64>,
   pub(crate) taffy_rs_slots: &'a HashSet<u64>,
   pub(crate) refs:           &'a [CodeRef],
   pub(crate) paint_svg_rva:  Option<u64>,
   pub(crate) div_layout_va:  Option<u64>,
   pub(crate) style_off:      Option<usize>,
   pub(crate) dealloc_va:     Option<u64>,
   pub(crate) style_offsets:  Option<&'a StyleOffsets>,
}

#[derive(Default)]
struct DivLayoutInfo {
   compute_style_va: Option<u64>,
   refine_va:        Option<u64>,
   style_size:       Option<usize>,
   div_emit_va:      Option<u64>,
   div_children_va:  Option<u64>,
   post_emit_callee: Option<u64>,
}

pub(crate) fn locate_theme_node(
   img: &BinaryImage<'_>,
   anchors: &ThemeNodeAnchors<'_>,
) -> ThemeNodeSigs {
   let div_info = match (anchors.div_layout_va, anchors.style_off) {
      (Some(div_va), Some(style_off)) => {
         locate_div_emit_and_compute_style(img, div_va, style_off, anchors.dealloc_va)
      },
      _ => DivLayoutInfo::default(),
   };

   let resolved_style = match (
      div_info.refine_va,
      div_info.style_size,
      anchors.style_offsets,
   ) {
      (Some(refine_va), Some(style_size), Some(offsets)) => {
         decode_resolved_style(img, refine_va, offsets, style_size)
      },
      _ => None,
   };

   let taffy_va = locate_taffy_request_layout(
      img,
      anchors.taffy_rs_slots,
      anchors.refs,
      div_info.post_emit_callee,
   );

   let paint_svg_va = anchors
      .paint_svg_rva
      .map(|rva| img.base_va.wrapping_add(rva));
   let svg_req_va = locate_svg_request_layout(
      img,
      anchors.svg_rs_slots,
      anchors.refs,
      paint_svg_va,
      div_info.compute_style_va,
   );

   ThemeNodeSigs {
      svg_request_layout_rva: svg_req_va.map(|va| img.va_to_rva(va)),
      taffy_request_layout_rva: taffy_va.map(|va| img.va_to_rva(va)),
      div_emit_layout_rva: div_info.div_emit_va.map(|va| img.va_to_rva(va)),
      div_children_layout_rva: div_info.div_children_va.map(|va| img.va_to_rva(va)),
      resolved_style,
   }
}

fn arg2_reg(img: &BinaryImage<'_>) -> u8 {
   match (img.arch, img.format) {
      (Arch::Arm64, _) => 2,
      (Arch::X64, BinaryFormat::Pe) => 8,
      (Arch::X64, _) => 2,
   }
}

fn is_copy_call_step(img: &BinaryImage<'_>, step: &Step) -> bool {
   match step.op {
      StepOp::Call { .. } => true,
      // Unresolved Linux ELF GOT `call [rip + disp32]` (e.g.
      // `R_X86_64_GLOB_DAT` `memcpy`).
      StepOp::IndirectBranch if img.arch == Arch::X64 && step.len == 6 => {
         img.text.slice_at(step.va, 2) == Some(&[0xFF, 0x15])
      },
      _ => false,
   }
}

/// Calls in `steps` preceded within 4 steps by `arg2 = imm` where
/// `imm` falls in `[min_len, max_len]` and is 8-byte aligned.
pub(super) fn sized_copy_calls(
   img: &BinaryImage<'_>,
   steps: &[Step],
   min_len: u64,
   max_len: u64,
) -> Vec<(usize, u64)> {
   let a2 = arg2_reg(img);
   let mut out = Vec::new();
   for (idx, step) in steps.iter().enumerate() {
      if !is_copy_call_step(img, step) {
         continue;
      }
      let start = idx.saturating_sub(4);
      let mut found = None;
      for s in steps[start..idx].iter().rev() {
         if is_copy_call_step(img, s) {
            break;
         }
         match s.op {
            StepOp::MovImm { reg, value } if reg == a2 => {
               if (min_len..=max_len).contains(&value) && value.is_multiple_of(8) {
                  found = Some(value);
               }
               break;
            },
            StepOp::MovReg { rd, .. }
            | StepOp::AddImm { rd, .. }
            | StepOp::Load { reg: rd, .. }
            | StepOp::Addr { reg: rd, .. }
               if rd == a2 =>
            {
               break;
            },
            StepOp::Jump { .. } | StepOp::Ret => break,
            _ => {},
         }
      }
      if let Some(len) = found {
         out.push((idx, len));
      }
   }
   out
}

/// Inside `compute_style_internal`, finds `Style::refine(&mut Style,
/// &StyleRefinement)` immediately after loading `*(self + style_off)`.
fn find_refine_in_compute_style(
   img: &BinaryImage<'_>,
   fn_va: u64,
   style_off: usize,
) -> Option<u64> {
   let arg0 = func_decode::arg0_reg(img);
   let arg1 = func_decode::arg1_reg(img);
   let steps = func_decode::decode_func_at(img, fn_va);
   let has_fp = super::uses_rbp_fp(img, &steps);
   let is_stack = |reg: u8| {
      match img.arch {
         Arch::Arm64 => func_decode::is_stack_reg(Arch::Arm64, reg),
         Arch::X64 => reg == 4 || (has_fp && reg == 5),
      }
   };
   let mut hits = HashSet::new();
   for (i, s) in steps.iter().enumerate() {
      let StepOp::Load {
         reg,
         base,
         offset,
         size: 8,
      } = s.op
      else {
         continue;
      };
      if offset != style_off as i64 || is_stack(base) {
         continue;
      }
      let mut has_arg1 = reg == arg1;
      let mut has_arg0_stack = false;
      for next in steps[i + 1..].iter().take(6) {
         match next.op {
            StepOp::MovReg { rd, rm } if rd == arg1 && rm == reg => has_arg1 = true,
            StepOp::AddImm { rd, rn, .. } if rd == arg0 && is_stack(rn) => {
               has_arg0_stack = true;
            },
            StepOp::Call { target } => {
               if has_arg1 && has_arg0_stack {
                  if let Some(real) = resolve_real_call(img, target) {
                     if img.text.contains_va(real) {
                        hits.insert(real);
                     }
                  }
               }
               break;
            },
            _ => {},
         }
      }
   }
   (hits.len() == 1).then(|| *hits.iter().next().unwrap())
}

fn locate_div_emit_and_compute_style(
   img: &BinaryImage<'_>,
   div_layout_va: u64,
   style_off: usize,
   dealloc_va: Option<u64>,
) -> DivLayoutInfo {
   let mut visited = HashSet::new();
   let mut frontier = vec![div_layout_va];
   let mut info = DivLayoutInfo::default();
   let mut refine_cache: HashMap<u64, Option<u64>> = HashMap::new();

   'bfs: for _depth in 0..4 {
      let mut next = Vec::new();
      for va in frontier {
         if visited.len() >= 64 || !visited.insert(va) {
            continue;
         }
         let steps = func_decode::decode_func_at(img, va);
         let copies = sized_copy_calls(img, &steps, MIN_STYLE_SIZE, MAX_STYLE_SIZE);
         if !copies.is_empty() {
            // Find `compute_style_internal` called before a `style_size` copy.
            let mut cs_hit = None;
            for step in &steps[..copies[0].0] {
               if let StepOp::Call { target } = step.op {
                  let Some(callee) = resolve_real_call(img, target) else {
                     continue;
                  };
                  if !img.text.contains_va(callee) {
                     continue;
                  }
                  let ref_opt = *refine_cache
                     .entry(callee)
                     .or_insert_with(|| find_refine_in_compute_style(img, callee, style_off));
                  if let Some(refine_va) = ref_opt {
                     cs_hit = Some((callee, refine_va));
                     break;
                  }
               }
            }
            if let Some((compute_va, refine_va)) = cs_hit {
               info.compute_style_va = Some(compute_va);
               info.refine_va = Some(refine_va);
               // Validate candidate copies against `Window::with_text_style`
               // before committing `info.style_size`.
               for &(copy_idx, copy_size) in copies.iter().rev() {
                  for s in steps[copy_idx + 1..].iter().take(12) {
                     if let StepOp::Call { target } = s.op {
                        if let Some(with_ts) = resolve_real_call(img, target) {
                           if let Some((emit_va, children_va, post_va)) =
                              inspect_with_text_style(img, with_ts, copy_size, dealloc_va)
                           {
                              info.style_size = Some(copy_size as usize);
                              info.div_emit_va = Some(emit_va);
                              info.div_children_va = children_va;
                              info.post_emit_callee = post_va;
                              break 'bfs;
                           }
                        }
                     }
                  }
               }
               let unique_sizes: HashSet<u64> = copies.iter().map(|&(_, sz)| sz).collect();
               if unique_sizes.len() == 1 {
                  info.style_size = unique_sizes.into_iter().next().map(|sz| sz as usize);
               }
            }
         }
         for callee in real_calls(img, &steps).into_iter().take(24) {
            if Some(callee) != dealloc_va
               && img.text.contains_va(callee)
               && !visited.contains(&callee)
            {
               next.push(callee);
            }
         }
      }
      frontier = next;
   }
   info
}

fn inspect_with_text_style(
   img: &BinaryImage<'_>,
   with_ts_va: u64,
   style_size: u64,
   dealloc_va: Option<u64>,
) -> Option<(u64, Option<u64>, Option<u64>)> {
   let env_size = style_size + DIV_EMIT_ENV_EXTRA_BYTES;
   let steps = func_decode::decode_func_at(img, with_ts_va);
   let copies = sized_copy_calls(img, &steps, env_size, env_size);
   let mut emit_cands = HashSet::new();
   for (copy_idx, _) in copies {
      for s in steps[copy_idx + 1..].iter().take(8) {
         if let StepOp::Call { target } = s.op {
            if let Some(emit_va) = resolve_real_call(img, target) {
               if img.text.contains_va(emit_va) {
                  emit_cands.insert(emit_va);
               }
            }
            break;
         }
      }
   }
   if emit_cands.len() != 1 {
      return None;
   }
   let emit_va = *emit_cands.iter().next().unwrap();
   let emit_steps = func_decode::decode_func_at(img, emit_va);
   let emit_copies = sized_copy_calls(img, &emit_steps, style_size, style_size);
   let (copy_idx, _) = *emit_copies.first()?;

   // First real in-text non-dealloc call before the `style_size` memcpy is
   // `div_children_layout_rva`; verify it has a single caller (`emit_va`).
   let raw_children = emit_steps[..copy_idx].iter().find_map(|s| {
      let StepOp::Call { target } = s.op else {
         return None;
      };
      let real = resolve_real_call(img, target)?;
      if Some(real) == dealloc_va || !img.text.contains_va(real) {
         return None;
      }
      let size = img
         .find_function(real)
         .map(|r| r.end.saturating_sub(r.start))?;
      (size >= 0x40).then_some(real)
   });
   let children_va = raw_children.filter(|&c| {
      let callers = func_decode::find_callers(img, &HashSet::from([c]));
      callers.len() == 1 && img.find_function(callers[0].0).map(|r| r.start) == Some(emit_va)
   });

   // First real in-text call after the `style_size` memcpy is
   // `Window::request_layout` (N-child).
   let post_va = emit_steps[copy_idx + 1..].iter().find_map(|s| {
      let StepOp::Call { target } = s.op else {
         return None;
      };
      let real = resolve_real_call(img, target)?;
      (Some(real) != dealloc_va && img.text.contains_va(real)).then_some(real)
   });
   Some((emit_va, children_va, post_va))
}

pub(super) fn collect_reachable(
   img: &BinaryImage<'_>,
   root: u64,
   max_depth: usize,
) -> HashSet<u64> {
   let mut visited = HashSet::new();
   let mut frontier = vec![root];
   for _ in 0..=max_depth {
      let mut next = Vec::new();
      for va in frontier {
         if visited.len() >= 64 || !visited.insert(va) {
            continue;
         }
         for callee in real_calls(img, &func_decode::decode_func_at(img, va)) {
            if img.text.contains_va(callee) && !visited.contains(&callee) {
               next.push(callee);
            }
         }
      }
      frontier = next;
   }
   visited
}

fn locate_taffy_request_layout(
   img: &BinaryImage<'_>,
   taffy_rs_slots: &HashSet<u64>,
   refs: &[CodeRef],
   post_emit_callee: Option<u64>,
) -> Option<u64> {
   let owner_fns = functions_referencing(img, taffy_rs_slots, refs);
   if owner_fns.len() == 1 {
      return owner_fns.into_iter().next();
   }
   if owner_fns.is_empty() {
      return None;
   }
   let post = post_emit_callee?;
   let reachable = collect_reachable(img, post, 3);
   let hits: Vec<u64> = owner_fns
      .into_iter()
      .filter(|va| reachable.contains(va))
      .collect();
   (hits.len() == 1).then_some(hits[0])
}
