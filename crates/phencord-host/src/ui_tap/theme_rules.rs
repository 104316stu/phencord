//! Runtime application of compiled Sunbird element rules during `Div` layout.
//!
//! Mutates live `StyleRefinement` fields via `gpui::StyleMut`, allocates
//! `Interactivity::hover_style` on demand from Discord's allocator, injects
//! `::before` / `::after` pseudo-elements, and resolves inherited `::text`
//! colors for `after_text`.

use std::{
   ptr,
   sync::OnceLock,
};

use phencord_sigscan::StyleOffsets;
use phencord_themes::{
   Color,
   ElementRules,
   ElementStyle,
   MatchedDivStyles,
   PathNode,
   PseudoEffect,
};

use super::{
   TapSyms,
   raw::{
      self,
      IdPath,
   },
};
use crate::gpui::StyleMut;

/// Cached byte image of a freshly constructed `StyleRefinement::default()`,
/// captured once from Discord's `Div::new` so missing `hover_style` boxes can
/// be allocated cleanly through Discord's allocator.
static DEFAULT_STYLE_TEMPLATE: OnceLock<Box<[u8]>> = OnceLock::new();

#[cfg(test)]
thread_local! {
   static TEST_STYLE_TEMPLATE: std::cell::RefCell<Option<Vec<u8>>> =
      const { std::cell::RefCell::new(None) };
}

/// Snapshot of one open `Div` frame copied out of `STACK` before borrowing
/// nothing across GPUI calls.
#[derive(Clone, Copy)]
pub(super) struct FrameSnap {
   pub(super) inter:       *mut u8,
   pub(super) path:        Option<IdPath>,
   pub(super) stack_len:   usize,
   pub(super) child_index: Option<u32>,
   pub(super) child_count: Option<u32>,
}

/// Borrowed layout context for applying element rules to one `Div`.
pub(super) struct DivRuleCtx<'a> {
   pub(super) frames:             &'a [FrameSnap],
   pub(super) own_id:             Option<&'a str>,
   pub(super) own_elem_id:        Option<raw::ElementId<'a>>,
   pub(super) own_path:           Option<IdPath>,
   pub(super) live_stack:         Option<IdPath>,
   pub(super) outer_depth:        Option<usize>,
   pub(super) own_ordinal:        u32,
   pub(super) parent_child_count: u32,
   pub(super) parent_text_color:  Option<Color>,
}

/// Builds the live `PathNode` chain and applies element rules under the
/// element-rule panic circuit breaker.
///
/// # Safety
/// Every pointer in `ctx`, `div`, and `inter` must remain live for this call,
/// and `syms` must match the running Discord binary.
pub(super) unsafe fn apply_div_rules(
   rules: &ElementRules,
   syms: &TapSyms,
   div: *mut u8,
   inter: *mut u8,
   ctx: &DivRuleCtx<'_>,
) -> Option<Color> {
   std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      // SAFETY: forwarded caller contract.
      let (div_path, _) = unsafe {
         build_div_path(
            ctx.frames,
            syms,
            ctx.own_id,
            ctx.own_path,
            ctx.live_stack,
            ctx.outer_depth,
            ctx.own_ordinal,
            ctx.parent_child_count,
         )
      };
      // SAFETY: forwarded caller contract.
      unsafe {
         apply_for_div_with(
            rules,
            syms,
            div,
            inter,
            &div_path,
            ctx.parent_text_color,
            super::style_font_family_off(),
            |is_before| hash_instance_path(ctx, syms, is_before),
         )
      }
   }))
   .unwrap_or_else(|_| {
      super::trip_element_rules_breaker("element rules panicked during div layout");
      None
   })
}

/// Hashes the full `(name, number)` element-id path to produce a deterministic
/// per-instance key for lying-snow `Pile`s and `-phencord-pick` image choices.
/// Returns `None` when the path has no named or numbered `ElementId`s at all.
///
/// # Safety
/// `ctx.frames`, `ctx.own_path`, and `ctx.live_stack` must point to live GPUI
/// memory for this call.
unsafe fn hash_instance_path(ctx: &DivRuleCtx<'_>, syms: &TapSyms, is_before: bool) -> Option<u64> {
   let mut h: u64 = 0xCBF2_9CE4_8422_2325;
   let mut any = false;
   let mut feed = |bytes: &[u8]| {
      for &b in bytes {
         h ^= u64::from(b);
         h = h.wrapping_mul(0x0000_0100_0000_01B3);
      }
   };
   let mut feed_elem = |el: raw::ElementId<'_>| {
      if el.name.is_empty() && el.number.is_none() {
         return;
      }
      any = true;
      feed(&[0x01]);
      feed(el.name.as_bytes());
      feed(&[0x00]);
      if let Some(n) = el.number {
         feed(&[0x02]);
         feed(&n.to_le_bytes());
      }
   };

   if let Some(p) = ctx.own_path {
      for i in 0..p.len() {
         // SAFETY: `p` is live for this call and `i < p.len()`.
         if let Some(el) = unsafe { p.get(i) } {
            feed_elem(el);
         }
      }
   } else {
      if let Some(sp) = ctx.live_stack {
         for i in 0..sp.len() {
            // SAFETY: `sp` is live for this call and `i < sp.len()`.
            if let Some(el) = unsafe { sp.get(i) } {
               feed_elem(el);
            }
         }
      }
      for f in ctx.frames {
         if !f.inter.is_null() {
            // SAFETY: `f.inter` is a live `Interactivity`.
            if let Some(el) = unsafe { raw::element_id(f.inter.add(syms.element_id_off)) } {
               feed_elem(el);
            }
         }
      }
      if let Some(el) = ctx.own_elem_id {
         feed_elem(el);
      }
   }
   if !any {
      return None;
   }
   feed(&[u8::from(is_before)]);
   Some(h)
}

