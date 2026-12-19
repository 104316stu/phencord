#![forbid(unsafe_code)]

//! Locator for `Interactivity::request_layout::<Svg>` by walking callers up
//! from `Svg::paint` to `ElementObject` vtable slot `+0x30`, reading slot
//! `+0x20`, and narrowing to the shared callee reaching
//! `compute_style_internal`.

use std::collections::{
   HashMap,
   HashSet,
};

use super::{
   node::collect_reachable,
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
      BinaryImage,
      CodeRef,
   },
};

/// `ElementObject` vtable slot offsets.
const VTABLE_SIZE_OFF: u64 = 0x08;
const VTABLE_ALIGN_OFF: u64 = 0x10;
const VTABLE_TYPE_ID_OFF: u64 = 0x18;
const VTABLE_REQUEST_LAYOUT_OFF: u64 = 0x20;
const VTABLE_PREPAINT_OFF: u64 = 0x28;
const VTABLE_PAINT_OFF: u64 = 0x30;

/// Scans `img.data` and `img.relocs` for valid `ElementObject` vtables whose
/// `+0x30` (`paint`) slot points into `paint_targets`, returning the resolved
/// `+0x20` (`request_layout`) targets.
fn find_vtable_slot20_from_slot30(img: &BinaryImage<'_>, paint_targets: &HashSet<u64>) -> Vec<u64> {
   let mut out = Vec::new();
   let mut seen_vt = HashSet::new();
   let mut check_vt = |slot30_va: u64| {
      let Some(vt_va) = slot30_va.checked_sub(VTABLE_PAINT_OFF) else {
         return;
      };
      if !vt_va.is_multiple_of(8) || !seen_vt.insert(vt_va) {
         return;
      }
      let (Some(drop_fn), Some(size), Some(align), Some(type_fn), Some(req_fn), Some(prepaint_fn)) = (
         img.read_ptr(vt_va),
         img.read_u64(vt_va + VTABLE_SIZE_OFF),
         img.read_u64(vt_va + VTABLE_ALIGN_OFF),
         img.read_ptr(vt_va + VTABLE_TYPE_ID_OFF),
         img.read_ptr(vt_va + VTABLE_REQUEST_LAYOUT_OFF),
         img.read_ptr(vt_va + VTABLE_PREPAINT_OFF),
      ) else {
         return;
      };
      let size_ok = (0x10..=0x2000).contains(&size) && size.is_multiple_of(8);
      let align_ok = align != 0 && align <= 64 && align.is_power_of_two();
      if size_ok
         && align_ok
         && img.text.contains_va(drop_fn)
         && img.text.contains_va(type_fn)
         && img.text.contains_va(req_fn)
         && img.text.contains_va(prepaint_fn)
      {
         out.push(unwrap_single_jump(img, req_fn));
      }
   };

   for sec in &img.data {
      let align_pad = ((8 - (sec.va % 8)) % 8) as usize;
      let bytes = sec.bytes;
      let mut off = align_pad;
      while off + 8 <= bytes.len() {
         let raw = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
         if let Some(decoded) = img.decode_pointer(raw) {
            if paint_targets.contains(&decoded) {
               check_vt(sec.va + off as u64);
            }
         }
         off += 8;
      }
   }
   for rel in &img.relocs {
      if paint_targets.contains(&rel.target_va) && rel.va.is_multiple_of(8) {
         check_vt(rel.va);
      }
   }
   out
}

fn unwrap_single_jump(img: &BinaryImage<'_>, slot: u64) -> u64 {
   let end = slot.saturating_add(8).min(img.text.end_va());
   let steps = func_decode::decode_func(img, slot, end);
   match steps.first() {
      Some(&Step {
         op: StepOp::Jump { target },
         ..
      }) if img.text.contains_va(target) => target,
      _ => slot,
   }
}

pub(super) fn locate_svg_request_layout(
   img: &BinaryImage<'_>,
   svg_rs_slots: &HashSet<u64>,
   refs: &[CodeRef],
   paint_svg_va: Option<u64>,
   compute_style_va: Option<u64>,
) -> Option<u64> {
   let svg_fns = functions_referencing(img, svg_rs_slots, refs);
   if svg_fns.is_empty() {
      return None;
   }
   let seed_fns: Vec<u64> = match paint_svg_va {
      Some(ps) => {
         let callers: Vec<u64> = svg_fns
            .iter()
            .copied()
            .filter(|&va| real_calls(img, &func_decode::decode_func_at(img, va)).contains(&ps))
            .collect();
         if callers.is_empty() {
            return None;
         }
         callers
      },
      None => svg_fns.into_iter().collect(),
   };

   let mut visited: HashSet<u64> = seed_fns.iter().copied().collect();
   let mut frontier: HashSet<u64> = visited.clone();
   let mut wrappers = Vec::new();
   for _depth in 0..12 {
      if frontier.is_empty() || visited.len() > 64 {
         break;
      }
      let found = find_vtable_slot20_from_slot30(img, &frontier);
      if !found.is_empty() {
         wrappers = found;
         break;
      }
      let callers = func_decode::find_callers(img, &frontier);
      let mut by_dst: HashMap<u64, HashSet<u64>> = HashMap::new();
      for (site_va, dst_va) in callers {
         if let Some(range) = img.find_function(site_va) {
            by_dst.entry(dst_va).or_default().insert(range.start);
         }
      }
      let mut next = HashSet::new();
      for (_, owners) in by_dst {
         if owners.len() <= 16 {
            for owner in owners {
               if visited.insert(owner) {
                  next.insert(owner);
               }
            }
         }
      }
      frontier = next;
   }
   if wrappers.is_empty() {
      return None;
   }

   // Prefer the shared direct callee reaching `compute_style_internal`
   // (`Interactivity::request_layout::<Svg>` on macOS `2.0.101686`).
   if let Some(cs_va) = compute_style_va {
      let mut common: Option<HashSet<u64>> = None;
      for &wrapper in &wrappers {
         let mut cands = HashSet::new();
         for callee in real_calls(img, &func_decode::decode_func_at(img, wrapper)) {
            if img.text.contains_va(callee) && collect_reachable(img, callee, 2).contains(&cs_va) {
               cands.insert(callee);
            }
         }
         common = Some(match common {
            None => cands,
            Some(prev) => prev.intersection(&cands).copied().collect(),
         });
      }
      if let Some(set) = common {
         if set.len() == 1 {
            return set.into_iter().next();
         }
         if set.len() > 1 {
            return None;
         }
      }
   }

   // Fail closed unless the 4-arg `Interactivity::request_layout::<Svg>`
   // callee is uniquely identified; falling back to the 3-arg
   // `Drawable<Svg>::request_layout` wrapper would mismatch the detour ABI.
   let _ = wrappers;
   None
}
