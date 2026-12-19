#![forbid(unsafe_code)]

//! Phase 2 paint-surface locators (`Window::paint_svg`, `Window::paint_image`,
//! `Window::paint_quad`, `Window::paint_glyph`) and the four `gpui::Window`
//! float/stack offsets read during painting.

use std::collections::{
   HashMap,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use super::paint_decode::{
   collect_insert_prim_calls,
   rem_size_offsets_in_func,
   window_fp_load_offsets,
};
use crate::{
   func_decode::{
      self,
      StepOp,
   },
   image::{
      BinaryImage,
      CodeRef,
   },
   locate_settings::resolve_real_call,
};

/// `gpui::Primitive` discriminant tags passed to `Scene::insert_primitive`.
const PRIM_QUAD: u64 = 3;
const PRIM_MONOCHROME_SPRITE: u64 = 6;
const PRIM_SUBPIXEL_SPRITE: u64 = 7;
const PRIM_POLYCHROME_SPRITE: u64 = 8;

/// Addresses and `gpui::Window` offsets used by Phase 2 paint hooks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemePaintSigs {
   #[serde(default)]
   pub paint_svg_rva:             Option<u64>,
   #[serde(default)]
   pub paint_image_rva:           Option<u64>,
   #[serde(default)]
   pub paint_quad_rva:            Option<u64>,
   #[serde(default)]
   pub paint_glyph_rva:           Option<u64>,
   #[serde(default)]
   pub window_opacity_off:        Option<usize>,
   #[serde(default)]
   pub window_scale_factor_off:   Option<usize>,
   #[serde(default)]
   pub window_rem_size_off:       Option<usize>,
   #[serde(default)]
   pub window_rem_size_stack_off: Option<usize>,
}

impl ThemePaintSigs {
   pub fn any_found(&self) -> bool {
      self.paint_svg_rva.is_some()
         || self.paint_image_rva.is_some()
         || self.paint_quad_rva.is_some()
         || self.paint_glyph_rva.is_some()
         || self.window_opacity_off.is_some()
         || self.window_scale_factor_off.is_some()
         || self.window_rem_size_off.is_some()
         || self.window_rem_size_stack_off.is_some()
   }
}

struct PrimCallee {
   callee_va:      u64,
   caller_count:   usize,
   insert_prim_va: u64,
   scene_off:      i64,
   owner_fn_va:    u64,
}

pub(crate) fn locate_theme_paint(
   img: &BinaryImage<'_>,
   svg_rs_slots: &HashSet<u64>,
   img_rs_slots: &HashSet<u64>,
   refs: &[CodeRef],
) -> ThemePaintSigs {
   let svg_fns = functions_referencing(img, svg_rs_slots, refs);
   let img_fns = functions_referencing(img, img_rs_slots, refs);

   let svg_cands = collect_tag_callees(img, &svg_fns, PRIM_MONOCHROME_SPRITE);
   let img_cands = collect_tag_callees(img, &img_fns, PRIM_POLYCHROME_SPRITE);

   let (paint_svg, paint_image, insert_prim_va, scene_off) =
      match_svg_and_image(&svg_cands, &img_cands);

   let (paint_quad_va, paint_glyph_va) = match (insert_prim_va, scene_off) {
      (Some(ip), Some(soff)) => locate_quad_and_glyph(img, ip, soff),
      _ => (None, None),
   };

   let (window_rem_size_off, window_rem_size_stack_off) = paint_image
      .as_ref()
      .map(|p| rem_size_offsets_in_func(img, p.owner_fn_va))
      .unwrap_or((None, None));

   let (window_opacity_off, window_scale_factor_off) = locate_opacity_and_scale(
      img,
      paint_quad_va,
      paint_svg.as_ref().map(|p| p.callee_va),
      paint_image.as_ref().map(|p| p.callee_va),
      window_rem_size_off,
   );

   ThemePaintSigs {
      paint_svg_rva: paint_svg.map(|p| img.va_to_rva(p.callee_va)),
      paint_image_rva: paint_image.map(|p| img.va_to_rva(p.callee_va)),
      paint_quad_rva: paint_quad_va.map(|va| img.va_to_rva(va)),
      paint_glyph_rva: paint_glyph_va.map(|va| img.va_to_rva(va)),
      window_opacity_off,
      window_scale_factor_off,
      window_rem_size_off,
      window_rem_size_stack_off,
   }
}

pub(super) fn functions_referencing(
   img: &BinaryImage<'_>,
   slots: &HashSet<u64>,
   refs: &[CodeRef],
) -> HashSet<u64> {
   let mut out = HashSet::new();
   if slots.is_empty() {
      return out;
   }
   for r in refs {
      if slots.contains(&r.target_va) {
         if let Some(range) = img.find_function(r.insn_va) {
            out.insert(range.start);
         }
      }
   }
   out
}

fn collect_tag_callees(
   img: &BinaryImage<'_>,
   owner_fns: &HashSet<u64>,
   wanted_tag: u64,
) -> Vec<PrimCallee> {
   let mut out = Vec::new();
   let mut checked_callees: HashMap<u64, HashSet<(u64, i64)>> = HashMap::new();

   for &owner_va in owner_fns {
      let mut counts: HashMap<u64, usize> = HashMap::new();
      for step in func_decode::decode_func_at(img, owner_va) {
         if let StepOp::Call { target } = step.op {
            if let Some(real) = resolve_real_call(img, target) {
               if img.text.contains_va(real) {
                  *counts.entry(real).or_default() += 1;
               }
            }
         }
      }
      for (callee_va, caller_count) in counts {
         let matches = checked_callees.entry(callee_va).or_insert_with(|| {
            collect_insert_prim_calls(img, callee_va)
               .into_iter()
               .filter(|c| c.tags.contains(&wanted_tag))
               .map(|c| (c.target_va, c.scene_off))
               .collect()
         });
         for &(insert_prim_va, scene_off) in matches.iter() {
            out.push(PrimCallee {
               callee_va,
               caller_count,
               insert_prim_va,
               scene_off,
               owner_fn_va: owner_va,
            });
         }
      }
   }
   out
}