/// Builds the live `PathNode` chain from window root to the `Div` currently
/// entering layout.
///
/// # Safety
/// Every `inter` and `IdPath` in `frames`, plus `own_path` and `live_stack`,
/// must point to live GPUI memory for `'a`.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn build_div_path<'a>(
   frames: &[FrameSnap],
   syms: &TapSyms,
   own_id: Option<&'a str>,
   own_path: Option<IdPath>,
   live_stack: Option<IdPath>,
   outer_depth: Option<usize>,
   own_ordinal: u32,
   parent_child_count: u32,
) -> (Vec<PathNode<'a>>, bool) {
   let mut out = Vec::with_capacity(frames.len() + 8);

   if frames.is_empty() {
      let around = own_path.map(IdPath::without_last).or(live_stack);
      if let Some(p) = around {
         for i in 0..p.len() {
            // SAFETY: `p` is live for `'a` and `i < p.len()`.
            if let Some(el) = unsafe { p.get(i) } {
               if !el.name.is_empty() {
                  out.push(PathNode {
                     id:          Some(el.name),
                     is_div:      false,
                     child_index: None,
                     child_count: None,
                  });
               }
            }
         }
      }
      out.push(PathNode {
         id:          own_id,
         is_div:      true,
         // Spec: each row of a scrolling list (pass root) is a first child.
         child_index: Some(1),
         child_count: None,
      });
      return (out, false);
   }

   // Leading ancestors above the pass root `frames[0]`, sliced from the fresh
   // `live_stack` when the root is anonymous so no stale SmallVec pointer is
   // ever kept across frames.
   let root_around = frames[0]
      .path
      .map(IdPath::without_last)
      .or_else(|| live_stack.map(|s| s.prefix(frames[0].stack_len)));
   if let Some(p) = root_around {
      for i in 0..p.len() {
         // SAFETY: `p` is live for `'a` and `i < p.len()`.
         if let Some(el) = unsafe { p.get(i) } {
            if !el.name.is_empty() {
               out.push(PathNode {
                  id:          Some(el.name),
                  is_div:      false,
                  child_index: None,
                  child_count: None,
               });
            }
         }
      }
   }

   let mut prev_depth = (frames[0].stack_len > 0).then_some(frames[0].stack_len);
   for (idx, f) in frames.iter().enumerate() {
      if idx > 0 {
         let f_stack = live_stack.map(|s| s.prefix(f.stack_len));
         push_wrappers(&mut out, f.path, f_stack, prev_depth);
      }
      let f_id = if f.inter.is_null() {
         None
      } else {
         // SAFETY: `f.inter` is a live `Interactivity` for `'a`.
         unsafe { raw::element_id(f.inter.add(syms.element_id_off)) }.map(|e| e.name)
      };
      out.push(PathNode {
         id:          f_id,
         is_div:      true,
         child_index: f.child_index,
         child_count: f.child_count,
      });
      let f_depth = (f.stack_len > 0).then_some(f.stack_len);
      prev_depth = match (prev_depth, f_depth) {
         (Some(a), Some(b)) => Some(a.max(b)),
         (a, b) => a.or(b),
      };
   }

   let saw_wrapper = push_wrappers(&mut out, own_path, live_stack, outer_depth);
   let (child_index, child_count) = if saw_wrapper {
      // Spec: a container rendered inside a component has no sibling place.
      (None, None)
   } else {
      (
         (own_ordinal > 0).then_some(own_ordinal),
         (parent_child_count > 0).then_some(parent_child_count),
      )
   };
   out.push(PathNode {
      id: own_id,
      is_div: true,
      child_index,
      child_count,
   });
   (out, saw_wrapper)
}

fn push_wrappers<'a>(
   out: &mut Vec<PathNode<'a>>,
   path: Option<IdPath>,
   stack_path: Option<IdPath>,
   outer_depth: Option<usize>,
) -> bool {
   let (src, range) = match (path, stack_path, outer_depth) {
      (Some(p), _, Some(from)) if from < p.len() => (Some(p), from..p.len().saturating_sub(1)),
      (None, Some(sp), Some(from)) if from < sp.len() => (Some(sp), from..sp.len()),
      _ => (None, 0..0),
   };
   let mut any = false;
   if let Some(p) = src {
      for i in range {
         // SAFETY: `p` is live for `'a` and `i < p.len()`.
         if let Some(w) = unsafe { p.get(i) } {
            if !w.name.is_empty() {
               out.push(PathNode {
                  id:          Some(w.name),
                  is_div:      false,
                  child_index: None,
                  child_count: None,
               });
               any = true;
            }
         }
      }
   }
   any
}

