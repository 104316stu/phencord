//! Structural cross-platform (`aarch64` & `x86_64`) locator for Discord
//! Phoenix's outer sidebar width functions (`SidebarResize`).
//!
//! Instead of brittle prologue byte patterns, this locator resolves the
//! functions through `crate::index` and their call-graph structure:
//! 1. Anchor on all copies of the 60-byte type name
//!    `discord_desktop_workspace::ui::sidebar_resize::SidebarResize` in rodata
//!    and `core::panic::Location` slots ending in `ui/sidebar_resize.rs`.
//! 2. Find the unique small function `width(workspace, app) -> f32` that
//!    references `SidebarResize` once and is called by both `Workspace::render`
//!    (carrying a `ui/sidebar_resize.rs` panic location) and `end_drag`
//!    (referencing `SidebarResize` twice).
//! 3. Find the unique straight-line `column` caller of `width` that calls
//!    `width`, then `rail()`, subtracts them, and subtracts the border constant
//!    (or adds `-border`), yielding `rail_rva` and `border`.
//!
//! Linux builds inline `width` into `Workspace::render`, so the locator
//! intentionally returns `Err` there.

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use super::sidebar_collapse_decode::parse_column;
use crate::image::{
   BinaryImage,
   CodeRef,
};

/// RVAs and border constant needed to collapse Discord's outer sidebar column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SidebarCollapseSigs {
   /// `SidebarResize::width(workspace, app) -> f32` function entry RVA.
   pub width_rva:    u64,
   /// `SidebarResize` drag-end save function entry RVA.
   pub end_drag_rva: u64,
   /// Server rail width getter `rail() -> f32` function entry RVA.
   pub rail_rva:     u64,
   /// Border width in points subtracted in `column` (`width - rail - border`).
   pub border:       f32,
}

const SIDEBAR_RESIZE_TYPE: &[u8] = b"discord_desktop_workspace::ui::sidebar_resize::SidebarResize";
const RESIZE_SOURCE_SUFFIXES: &[&[u8]] = &[b"ui/sidebar_resize.rs", b"ui\\sidebar_resize.rs"];

const MIN_WIDTH_SIZE: u64 = 0x20;
const MAX_WIDTH_SIZE: u64 = 0x200;
/// `phencord-hook` reads up to 32 bytes when relocating an x86_64 prologue.
const HOOK_PROBE_BYTES: usize = 32;

/// Anchors collected up front during `locate_all` so `locate_sidebar_collapse`
/// reuses the single shared code-reference pass.
pub(crate) struct SidebarCollapseAnchors {
   sidebar_resize_vas: HashSet<u64>,
   resize_loc_slots:   HashSet<u64>,
}

impl SidebarCollapseAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      let sidebar_resize_vas = img
         .find_bytes_in_rodata(SIDEBAR_RESIZE_TYPE)
         .into_iter()
         .collect();
      let mut resize_loc_slots = HashSet::new();
      for suffix in RESIZE_SOURCE_SUFFIXES {
         for slot in crate::index::location_slots_by_suffix(img, suffix) {
            if location_has_separator_boundary(img, slot, suffix.len()) {
               resize_loc_slots.insert(slot);
            }
         }
      }
      Self {
         sidebar_resize_vas,
         resize_loc_slots,
      }
   }

   pub(crate) fn extend_targets(&self, targets: &mut HashSet<u64>) {
      targets.extend(&self.sidebar_resize_vas);
      targets.extend(&self.resize_loc_slots);
   }
}

fn location_has_separator_boundary(img: &BinaryImage<'_>, slot: u64, suffix_len: usize) -> bool {
   let (Some(ptr), Some(len)) = (img.read_ptr(slot), img.read_u64(slot + 8)) else {
      return false;
   };
   let len = len as usize;
   if len == suffix_len {
      return true;
   }
   len > suffix_len
      && ptr
         .checked_add((len - suffix_len - 1) as u64)
         .and_then(|va| img.read_va(va, 1))
         .is_some_and(|b| matches!(b, b"/" | b"\\"))
}

fn has_probe_room(img: &BinaryImage<'_>, fn_va: u64) -> bool {
   img.text.slice_at(fn_va, HOOK_PROBE_BYTES).is_some()
}

/// Standalone entry point used by tests and direct callers.
pub fn locate_sidebar_collapse(img: &BinaryImage<'_>) -> Result<SidebarCollapseSigs, String> {
   let anchors = SidebarCollapseAnchors::collect(img);
   if anchors.sidebar_resize_vas.is_empty() {
      return Err("sidebar_collapse: SidebarResize type name not found".to_owned());
   }
   if anchors.resize_loc_slots.is_empty() {
      return Err("sidebar_collapse: ui/sidebar_resize.rs panic location not found".to_owned());
   }
   let mut targets = HashSet::new();
   anchors.extend_targets(&mut targets);
   let refs = crate::index::code_refs(img, &targets);
   locate_sidebar_collapse_from_refs(img, &anchors, &refs)
}