fn match_svg_and_image<'a>(
   svg_cands: &'a [PrimCallee],
   img_cands: &'a [PrimCallee],
) -> (
   Option<&'a PrimCallee>,
   Option<&'a PrimCallee>,
   Option<u64>,
   Option<i64>,
) {
   let mut pairs: HashSet<(u64, i64)> = HashSet::new();
   let svg_keys: HashSet<(u64, i64)> = svg_cands
      .iter()
      .map(|c| (c.insert_prim_va, c.scene_off))
      .collect();
   for c in img_cands {
      let key = (c.insert_prim_va, c.scene_off);
      if svg_keys.contains(&key) {
         pairs.insert(key);
      }
   }
   if pairs.len() != 1 {
      return (None, None, None, None);
   }
   let (insert_prim_va, scene_off) = *pairs.iter().next().unwrap();

   let pick_unique = |cands: &'a [PrimCallee]| -> Option<&'a PrimCallee> {
      let matching: Vec<&PrimCallee> = cands
         .iter()
         .filter(|c| c.insert_prim_va == insert_prim_va && c.scene_off == scene_off)
         .collect();
      let unique_callees: HashSet<u64> = matching.iter().map(|c| c.callee_va).collect();
      if unique_callees.len() == 1 {
         return matching.into_iter().max_by_key(|c| c.caller_count);
      }
      // Prefer the callee invoked multiple times (e.g. `Svg::paint` calls
      // `Window::paint_svg` 3 times).
      let repeated: Vec<&PrimCallee> = matching
         .into_iter()
         .filter(|c| c.caller_count >= 2)
         .collect();
      let rep_callees: HashSet<u64> = repeated.iter().map(|c| c.callee_va).collect();
      (rep_callees.len() == 1)
         .then(|| repeated.into_iter().next())
         .flatten()
   };

   let svg = pick_unique(svg_cands);
   let img = pick_unique(img_cands);
   (svg, img, Some(insert_prim_va), Some(scene_off))
}

fn locate_quad_and_glyph(
   img: &BinaryImage<'_>,
   insert_prim_va: u64,
   scene_off: i64,
) -> (Option<u64>, Option<u64>) {
   let targets = HashSet::from([insert_prim_va]);
   let mut caller_fns = HashSet::new();
   for (site_va, _) in func_decode::find_callers(img, &targets) {
      if let Some(range) = img.find_function(site_va) {
         caller_fns.insert(range.start);
      }
   }

   let mut quad_hits = HashSet::new();
   let mut glyph_hits = HashSet::new();
   for fn_va in caller_fns {
      let mut tags = HashSet::new();
      for call in collect_insert_prim_calls(img, fn_va) {
         if call.target_va == insert_prim_va && call.scene_off == scene_off {
            tags.extend(call.tags);
         }
      }
      if tags.contains(&PRIM_QUAD)
         && !tags.contains(&PRIM_MONOCHROME_SPRITE)
         && !tags.contains(&PRIM_SUBPIXEL_SPRITE)
         && !tags.contains(&PRIM_POLYCHROME_SPRITE)
      {
         quad_hits.insert(fn_va);
      }
      if tags.contains(&PRIM_MONOCHROME_SPRITE) && tags.contains(&PRIM_SUBPIXEL_SPRITE) {
         glyph_hits.insert(fn_va);
      }
   }
   let quad = (quad_hits.len() == 1)
      .then(|| quad_hits.into_iter().next())
      .flatten();
   let glyph = (glyph_hits.len() == 1)
      .then(|| glyph_hits.into_iter().next())
      .flatten();
   (quad, glyph)
}

fn locate_opacity_and_scale(
   img: &BinaryImage<'_>,
   paint_quad_va: Option<u64>,
   paint_svg_va: Option<u64>,
   paint_image_va: Option<u64>,
   rem_size_off: Option<usize>,
) -> (Option<usize>, Option<usize>) {
   let (Some(quad_va), Some(svg_va)) = (paint_quad_va, paint_svg_va) else {
      return (None, None);
   };
   let quad_loads = window_fp_load_offsets(img, quad_va);
   let svg_loads = window_fp_load_offsets(img, svg_va);
   let img_loads = paint_image_va.map(|va| window_fp_load_offsets(img, va));

   let shared: Vec<usize> = quad_loads
      .into_iter()
      .filter(|off| Some(*off) != rem_size_off)
      .filter(|off| svg_loads.contains(off))
      .filter(|off| {
         img_loads
            .as_ref()
            .is_none_or(|v| v.is_empty() || v.contains(off))
      })
      .collect();
   let shared = if shared.len() > 2 {
      if let Some(rem) = rem_size_off {
         shared
            .into_iter()
            .filter(|&off| off.abs_diff(rem) <= 0x10)
            .collect()
      } else {
         shared
      }
   } else {
      shared
   };

   if shared.len() != 2 {
      return (None, None);
   }
   let (lo, hi) = if shared[0] < shared[1] {
      (shared[0], shared[1])
   } else {
      (shared[1], shared[0])
   };
   if lo.checked_add(4) != Some(hi) {
      return (None, None);
   }
   let Some(rem) = rem_size_off else {
      return (None, None);
   };
   if rem.checked_add(4) == Some(lo) && rem.checked_add(8) == Some(hi) {
      (Some(lo), Some(hi))
   } else {
      (None, None)
   }
}