/// Applies all matching element rules (`base`, `:hover`, `::before`, `::after`)
/// to `div`/`inter` and returns the effective text color to apply to descendant
/// text elements.
///
/// # Safety
/// `div` and `inter` must be a live `Div` and its `Interactivity` about to be
/// laid out on the UI thread, and `syms` verified for the running Discord
/// binary.
#[cfg(test)]
pub(super) unsafe fn apply_for_div(
   rules: &ElementRules,
   syms: &TapSyms,
   div: *mut u8,
   inter: *mut u8,
   path: &[PathNode<'_>],
   parent_text_color: Option<Color>,
) -> Option<Color> {
   // SAFETY: forwarded caller contract.
   unsafe {
      apply_for_div_with(
         rules,
         syms,
         div,
         inter,
         path,
         parent_text_color,
         super::style_font_family_off(),
         |_| None,
      )
   }
}

/// The key of a pseudo-element, if it needs one, and that of the snow on the
/// other side of the same element, if it is a snowman who stands there.
fn pseudo_keys(
   matched: &MatchedDivStyles,
   is_before: bool,
   instance_key: &impl Fn(bool) -> Option<u64>,
) -> [Option<u64>; 2] {
   let (own, other) = if is_before {
      (&matched.before, &matched.after)
   } else {
      (&matched.after, &matched.before)
   };
   let effect = |style: &Option<ElementStyle>| style.as_ref().and_then(|style| style.effect);
   let has_picks = own
      .as_ref()
      .is_some_and(|style| !style.content_pick_paths.is_empty());
   let needs_key = effect(own).is_some() || has_picks;
   let has_picture = |style: &ElementStyle| {
      style.content_image_path.is_some() || !style.content_pick_paths.is_empty()
   };
   let has_snow = other.as_ref().is_some_and(|style| {
      style.effect == Some(PseudoEffect::Snow) && !style.display_none && has_picture(style)
   });
   let is_on_snow = effect(own) == Some(PseudoEffect::Snowman) && has_snow;
   [
      needs_key.then(|| instance_key(is_before)).flatten(),
      is_on_snow.then(|| instance_key(!is_before)).flatten(),
   ]
}

#[allow(clippy::too_many_arguments)]
unsafe fn apply_for_div_with(
   rules: &ElementRules,
   syms: &TapSyms,
   div: *mut u8,
   inter: *mut u8,
   path: &[PathNode<'_>],
   parent_text_color: Option<Color>,
   font_family_off: Option<usize>,
   instance_key: impl Fn(bool) -> Option<u64>,
) -> Option<Color> {
   let matched = rules.match_div(path);

   if let Some(ref style_offs) = syms.style_offsets {
      let limit = syms
         .style_alloc_size
         .map_or(style_offs.bytes, |sz| sz.min(style_offs.bytes));
      if style_spans_fit(style_offs, limit) {
         if let Some(ref base) = matched.base {
            // SAFETY: `inter + syms.style_off` holds `Box<StyleRefinement>`.
            let base_ptr = unsafe { inter.add(syms.style_off).cast::<*mut u8>().read_unaligned() };
            if !base_ptr.is_null() {
               // SAFETY: `base_ptr` points to a live `StyleRefinement` owned by
               // `inter` of at least `limit` bytes matching `style_offs`.
               unsafe {
                  apply_style_to_ptr(base_ptr, style_offs, limit, font_family_off, base);
               }
            }
         }

         if let Some(ref hover) = matched.hover {
            if let (Some(hover_off), Some(alloc_size)) =
               (syms.hover_style_off, syms.style_alloc_size)
            {
               // SAFETY: `inter`, `hover_off`, `alloc_size`, and `style_offs`
               // are verified for this Discord binary.
               unsafe {
                  apply_hover_style(
                     inter,
                     hover_off,
                     alloc_size,
                     style_offs,
                     font_family_off,
                     hover,
                  );
               }
            }
         }
      }
   }

   for (is_before, place) in [(true, 0), (false, usize::MAX)] {
      let side = if is_before {
         &matched.before
      } else {
         &matched.after
      };
      let Some(style) = side else {
         continue;
      };
      let [own, snow] = pseudo_keys(&matched, is_before, &instance_key);
      if let Some(elem) = crate::gpui::build_pseudo_element(style, is_before, own, snow) {
         // SAFETY: `div` is a live `Div` not yet laid out; `elem` was built in
         // this frame.
         let _ = unsafe { raw::insert_child(div, place, elem) };
      }
   }

   let base_color = matched.base.as_ref().and_then(|b| b.color);
   if !rules.needs_text_hook() && base_color.is_none() && parent_text_color.is_none() {
      return None;
   }
   // Per spec, container `color` does not force text color when `:hover` sets a
   // color on the same container (including inherited `parent_text_color`).
   if matched.hover.as_ref().is_some_and(|h| h.color.is_some()) {
      return None;
   }
   rules
      .match_text_color(path)
      .or(base_color)
      .or(parent_text_color)
}

/// Checks that every `StyleRefinement` field read or written by
/// `StyleMut::apply_element_style` (plus `mouse_cursor`) fits strictly within
/// `alloc_size` without integer overflow.
pub(super) fn style_spans_fit(st: &StyleOffsets, alloc_size: usize) -> bool {
   if alloc_size == 0 {
      return false;
   }
   let fits = |off: usize, len: usize| off.checked_add(len).is_some_and(|end| end <= alloc_size);
   let opt_fits = |off: Option<usize>, len: usize| off.is_none_or(|o| fits(o, len));

   fits(st.background, 0x48)
      && fits(st.text_color, 0x14)
      && fits(st.border_color, 0x14)
      && fits(st.border_widths, 0x20)
      && fits(st.corner_radii, 0x20)
      && fits(st.padding, 0x20)
      && fits(st.margin, 0x20)
      && fits(st.inset, 0x20)
      && fits(st.size, 0x10)
      && fits(st.min_size, 0x10)
      && fits(st.max_size, 0x10)
      && fits(st.gap, 0x10)
      && fits(st.font_size, 0x08)
      && fits(st.line_height, 0x08)
      && fits(st.font_weight, 0x08)
      && fits(st.flex_grow, 0x08)
      && fits(st.flex_shrink, 0x08)
      && fits(st.opacity, 0x08)
      && fits(st.overflow, 2)
      && fits(st.position, 1)
      && fits(st.flex_wrap, 1)
      && fits(st.align_items, 1)
      && fits(st.justify_content, 1)
      && fits(st.mouse_cursor, 1)
      && opt_fits(st.display, 1)
      && opt_fits(st.flex_direction, 1)
      && opt_fits(st.align_self, 1)
}

/// Applies `style` to a uniquely borrowed `StyleRefinement` buffer, releasing
/// any existing `SharedString::ARC` `font_family` via Discord's allocator
/// before `StyleMut` overwrites the slot.
///
/// # Safety
/// `ptr` must point to a valid, uniquely borrowed `StyleRefinement` of at least
/// `limit` bytes matching `style_offs`.
unsafe fn apply_style_to_ptr(
   ptr: *mut u8,
   style_offs: &StyleOffsets,
   limit: usize,
   font_family_off: Option<usize>,
   style: &ElementStyle,
) {
   let valid_font_off = font_family_off.filter(|&off| {
      off.checked_add(std::mem::size_of::<crate::gpui::SharedString>())
         .is_some_and(|end| end <= limit)
   });
   if let (Some(off), Some(fam)) = (valid_font_off, style.font_family.as_deref()) {
      if !fam.is_empty() {
         // SAFETY: `off..off + 24` is validated against `limit` and `ptr` is
         // uniquely borrowed.
         unsafe {
            let slot = ptr.add(off);
            if *slot == crate::gpui::SharedString::ARC {
               super::alloc::drop_shared_string(slot);
               *slot = 0xFF;
            }
         }
      }
   }
   // SAFETY: `ptr` is a live `StyleRefinement` matching `style_offs` within
   // `limit`.
   let mut sm = unsafe { StyleMut::new(ptr, *style_offs) };
   sm.set_style_limit(limit);
   sm.set_font_family_off(valid_font_off);
   sm.apply_element_style(style);
}

/// Applies `hover` onto `Interactivity::hover_style`, allocating a fresh
/// `StyleRefinement::default()` box through Discord's allocator if currently
/// `None`.
///
/// # Safety
/// `inter + hover_off` must be `Option<Box<StyleRefinement>>` in a live
/// `Interactivity`, and `alloc_size` must match Discord's exact
/// `size_of::<StyleRefinement>()` passed to `__rust_alloc(_, 8)`.
unsafe fn apply_hover_style(
   inter: *mut u8,
   hover_off: usize,
   alloc_size: usize,
   style_offs: &StyleOffsets,
   font_family_off: Option<usize>,
   hover: &ElementStyle,
) -> bool {
   let limit = alloc_size.min(style_offs.bytes);
   // SAFETY: forwarded contract.
   let Some(hover_ptr) = (unsafe { hover_style_box(inter, hover_off, alloc_size, style_offs) })
   else {
      return false;
   };
   // SAFETY: `hover_ptr` is a live `StyleRefinement` owned by `inter` of at
   // least `limit` bytes.
   unsafe { apply_style_to_ptr(hover_ptr, style_offs, limit, font_family_off, hover) };
   true
}

/// `Interactivity::hover_style`, made first where there is none.
///
/// # Safety
/// As for [`apply_hover_style`].
unsafe fn hover_style_box(
   inter: *mut u8,
   hover_off: usize,
   alloc_size: usize,
   style_offs: &StyleOffsets,
) -> Option<*mut u8> {
   if !style_spans_fit(style_offs, alloc_size.min(style_offs.bytes)) {
      return None;
   }
   // SAFETY: `inter + hover_off` is `Option<Box<StyleRefinement>>` (nullable
   // pointer with alignment 8).
   let slot = unsafe { inter.add(hover_off).cast::<*mut u8>() };
   let mut hover_ptr = unsafe { slot.read_unaligned() };
   if hover_ptr.is_null() {
      let new_ptr = alloc_default_style_box(alloc_size)?;
      // SAFETY: `new_ptr` was allocated with Discord's allocator using layout
      // `(alloc_size, 8)` and initialized with `StyleRefinement::default()`
      // bytes (zero nested heap allocations), so Discord's `Drop` frees it
      // cleanly.
      unsafe { slot.write_unaligned(new_ptr) };
      hover_ptr = new_ptr;
   }
   Some(hover_ptr)
}

/// The style an element of Phencord has while the mouse is over it, for it to
/// fill in; `None` where this Discord is not known well enough.
///
/// # Safety
/// `inter` must be the live `Interactivity` of a `Div` not yet laid out.
pub(crate) unsafe fn own_hover_style(inter: *mut u8) -> Option<(*mut u8, usize)> {
   let syms = super::SYMS.get()?;
   let (hover_off, alloc_size) = (syms.hover_style_off?, syms.style_alloc_size?);
   let style_offs = syms.style_offsets.as_ref()?;
   // SAFETY: the offsets are verified for this Discord binary.
   let style = unsafe { hover_style_box(inter, hover_off, alloc_size, style_offs) }?;
   Some((style, alloc_size.min(style_offs.bytes)))
}

fn alloc_default_style_box(alloc_size: usize) -> Option<*mut u8> {
   #[cfg(test)]
   {
      if let Some(ptr) = TEST_STYLE_TEMPLATE.with_borrow(|tpl| {
         let bytes = tpl.as_ref()?;
         if bytes.len() != alloc_size {
            return None;
         }
         let p = super::alloc_raw(alloc_size, 8)?;
         // SAFETY: `p` is a fresh `(alloc_size, 8)` block and `bytes` has
         // length `alloc_size`.
         unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), p, alloc_size) };
         Some(p)
      }) {
         return Some(ptr);
      }
   }

   let tpl = if let Some(cached) = DEFAULT_STYLE_TEMPLATE.get() {
      cached.as_ref()
   } else {
      let captured = crate::gpui::capture_default_style_template(alloc_size)?;
      let _ = DEFAULT_STYLE_TEMPLATE.set(captured.into_boxed_slice());
      DEFAULT_STYLE_TEMPLATE.get()?.as_ref()
   };
   if tpl.len() != alloc_size {
      return None;
   }
   let p = super::alloc_raw(alloc_size, 8)?;
   // SAFETY: `p` is a fresh `(alloc_size, 8)` allocation from Discord's
   // allocator and `tpl` has length `alloc_size`.
   unsafe { ptr::copy_nonoverlapping(tpl.as_ptr(), p, alloc_size) };
   Some(p)
}