/// Resolves `SidebarCollapseSigs` using the shared `locate_all` code-reference
/// pass and `crate::index::find_callers`.
pub(crate) fn locate_sidebar_collapse_from_refs(
   img: &BinaryImage<'_>,
   anchors: &SidebarCollapseAnchors,
   refs: &[CodeRef],
) -> Result<SidebarCollapseSigs, String> {
   if anchors.sidebar_resize_vas.is_empty() {
      return Err("sidebar_collapse: SidebarResize type name not found".to_owned());
   }
   if anchors.resize_loc_slots.is_empty() {
      return Err("sidebar_collapse: ui/sidebar_resize.rs panic location not found".to_owned());
   }

   let mut type_refs: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
   let mut resize_loc_funcs: BTreeSet<u64> = BTreeSet::new();
   for r in refs {
      let Some(range) = img.find_function(r.insn_va) else {
         continue;
      };
      if anchors.sidebar_resize_vas.contains(&r.target_va) {
         type_refs.entry(range.start).or_default().insert(r.insn_va);
      }
      if anchors.resize_loc_slots.contains(&r.target_va) {
         resize_loc_funcs.insert(range.start);
      }
   }
   if resize_loc_funcs.is_empty() {
      return Err("sidebar_collapse: Workspace::render anchor not found".to_owned());
   }

   let small_single_ref: HashSet<u64> = type_refs
      .iter()
      .filter(|&(&fn_va, sites)| {
         sites.len() == 1
            && img
               .find_function(fn_va)
               .is_some_and(|r| (MIN_WIDTH_SIZE..=MAX_WIDTH_SIZE).contains(&(r.end - r.start)))
            && has_probe_room(img, fn_va)
      })
      .map(|(&fn_va, _)| fn_va)
      .collect();
   if small_single_ref.is_empty() {
      return Err("sidebar_collapse: no small single-ref SidebarResize candidate found".to_owned());
   }

   let caller_sites = crate::index::find_callers(img, &small_single_ref);
   let mut callers_by_callee: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
   for (site_va, callee_va) in caller_sites {
      if let Some(caller) = img.find_function(site_va) {
         callers_by_callee
            .entry(callee_va)
            .or_default()
            .insert(caller.start);
      }
   }

   let called_by_render: BTreeSet<u64> = callers_by_callee
      .iter()
      .filter(|&(&callee, callers)| {
         callers
            .iter()
            .any(|&c| c != callee && resize_loc_funcs.contains(&c))
      })
      .map(|(&callee, _)| callee)
      .collect();
   if called_by_render.is_empty() {
      return Err(
         "sidebar_collapse: width function called by Workspace::render not found".to_owned(),
      );
   }

   let called_by_end_drag: BTreeSet<u64> = callers_by_callee
      .iter()
      .filter(|&(&callee, callers)| {
         callers
            .iter()
            .any(|&c| c != callee && type_refs.get(&c).is_some_and(|s| s.len() == 2))
      })
      .map(|(&callee, _)| callee)
      .collect();
   if called_by_end_drag.is_empty() {
      return Err("sidebar_collapse: end_drag caller of width not found".to_owned());
   }

   let width_matches: Vec<u64> = called_by_render
      .intersection(&called_by_end_drag)
      .copied()
      .collect();
   let width_va = match width_matches.as_slice() {
      [only] => *only,
      [] => {
         return Err(
            "sidebar_collapse: no width candidate called by both Workspace::render and end_drag"
               .to_owned(),
         );
      },
      many => {
         return Err(format!(
            "sidebar_collapse: width matched {} candidates",
            many.len()
         ));
      },
   };

   let width_callers = &callers_by_callee[&width_va];
   let end_drags: Vec<u64> = width_callers
      .iter()
      .copied()
      .filter(|&c| c != width_va && type_refs.get(&c).is_some_and(|s| s.len() == 2))
      .collect();
   let end_drag_va = match end_drags.as_slice() {
      [only] => {
         if !has_probe_room(img, *only) {
            return Err("sidebar_collapse: end_drag lacks hook probe room".to_owned());
         }
         *only
      },
      [] => return Err("sidebar_collapse: end_drag caller of width not found".to_owned()),
      many => {
         return Err(format!(
            "sidebar_collapse: end_drag matched {} callers",
            many.len()
         ));
      },
   };

   let mut columns: Vec<(u64, f32)> = Vec::new();
   for &caller_va in width_callers {
      if caller_va == width_va || caller_va == end_drag_va {
         continue;
      }
      columns.extend(parse_column(img, caller_va, width_va));
   }
   let (rail_va, border) = match columns.as_slice() {
      [only] => *only,
      [] => return Err("sidebar_collapse: column caller of width not found".to_owned()),
      many => {
         return Err(format!(
            "sidebar_collapse: column caller of width matched {} places",
            many.len()
         ));
      },
   };

   Ok(SidebarCollapseSigs {
      width_rva: img.va_to_rva(width_va),
      end_drag_rva: img.va_to_rva(end_drag_va),
      rail_rva: img.va_to_rva(rail_va),
      border,
   })
}