#[cfg(test)]
mod tests {
   use phencord_sigscan::StyleOffsets;
   use phencord_themes::{
      ThemeMode,
      parse_theme_sheet,
   };

   use super::*;
   use crate::ui_tap::alloc::test_hooks;

   fn test_style_offsets() -> StyleOffsets {
      StyleOffsets {
         bytes:           0x280,
         font_weight:     0x08,
         font_size:       0x10,
         line_height:     0x18,
         text_color:      0x20,
         flex_grow:       0x38,
         flex_shrink:     0x40,
         opacity:         0x48,
         border_widths:   0x50,
         corner_radii:    0x70,
         background:      0x90,
         padding:         0xD0,
         gap:             0xF0,
         size:            0x100,
         min_size:        0x110,
         max_size:        0x120,
         margin:          0x130,
         inset:           0x150,
         border_color:    0x170,
         overflow:        0x270,
         position:        0x275,
         flex_wrap:       0x276,
         align_items:     0x279,
         justify_content: 0x27C,
         mouse_cursor:    0x27D,
         display:         Some(0x274),
         flex_direction:  Some(0x278),
         align_self:      Some(0x27A),
      }
   }

   unsafe extern "C" fn dummy_inter(div: *mut u8) -> *mut u8 {
      div
   }

   fn test_syms(style_offs: StyleOffsets) -> TapSyms {
      TapSyms {
         div_layout:          0,
         text_model:          None,
         div_interactivity:   dummy_inter,
         element_id_off:      0x10,
         style_off:           0x80,
         automation_id_off:   None,
         display_off:         style_offs.display,
         background_off:      Some(style_offs.background),
         mouse_down_vec_off:  None,
         mouse_up_vec_off:    None,
         click_vec_off:       None,
         aux_click_vec_off:   None,
         app_propagate_off:   None,
         hitbox_is_hovered:   None,
         window_id_stack_off: None,
         occlude_off:         None,
         style_offsets:       Some(style_offs),
         hover_style_off:     Some(0x88),
         style_alloc_size:    Some(0x280),
      }
   }

   #[test]
   fn applies_base_tint_partial_border_and_allocates_hover_box_cleanly() {
      let _alloc = test_hooks::Guard::install();
      let offs = test_style_offsets();
      let syms = test_syms(offs);

      // Seed default template with sentinel byte at 0x04 so we can verify
      // template bytes are preserved on newly allocated hover_style boxes.
      let mut tpl = vec![0u8; 0x280];
      tpl[0x04] = 0xAA;
      TEST_STYLE_TEMPLATE.with_borrow_mut(|slot| *slot = Some(tpl));

      let css = r#"
         #sidebar-nav {
            background-tint: #ff000080;
            border-top-width: 2px;
            border-radius: 12px;
            padding: 4px 8px;
            align-self: center;
            color: #112233;
         }
         #sidebar-nav:hover {
            background: #00ff00;
            opacity: 0.5;
         }
      "#;
      let sheet = parse_theme_sheet(css, "test.theme.css", None, &Default::default());
      let rules = &sheet.for_mode(ThemeMode::Dark).elements;

      // Pre-populate Discord's solid background with alpha 0.5 and existing
      // bottom border width 3px so we verify tint alpha multiplication &
      // partial edge preservation.
      let mut base_style = vec![0u8; 0x280];
      unsafe {
         base_style
            .as_mut_ptr()
            .add(offs.background + 4)
            .cast::<u32>()
            .write_unaligned(0); // Some(Fill::Solid)
         base_style
            .as_mut_ptr()
            .add(offs.background + 8)
            .cast::<[f32; 4]>()
            .write_unaligned([0.0, 0.0, 0.2, 0.5]);
         // Bottom border width (slot 2 of border_widths): 3.0px
         base_style
            .as_mut_ptr()
            .add(offs.border_widths + 2 * 8)
            .cast::<u64>()
            .write_unaligned(((3.0_f32.to_bits() as u64) << 32) | 1);
      }

      let mut inter = vec![0u8; 0x100];
      unsafe {
         inter
            .as_mut_ptr()
            .add(syms.style_off)
            .cast::<*mut u8>()
            .write_unaligned(base_style.as_mut_ptr());
      }

      let path = [PathNode {
         id:          Some("sidebar-nav"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(2),
      }];

      let mut div = vec![0u8; 0x100];
      let text_col = unsafe {
         apply_for_div(
            rules,
            &syms,
            div.as_mut_ptr(),
            inter.as_mut_ptr(),
            &path,
            None,
         )
      };

      // Text color comes from container `color: #112233` (hover did not set
      // color).
      assert_eq!(text_col, Some(Color::rgba(0x11, 0x22, 0x33, 0xFF)));

      // Check background-tint: red tint (#ff000080, alpha ~0.502) * existing
      // alpha 0.5 ≈ 0.251!
      let bg_hsla = unsafe {
         base_style
            .as_ptr()
            .add(offs.background + 8)
            .cast::<[f32; 4]>()
            .read_unaligned()
      };
      assert!(
         bg_hsla[3] > 0.24 && bg_hsla[3] < 0.26,
         "tinted alpha={}",
         bg_hsla[3]
      );

      // Check partial border-top-width (2px) did NOT overwrite bottom (3px)!
      let top_bw = unsafe {
         base_style
            .as_ptr()
            .add(offs.border_widths)
            .cast::<u64>()
            .read_unaligned()
      };
      let bottom_bw = unsafe {
         base_style
            .as_ptr()
            .add(offs.border_widths + 2 * 8)
            .cast::<u64>()
            .read_unaligned()
      };
      assert_eq!(top_bw, (((2.0_f32 / 16.0).to_bits() as u64) << 32) | 1);
      assert_eq!(bottom_bw, ((3.0_f32.to_bits() as u64) << 32) | 1);

      // Check align-self: center (4)
      assert_eq!(base_style[offs.align_self.unwrap()], 4);

      // Check newly allocated hover_style box via Discord's allocator!
      let hover_ptr = unsafe {
         inter
            .as_ptr()
            .add(syms.hover_style_off.unwrap())
            .cast::<*mut u8>()
            .read_unaligned()
      };
      assert!(!hover_ptr.is_null(), "hover_style box must be allocated");
      unsafe {
         assert_eq!(*hover_ptr.add(0x04), 0xAA, "template sentinel preserved");
         let hover_op_tag = hover_ptr.add(offs.opacity).cast::<u32>().read_unaligned();
         let hover_op_val = hover_ptr
            .add(offs.opacity + 4)
            .cast::<f32>()
            .read_unaligned();
         assert_eq!(hover_op_tag, 1);
         assert!((hover_op_val - 0.5).abs() < 1.0e-4);

         // Simulate Discord dropping `Box<StyleRefinement>` with exact layout
         // `(0x280, 8)` and verify zero leaks & zero layout mismatches!
         super::super::dealloc_raw(hover_ptr, 0x280, 8);
      }
      assert_eq!(_alloc.stats(), (1, 1, 0, 0));
      TEST_STYLE_TEMPLATE.with_borrow_mut(|slot| *slot = None);
   }

   #[test]
   fn background_tint_does_nothing_when_discord_did_not_set_solid_bg() {
      let offs = test_style_offsets();
      let syms = test_syms(offs);
      let sheet = parse_theme_sheet(
         "#card { background-tint: #ffffff40; }",
         "t.theme.css",
         None,
         &Default::default(),
      );
      let mut base_style = vec![0u8; 0x280];
      unsafe {
         // Tag 2 = None (no solid background set by Discord).
         base_style
            .as_mut_ptr()
            .add(offs.background + 4)
            .cast::<u32>()
            .write_unaligned(2);
      }
      let mut inter = vec![0u8; 0x100];
      unsafe {
         inter
            .as_mut_ptr()
            .add(syms.style_off)
            .cast::<*mut u8>()
            .write_unaligned(base_style.as_mut_ptr());
      }
      let path = [PathNode {
         id:          Some("card"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      }];
      let mut div = vec![0u8; 0x100];
      unsafe {
         apply_for_div(
            &sheet.for_mode(ThemeMode::Dark).elements,
            &syms,
            div.as_mut_ptr(),
            inter.as_mut_ptr(),
            &path,
            None,
         );
      }
      let tag = unsafe {
         base_style
            .as_ptr()
            .add(offs.background + 4)
            .cast::<u32>()
            .read_unaligned()
      };
      assert_eq!(
         tag, 2,
         "background-tint must leave None background untouched"
      );
   }

   #[test]
   fn apply_hover_style_refuses_truncated_or_overflowing_style_spans() {
      let _alloc = test_hooks::Guard::install();
      let alloc_size = 0x280;
      let mut tpl = vec![0u8; alloc_size];
      tpl[0x04] = 0x55;
      TEST_STYLE_TEMPLATE.with_borrow_mut(|slot| *slot = Some(tpl));

      // `mouse_cursor` (0x27D) fits in 0x280, but `background` (0x240 + 0x48 =
      // 0x288) overflows the allocation.
      let mut bad_bg = test_style_offsets();
      bad_bg.background = 0x240;
      assert!(!style_spans_fit(&bad_bg, alloc_size));

      let mut bad_overflow = test_style_offsets();
      bad_overflow.overflow = 0x27F; // +2 > 0x280
      assert!(!style_spans_fit(&bad_overflow, alloc_size));

      let mut bad_border = test_style_offsets();
      bad_border.border_color = 0x26D; // +0x14 > 0x280
      assert!(!style_spans_fit(&bad_border, alloc_size));

      let mut ok_border = test_style_offsets();
      ok_border.border_color = 0x26C; // +0x14 == 0x280
      ok_border.text_color = 0x26C; // +0x14 == 0x280
      assert!(style_spans_fit(&ok_border, alloc_size));

      let mut bad_opt = test_style_offsets();
      bad_opt.align_self = Some(0x280);
      assert!(!style_spans_fit(&bad_opt, alloc_size));

      let mut wrapped = test_style_offsets();
      wrapped.background = usize::MAX - 0x10;
      assert!(!style_spans_fit(&wrapped, alloc_size));

      assert!(!style_spans_fit(&test_style_offsets(), 0));
      assert!(style_spans_fit(&test_style_offsets(), alloc_size));

      let mut inter = vec![0u8; 0x100];
      let hover = ElementStyle {
         background: Some(Color::rgba(0x00, 0xFF, 0x00, 0xFF)),
         ..ElementStyle::default()
      };
      // SAFETY: `inter` is a zeroed 0x100-byte fake `Interactivity` with slot
      // `0x88` holding a null `Option<Box<StyleRefinement>>`.
      let applied =
         unsafe { apply_hover_style(inter.as_mut_ptr(), 0x88, alloc_size, &bad_bg, None, &hover) };
      assert!(
         !applied,
         "apply_hover_style must refuse when background + 0x48 exceeds alloc_size"
      );
      // SAFETY: reading slot `0x88` written/left null above.
      let slot = unsafe { inter.as_ptr().add(0x88).cast::<*mut u8>().read_unaligned() };
      assert!(slot.is_null(), "hover_style slot must remain null");
      assert_eq!(_alloc.stats(), (0, 0, 0, 0));
      TEST_STYLE_TEMPLATE.with_borrow_mut(|slot| *slot = None);
   }

   #[test]
   fn hover_color_returns_none_even_with_parent_text_color() {
      let offs = test_style_offsets();
      let syms = test_syms(offs);
      let sheet = parse_theme_sheet(
         r#"
            #btn { color: #112233; }
            #btn:hover { color: #00ff00; }
         "#,
         "hover.theme.css",
         None,
         &Default::default(),
      );
      let mut base_style = vec![0u8; 0x280];
      let mut inter = vec![0u8; 0x100];
      let mut tpl = vec![0u8; 0x280];
      tpl[0] = 0;
      TEST_STYLE_TEMPLATE.with_borrow_mut(|slot| *slot = Some(tpl));
      // SAFETY: `inter` is a fake `Interactivity` whose `style_off` points to
      // `base_style`.
      unsafe {
         inter
            .as_mut_ptr()
            .add(syms.style_off)
            .cast::<*mut u8>()
            .write_unaligned(base_style.as_mut_ptr());
      }
      let _alloc = test_hooks::Guard::install();
      let path = [PathNode {
         id:          Some("btn"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      }];
      let mut div = vec![0u8; 0x100];
      // SAFETY: fake `div`/`inter` stay live for the call.
      let text_col = unsafe {
         apply_for_div(
            &sheet.for_mode(ThemeMode::Dark).elements,
            &syms,
            div.as_mut_ptr(),
            inter.as_mut_ptr(),
            &path,
            Some(Color::rgba(0xFF, 0x00, 0x00, 0xFF)),
         )
      };
      assert_eq!(
         text_col, None,
         "after_text must not override :hover text color with base or parent color"
      );
      // Clean up the hover box allocated via test_hooks.
      // SAFETY: reading slot written by `apply_hover_style`.
      let hover_ptr = unsafe {
         inter
            .as_ptr()
            .add(syms.hover_style_off.unwrap())
            .cast::<*mut u8>()
            .read_unaligned()
      };
      assert!(!hover_ptr.is_null());
      // SAFETY: allocated with `(0x280, 8)` by `alloc_default_style_box`.
      unsafe { super::super::dealloc_raw(hover_ptr, 0x280, 8) };
      assert_eq!(_alloc.stats(), (1, 1, 0, 0));
      TEST_STYLE_TEMPLATE.with_borrow_mut(|slot| *slot = None);
   }

   #[test]
   fn build_div_path_slices_fresh_stack_after_smallvec_spill() {
      let offs = test_style_offsets();
      let syms = test_syms(offs);
      let names: Vec<String> = (0..38).map(|i| format!("n{i}")).collect();
      let write_stack = |buf: &mut Vec<u8>, count: usize| {
         for (i, name) in names.iter().take(count).enumerate() {
            // SAFETY: `buf` is sized to `count * 0x28`.
            unsafe {
               let dst = buf.as_mut_ptr().add(i * 0x28).cast::<u64>();
               dst.write_unaligned(2); // ElementId::Name
               dst.add(1).write_unaligned(0x18);
               dst.add(2).write_unaligned(name.as_ptr() as u64);
               dst.add(3).write_unaligned(name.len() as u64);
            }
         }
      };

      // Simulate `Window::element_id_stack` spilling from an old buffer of 33
      // entries to a brand-new heap buffer of 38 entries, then poisoning and
      // dropping the old buffer before `build_div_path` runs.
      let mut old_buf = vec![0u8; 33 * 0x28];
      write_stack(&mut old_buf, 33);
      let mut new_buf = vec![0u8; 38 * 0x28];
      write_stack(&mut new_buf, 38);
      old_buf.fill(0xDD);
      drop(old_buf);

      let mut win = vec![0u8; 0x560];
      // SAFETY: fake `SmallVec<[ElementId; 32]>` spilled at offset `0x40`.
      unsafe {
         let sv = win.as_mut_ptr().add(0x40);
         sv.cast::<*const u8>().write_unaligned(new_buf.as_ptr());
         sv.add(8).cast::<usize>().write_unaligned(38);
         sv.add(0x500).cast::<usize>().write_unaligned(64);
      }
      // SAFETY: `win` and `new_buf` are live.
      let live_stack = unsafe { IdPath::from_window_stack(win.as_ptr(), 0x40) }.expect("spilled");

      let frames = [
         FrameSnap {
            inter:       ptr::null_mut(),
            path:        None,
            stack_len:   33,
            child_index: Some(1),
            child_count: None,
         },
         FrameSnap {
            inter:       ptr::null_mut(),
            path:        None,
            stack_len:   35,
            child_index: Some(1),
            child_count: Some(1),
         },
      ];
      // SAFETY: `live_stack` points at `new_buf` which outlives `path`.
      let (path, saw_wrapper) = unsafe {
         build_div_path(
            &frames,
            &syms,
            Some("leaf"),
            None,
            Some(live_stack),
            Some(35),
            1,
            1,
         )
      };
      assert!(saw_wrapper);
      let got_ids: Vec<Option<&str>> = path.iter().map(|p| p.id).collect();
      let mut expected: Vec<Option<&str>> = names[..33].iter().map(|s| Some(s.as_str())).collect();
      expected.push(None); // frames[0] anonymous Div
      expected.extend(names[33..35].iter().map(|s| Some(s.as_str())));
      expected.push(None); // frames[1] anonymous Div
      expected.extend(names[35..38].iter().map(|s| Some(s.as_str())));
      expected.push(Some("leaf"));
      assert_eq!(got_ids, expected);
   }

   #[test]
   fn div_and_hover_font_family_drop_existing_arc_and_write_new_value() {
      const FONT_OFF: usize = 0x60;
      let _alloc = test_hooks::Guard::install();
      let offs = test_style_offsets();
      let syms = test_syms(offs);
      let mut tpl = vec![0u8; 0x280];
      tpl[FONT_OFF] = 0xFF;
      TEST_STYLE_TEMPLATE.with_borrow_mut(|slot| *slot = Some(tpl));

      let sheet = parse_theme_sheet(
         r#"
            #sidebar-nav { font-family: "DM Mono"; }
            #sidebar-nav:hover { font-family: "JetBrains Mono"; }
         "#,
         "font.theme.css",
         None,
         &Default::default(),
      );
      let mut base_style = vec![0u8; 0x280];
      let old_arc =
         super::super::owned_shared_string("Original Very Long Font Family Name").unwrap();
      assert_eq!(old_arc.tag(), crate::gpui::SharedString::ARC);
      // SAFETY: `base_style` has room at `FONT_OFF..FONT_OFF + 24`.
      unsafe {
         base_style
            .as_mut_ptr()
            .add(FONT_OFF)
            .cast::<crate::gpui::SharedString>()
            .write_unaligned(old_arc);
      }
      let mut inter = vec![0u8; 0x100];
      // SAFETY: `inter` stores `base_style` at `style_off`.
      unsafe {
         inter
            .as_mut_ptr()
            .add(syms.style_off)
            .cast::<*mut u8>()
            .write_unaligned(base_style.as_mut_ptr());
      }
      let path = [PathNode {
         id:          Some("sidebar-nav"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      }];
      let mut div = vec![0u8; 0x100];
      // SAFETY: fake `div`/`inter`/`base_style` stay live for the call.
      unsafe {
         apply_for_div_with(
            &sheet.for_mode(ThemeMode::Dark).elements,
            &syms,
            div.as_mut_ptr(),
            inter.as_mut_ptr(),
            &path,
            None,
            Some(FONT_OFF),
            |_| None,
         );
      }
      assert_eq!(base_style[FONT_OFF], 7);
      assert_eq!(&base_style[FONT_OFF + 1..FONT_OFF + 8], b"DM Mono");

      // SAFETY: reading hover box written by `apply_hover_style`.
      let hover_ptr = unsafe {
         inter
            .as_ptr()
            .add(syms.hover_style_off.unwrap())
            .cast::<*mut u8>()
            .read_unaligned()
      };
      assert!(!hover_ptr.is_null());
      // SAFETY: `hover_ptr` is valid for `0x280` bytes.
      unsafe {
         assert_eq!(*hover_ptr.add(FONT_OFF), 14);
         let slice = std::slice::from_raw_parts(hover_ptr.add(FONT_OFF + 1), 14);
         assert_eq!(slice, b"JetBrains Mono");
         super::super::dealloc_raw(hover_ptr, 0x280, 8);
      }
      // `old_arc` + `hover_ptr` both allocated and freed cleanly.
      assert_eq!(_alloc.stats(), (2, 2, 0, 0));
      TEST_STYLE_TEMPLATE.with_borrow_mut(|slot| *slot = None);
   }

   #[test]
   fn a_snowman_gets_the_key_of_the_snow_on_the_other_side() {
      let with = |effect: Option<PseudoEffect>, picks: usize| {
         Some(ElementStyle {
            effect,
            content_image_path: Some("/b.png".to_owned()),
            content_pick_paths: vec!["/a.png".to_owned(); picks],
            ..ElementStyle::default()
         })
      };
      let (snow, man) = (Some(PseudoEffect::Snow), Some(PseudoEffect::Snowman));
      let keys = |before: Option<ElementStyle>, after: Option<ElementStyle>| {
         let matched = MatchedDivStyles {
            before,
            after,
            ..MatchedDivStyles::default()
         };
         [true, false].map(|is_before| {
            pseudo_keys(&matched, is_before, &|is_before| {
               Some(if is_before { 1 } else { 2 })
            })
         })
      };
      assert_eq!(keys(with(snow, 0), with(man, 0)), [[Some(1), None], [
         Some(2),
         Some(1)
      ]]);
      assert_eq!(keys(with(man, 0), with(snow, 0)), [[Some(1), Some(2)], [
         Some(2),
         None
      ]]);
      // Nobody stands on the snow, or there is none.
      assert_eq!(keys(with(snow, 0), with(None, 1)), [[Some(1), None], [
         Some(2),
         None
      ]]);
      assert_eq!(keys(with(None, 0), with(man, 0)), [[None, None], [
         Some(2),
         None
      ]]);
      assert_eq!(keys(None, with(man, 0)), [[None, None], [Some(2), None]]);
      // It cannot be seen, or its picture is missing.
      let hidden = with(snow, 0).map(|style| {
         ElementStyle {
            display_none: true,
            ..style
         }
      });
      let missing = with(snow, 0).map(|style| {
         ElementStyle {
            content_image_path: None,
            ..style
         }
      });
      for snow in [hidden, missing] {
         assert_eq!(keys(snow, with(man, 0))[1], [Some(2), None]);
      }
   }

   #[test]
   fn instance_path_hash_distinguishes_same_name_guilds_by_number() {
      let offs = test_style_offsets();
      let syms = test_syms(offs);
      let ctx_for = |num: Option<u64>| {
         DivRuleCtx {
            frames:             &[],
            own_id:             Some("guild"),
            own_elem_id:        Some(raw::ElementId {
               name:   "guild",
               number: num,
            }),
            own_path:           None,
            live_stack:         None,
            outer_depth:        None,
            own_ordinal:        1,
            parent_child_count: 1,
            parent_text_color:  None,
         }
      };
      let k1 = unsafe { hash_instance_path(&ctx_for(Some(1001)), &syms, false) };
      let k2 = unsafe { hash_instance_path(&ctx_for(Some(1002)), &syms, false) };
      let k1_again = unsafe { hash_instance_path(&ctx_for(Some(1001)), &syms, false) };
      let k1_before = unsafe { hash_instance_path(&ctx_for(Some(1001)), &syms, true) };
      assert!(k1.is_some());
      assert_eq!(k1, k1_again);
      assert_ne!(k1, k2, "different guild numbers must have distinct keys");
      assert_ne!(k1, k1_before, "::before and ::after must not collide");

      let empty_ctx = DivRuleCtx {
         frames:             &[],
         own_id:             None,
         own_elem_id:        None,
         own_path:           None,
         live_stack:         None,
         outer_depth:        None,
         own_ordinal:        1,
         parent_child_count: 1,
         parent_text_color:  None,
      };
      assert_eq!(
         unsafe { hash_instance_path(&empty_ctx, &syms, false) },
         None
      );
   }
}
