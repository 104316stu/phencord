//! GPUI HSLA constants, layout enum constants, and safe `StyleMut` wrapper
//! around unaligned `StyleRefinement` field writes.

use std::marker::PhantomData;

use phencord_sigscan::StyleOffsets;
use phencord_themes::{
   CornerRadii,
   EdgeLengths,
   ElementStyle,
   LengthVal,
};

use super::raw_div::SharedString;
use crate::theme_hook::Hsla;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum BtnVariant {
   Primary         = 0,
   Secondary       = 1,
   CriticalPrimary = 2,
   #[allow(dead_code)]
   Active          = 4,
   IconOnly        = 8,
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum BtnSize {
   #[allow(dead_code)]
   Xs = 0,
   Sm = 1,
   Md = 2,
}

// ---------------------------------------------------------------------------
// GPUI HSLA Palette (live Discord ManaTheme + accent constants)
// ---------------------------------------------------------------------------

pub(super) const AMBER_BTN_BG: Hsla = [0.108, 0.88, 0.69, 1.0];
pub(super) const AMBER_BTN_TEXT: Hsla = [0.0, 0.0, 0.08, 1.0];
pub(super) const FOCUS_RING_BLUE: Hsla = [0.653, 0.86, 0.65, 1.0];
pub(super) const SELECT_HIGHLIGHT_BG: Hsla = [0.653, 0.86, 0.58, 0.28];

pub(super) const NOTICE_BG: Hsla = [0.653, 0.86, 0.58, 0.12];
pub(super) const NOTICE_BORDER: Hsla = [0.653, 0.86, 0.65, 0.45];
pub(super) const TAB_ACTIVE_LINE: Hsla = [0.653, 0.86, 0.65, 1.0];

pub(super) const ALIGN_CENTER: u8 = 4;
pub(super) const DISPLAY_FLEX: u8 = 1;
pub(super) const FLEX_DIR_ROW: u8 = 0;
pub(super) const ALIGN_END: u8 = 3;
pub(super) const JUSTIFY_END: u8 = 3;
pub(super) const JUSTIFY_CENTER: u8 = 4;
pub(super) const JUSTIFY_SPACE_BETWEEN: u8 = 6;
pub(super) const ICON_SIZE_CUSTOM_TAG: u32 = 6;
pub(super) const CARD_ICON_PX: f32 = 27.0;
pub(super) const FLEX_WRAP: u8 = 1;
pub(super) const POSITION_RELATIVE: u8 = 0;
pub(super) const POSITION_ABSOLUTE: u8 = 1;
pub(super) const OVERFLOW_HIDDEN: u8 = 2;
pub(super) const OVERFLOW_SCROLL: u8 = 3;
pub(super) const CURSOR_IBEAM: u8 = 1;
pub(super) const CURSOR_POINTER: u8 = 5;

// Packed 0xRRGGBBAA `(rest, hover)` foreground color pairs for native
// `Mana::IconButton`. Verified in `Button::render`: `+0x38` sets
// rest/hover/active fg, `+0x40` overrides hover fg.
pub(super) const FG_FAV_INACTIVE: (u32, u32) = (0xDCDDDEFF, 0xFEE75CFF);
pub(super) const FG_FAV_ACTIVE: (u32, u32) = (0xF0B232FF, 0xFEE75CFF);
pub(super) const FG_MODAL_PILL: (u32, u32) = (0xE3E5E8FF, 0xFFFFFFFF);
pub(super) const BG_PILL_NEUTRAL: [u32; 3] = [0x09090BFF, 0x1E1F24FF, 0x2B2D34FF];
pub(super) const BG_PILL_FAV: [u32; 3] = [0x09090BFF, 0x242014FF, 0x332B16FF];
pub(super) const BG_QUICK_ACTION: [u32; 3] = [0x1A1B1EFF, 0x24262BFF, 0x2D2F36FF];

/// Of an icon to click, and with the mouse over it.
pub(super) fn fg_icon() -> (u32, u32) {
   let pal = crate::theme_hook::live_palette();
   let packed = |color, or| crate::theme_hook::hsla_to_rgba_u32(color).unwrap_or(or);
   (
      packed(pal.icon, 0xC5C6_CAFF),
      packed(pal.icon_hover, 0xFFFF_FFFF),
   )
}

#[inline]
pub(crate) const fn gpui_px(px: f32) -> u64 {
   (px.to_bits() as u64) << 32
}

#[inline]
pub(crate) const fn gpui_rem(rems: f32) -> u64 {
   ((rems.to_bits() as u64) << 32) | 1
}

#[inline]
pub(crate) const fn gpui_frac(frac: f32) -> u64 {
   ((frac.to_bits() as u64) << 32) | 2
}

#[inline]
pub(crate) const fn encode_length(val: LengthVal) -> u64 {
   match val {
      LengthVal::DevicePx(px) => gpui_px(px),
      LengthVal::Rem(r) => gpui_rem(r),
      LengthVal::Fraction(f) => gpui_frac(f),
   }
}

/// Scoped safe writer over a live GPUI `StyleRefinement` buffer.
/// All unaligned raw-offset writes stay encapsulated inside this module.
pub(crate) struct StyleMut<'a> {
   base:            *mut u8,
   st:              StyleOffsets,
   style_limit:     usize,
   font_family_off: Option<usize>,
   _marker:         PhantomData<&'a mut u8>,
}

impl<'a> StyleMut<'a> {
   /// # Safety
   /// `base` must point to a valid, uniquely borrowed `StyleRefinement`
   /// matching `st` for `'a`.
   #[inline]
   pub(crate) unsafe fn new(base: *mut u8, st: StyleOffsets) -> Self {
      Self {
         base,
         st,
         style_limit: st.bytes,
         font_family_off: None,
         _marker: PhantomData,
      }
   }

   /// Clamps the valid byte span of this `StyleRefinement` buffer (for example
   /// when `style_alloc_size < st.bytes`) and clears `font_family_off` if it no
   /// longer fits.
   #[inline]
   pub(crate) fn set_style_limit(&mut self, limit: usize) {
      self.style_limit = limit.min(self.st.bytes);
      self.font_family_off = self.font_family_off.filter(|&off| {
         off.checked_add(std::mem::size_of::<SharedString>())
            .is_some_and(|end| end <= self.style_limit)
      });
   }

   /// Sets the `Option<SharedString>` `font_family` offset when the 24-byte
   /// slot fits within `self.style_limit`.
   #[inline]
   pub(crate) fn set_font_family_off(&mut self, off: Option<usize>) {
      self.font_family_off = off.filter(|&o| {
         o.checked_add(std::mem::size_of::<SharedString>())
            .is_some_and(|end| end <= self.style_limit)
      });
   }

   /// Writes `Option<SharedString>::Some(family)` at `self.font_family_off`
   /// using an inline (`<= 23` B) or interned static (`0x18`) `SharedString`.
   /// Safely skips overwriting an existing `SharedString::ARC` (`0x19`) or
   /// unknown tag so callers outside `ui_tap` never leak or drop an `Arc<str>`
   /// across an unverified ABI boundary.
   #[inline]
   fn font_family(&mut self, family: &str) {
      const SHARED_STRING_NONE: u8 = 0xFF;
      const _: () = assert!(std::mem::size_of::<SharedString>() == 24);
      if family.is_empty() {
         return;
      }
      let Some(off) = self.font_family_off else {
         return;
      };
      if !off
         .checked_add(std::mem::size_of::<SharedString>())
         .is_some_and(|end| end <= self.style_limit)
      {
         return;
      }
      // SAFETY: `self.base` is a valid `StyleRefinement` of at least
      // `self.style_limit` bytes and `off..off + 24` was just bounds-checked.
      // Only `None` (`0xFF`), inline (`<= 0x17`), or static (`0x18`) slots are
      // overwritten (`ui_tap::theme_rules` releases any existing `ARC` `0x19`
      // via `ui_tap::alloc::drop_shared_string` first). `from_interned` yields
      // inline/static tags that never invoke Discord's allocator on drop.
      unsafe {
         let dst = self.base.add(off);
         let old_tag = *dst;
         if old_tag != SHARED_STRING_NONE && old_tag > SharedString::STATIC {
            return;
         }
         dst.cast::<SharedString>()
            .write_unaligned(SharedString::from_interned(family));
      }
   }

   #[inline]
   fn write_opt_f32(&mut self, off: usize, val: f32) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching `self.st`
      // offsets.
      unsafe {
         self.base.add(off).cast::<u32>().write_unaligned(1);
         self.base.add(off + 4).cast::<f32>().write_unaligned(val);
      }
   }

   #[inline]
   fn write_opt_hsla(&mut self, off: usize, hsla: Hsla) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching `self.st`
      // offsets.
      unsafe {
         self.base.add(off).cast::<u32>().write_unaligned(1);
         self.base.add(off + 4).cast::<Hsla>().write_unaligned(hsla);
      }
   }

   #[inline]
   fn write_edges_px(&mut self, off: usize, top: f32, right: f32, bottom: f32, left: f32) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching `self.st`
      // offsets.
      unsafe {
         let p = self.base.add(off).cast::<u64>();
         p.add(0).write_unaligned(gpui_px(top));
         p.add(1).write_unaligned(gpui_px(right));
         p.add(2).write_unaligned(gpui_px(bottom));
         p.add(3).write_unaligned(gpui_px(left));
      }
   }

   #[inline]
   fn write_size_pair(&mut self, off: usize, w: u64, h: u64) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching `self.st`
      // offsets.
      unsafe {
         let p = self.base.add(off).cast::<u64>();
         p.add(0).write_unaligned(w);
         p.add(1).write_unaligned(h);
      }
   }

   #[inline]
   pub(super) fn gap(&mut self, x_px: f32, y_px: f32) {
      self.write_size_pair(self.st.gap, gpui_px(x_px), gpui_px(y_px));
   }

   #[inline]
   pub(super) fn margin(&mut self, top: f32, right: f32, bottom: f32, left: f32) {
      self.write_edges_px(self.st.margin, top, right, bottom, left);
   }

   #[inline]
   pub(super) fn padding(&mut self, top: f32, right: f32, bottom: f32, left: f32) {
      self.write_edges_px(self.st.padding, top, right, bottom, left);
   }

   #[inline]
   pub(super) fn border_widths(&mut self, top: f32, right: f32, bottom: f32, left: f32) {
      self.write_edges_px(self.st.border_widths, top, right, bottom, left);
   }

   #[inline]
   pub(super) fn corner_radii(&mut self, tl: f32, tr: f32, br: f32, bl: f32) {
      self.write_edges_px(self.st.corner_radii, tl, tr, br, bl);
   }

   #[inline]
   pub(super) fn inset(&mut self, top: f32, right: f32, bottom: f32, left: f32) {
      self.write_edges_px(self.st.inset, top, right, bottom, left);
   }

   #[inline]
   pub(super) fn width(&mut self, len: u64) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.size`.
      unsafe {
         self
            .base
            .add(self.st.size)
            .cast::<u64>()
            .write_unaligned(len);
      }
   }

   #[inline]
   pub(super) fn size(&mut self, w: u64, h: u64) {
      self.write_size_pair(self.st.size, w, h);
   }

   #[inline]
   pub(super) fn max_size(&mut self, w: u64, h: u64) {
      self.write_size_pair(self.st.max_size, w, h);
   }

   #[inline]
   pub(super) fn min_width(&mut self, len: u64) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.min_size`.
      unsafe {
         self
            .base
            .add(self.st.min_size)
            .cast::<u64>()
            .write_unaligned(len);
      }
   }

   #[inline]
   pub(super) fn min_height(&mut self, len: u64) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.min_size + 8`.
      unsafe {
         self
            .base
            .add(self.st.min_size + 8)
            .cast::<u64>()
            .write_unaligned(len);
      }
   }

   #[inline]
   pub(super) fn bg(&mut self, hsla: Hsla) {
      // SAFETY: `Option<Fill>` (`0x48` bytes): `[+0] = 0 (Solid)`, `[+4] = 0
      // (Some)`, `[+8..+24] = Hsla`.
      unsafe {
         let dst = self.base.add(self.st.background);
         std::ptr::write_bytes(dst, 0, 0x48);
         dst.add(8).cast::<Hsla>().write_unaligned(hsla);
      }
   }

   #[inline]
   pub(super) fn border_color(&mut self, hsla: Hsla) {
      self.write_opt_hsla(self.st.border_color, hsla);
   }

   #[inline]
   pub(super) fn text_color(&mut self, hsla: Hsla) {
      self.write_opt_hsla(self.st.text_color, hsla);
   }

   #[inline]
   pub(super) fn opacity(&mut self, val: f32) {
      self.write_opt_f32(self.st.opacity, val);
   }

   #[inline]
   pub(super) fn flex_grow(&mut self, val: f32) {
      self.write_opt_f32(self.st.flex_grow, val);
   }

   #[inline]
   pub(super) fn flex_shrink(&mut self, val: f32) {
      self.write_opt_f32(self.st.flex_shrink, val);
   }

   #[inline]
   pub(super) fn font_weight(&mut self, val: f32) {
      self.write_opt_f32(self.st.font_weight, val);
   }

   #[inline]
   pub(super) fn font_size(&mut self, px: f32) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.font_size`.
      unsafe {
         self
            .base
            .add(self.st.font_size)
            .cast::<u64>()
            .write_unaligned(gpui_px(px));
      }
   }

   #[inline]
   pub(super) fn line_height(&mut self, px: f32) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.line_height`.
      unsafe {
         self
            .base
            .add(self.st.line_height)
            .cast::<u64>()
            .write_unaligned(gpui_px(px));
      }
   }

   #[inline]
   pub(super) fn position(&mut self, pos: u8) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.position`.
      unsafe {
         *self.base.add(self.st.position) = pos;
      }
   }

   #[inline]
   pub(super) fn overflow(&mut self, x: u8, y: u8) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.overflow`.
      unsafe {
         *self.base.add(self.st.overflow) = x;
         *self.base.add(self.st.overflow + 1) = y;
      }
   }

   #[inline]
   pub(super) fn display(&mut self, disp: u8) {
      if let Some(off) = self.st.display {
         if off < self.style_limit {
            // SAFETY: `self.base + off` is `Option<Display>` within
            // `self.style_limit`.
            unsafe { *self.base.add(off) = disp };
         }
      }
   }

   #[inline]
   pub(super) fn flex_direction(&mut self, dir: u8) {
      if let Some(off) = self.st.flex_direction {
         if off < self.style_limit {
            // SAFETY: `self.base + off` is `Option<FlexDirection>` within
            // `self.style_limit`.
            unsafe { *self.base.add(off) = dir };
         }
      }
   }

   #[inline]
   pub(super) fn align_items(&mut self, align: u8) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.align_items`.
      unsafe {
         *self.base.add(self.st.align_items) = align;
      }
   }

   #[inline]
   pub(super) fn justify_content(&mut self, justify: u8) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.justify_content`.
      unsafe {
         *self.base.add(self.st.justify_content) = justify;
      }
   }

   #[inline]
   pub(super) fn flex_wrap(&mut self, wrap: u8) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.flex_wrap`.
      unsafe {
         *self.base.add(self.st.flex_wrap) = wrap;
      }
   }

   #[inline]
   pub(super) fn cursor(&mut self, cursor: u8) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.mouse_cursor`.
      unsafe {
         *self.base.add(self.st.mouse_cursor) = cursor;
      }
   }

   #[inline]
   fn write_u64(&mut self, off: usize, val: u64) {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching `self.st`.
      unsafe {
         self.base.add(off).cast::<u64>().write_unaligned(val);
      }
   }

   #[inline]
   fn write_edge_lengths(&mut self, off: usize, edges: &EdgeLengths) {
      if let Some(v) = edges.top {
         self.write_u64(off, encode_length(v));
      }
      if let Some(v) = edges.right {
         self.write_u64(off + 8, encode_length(v));
      }
      if let Some(v) = edges.bottom {
         self.write_u64(off + 16, encode_length(v));
      }
      if let Some(v) = edges.left {
         self.write_u64(off + 24, encode_length(v));
      }
   }

   #[inline]
   fn write_corner_radii(&mut self, radii: &CornerRadii) {
      let off = self.st.corner_radii;
      if let Some(v) = radii.top_left {
         self.write_u64(off, encode_length(v));
      }
      if let Some(v) = radii.top_right {
         self.write_u64(off + 8, encode_length(v));
      }
      if let Some(v) = radii.bottom_right {
         self.write_u64(off + 16, encode_length(v));
      }
      if let Some(v) = radii.bottom_left {
         self.write_u64(off + 24, encode_length(v));
      }
   }

   /// Reads the alpha of an existing solid background fill (`Option<Fill>` tag
   /// `0` at `+4`, `Hsla` at `+8`), or `None` when unset / transparent /
   /// non-solid.
   #[inline]
   fn read_solid_bg_alpha(&self) -> Option<f32> {
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.background`.
      let tag = unsafe {
         self
            .base
            .add(self.st.background + 4)
            .cast::<u32>()
            .read_unaligned()
      };
      if tag != 0 {
         return None;
      }
      // SAFETY: `self.base` is a valid `StyleRefinement` matching
      // `self.st.background`, and `tag == 0` indicates a solid `Hsla` payload
      // at `+8`.
      let hsla = unsafe {
         self
            .base
            .add(self.st.background + 8)
            .cast::<Hsla>()
            .read_unaligned()
      };
      (hsla[3].is_finite() && hsla[3] > 0.0).then_some(hsla[3])
   }

   /// Applies a compiled Sunbird [`ElementStyle`] directly onto this GPUI
   /// `StyleRefinement`, modifying only specified fields and edges.
   pub(crate) fn apply_element_style(&mut self, style: &ElementStyle) {
      let orig_solid_alpha = style
         .background_tint
         .and_then(|_| self.read_solid_bg_alpha());

      if let Some(bg) = style.background {
         self.bg(bg.to_hsla_f32());
      }
      if let (Some(tint), Some(orig_a)) = (style.background_tint, orig_solid_alpha) {
         let mut hsla = tint.to_hsla_f32();
         hsla[3] = (orig_a * hsla[3]).clamp(0.0, 1.0);
         self.bg(hsla);
      }
      if let Some(c) = style.color {
         self.text_color(c.to_hsla_f32());
      }
      if let Some(bc) = style.border_color {
         self.border_color(bc.to_hsla_f32());
      }
      if !style.border_widths.is_empty() {
         self.write_edge_lengths(self.st.border_widths, &style.border_widths);
      }
      if !style.corner_radii.is_empty() {
         self.write_corner_radii(&style.corner_radii);
      }
      if !style.padding.is_empty() {
         self.write_edge_lengths(self.st.padding, &style.padding);
      }
      if !style.margin.is_empty() {
         self.write_edge_lengths(self.st.margin, &style.margin);
      }
      if !style.inset.is_empty() {
         self.write_edge_lengths(self.st.inset, &style.inset);
      }
      if let Some(w) = style.width {
         self.write_u64(self.st.size, encode_length(w));
      }
      if let Some(h) = style.height {
         self.write_u64(self.st.size + 8, encode_length(h));
      }
      if let Some(w) = style.min_width {
         self.write_u64(self.st.min_size, encode_length(w));
      }
      if let Some(h) = style.min_height {
         self.write_u64(self.st.min_size + 8, encode_length(h));
      }
      if let Some(w) = style.max_width {
         self.write_u64(self.st.max_size, encode_length(w));
      }
      if let Some(h) = style.max_height {
         self.write_u64(self.st.max_size + 8, encode_length(h));
      }
      // `Size<DefiniteLength>`: `width` (+0) is column-gap, `height` (+8) is
      // row-gap.
      if let Some(col) = style.column_gap {
         self.write_u64(self.st.gap, encode_length(col));
      }
      if let Some(row) = style.row_gap {
         self.write_u64(self.st.gap + 8, encode_length(row));
      }
      if let Some(pos) = style.position {
         self.position(pos as u8);
      }
      if style.display_none {
         if let Some(off) = self.st.display {
            // SAFETY: `self.base + off` is `Option<Display>` (`3 =
            // Display::None`).
            unsafe { *self.base.add(off) = 3 };
         }
      }
      if let Some(dir) = style.flex_direction {
         if let Some(off) = self.st.flex_direction {
            // SAFETY: `self.base + off` is `Option<FlexDirection>`.
            unsafe { *self.base.add(off) = dir as u8 };
         }
      }
      if let Some(align) = style.align_items {
         self.align_items(align as u8);
      }
      if let Some(align) = style.align_self {
         if let Some(off) = self.st.align_self {
            // SAFETY: `self.base + off` is `Option<AlignSelf>`.
            unsafe { *self.base.add(off) = align as u8 };
         }
      }
      if let Some(justify) = style.justify_content {
         self.justify_content(justify as u8);
      }
      if let Some(wrap) = style.flex_wrap {
         self.flex_wrap(wrap as u8);
      }
      if let Some(grow) = style.flex_grow {
         self.flex_grow(grow);
      }
      if let Some(shrink) = style.flex_shrink {
         self.flex_shrink(shrink);
      }
      if let Some(op) = style.opacity {
         if op.is_finite() {
            self.opacity(op.clamp(0.0, 1.0));
         }
      }
      if let Some(ox) = style.overflow_x {
         // SAFETY: `self.base + overflow` is `Point<Option<Overflow>>` (`x` at
         // +0).
         unsafe { *self.base.add(self.st.overflow) = ox as u8 };
      }
      if let Some(oy) = style.overflow_y {
         // SAFETY: `self.base + overflow + 1` is `y`.
         unsafe { *self.base.add(self.st.overflow + 1) = oy as u8 };
      }
      if let Some(sz) = style.font_size {
         self.write_u64(self.st.font_size, encode_length(sz));
      }
      if let Some(w) = style.font_weight {
         self.font_weight(w);
      }
      if let Some(lh) = style.line_height {
         self.write_u64(self.st.line_height, encode_length(lh));
      }
      if let Some(ref fam) = style.font_family {
         self.font_family(fam);
      }
   }
}

#[cfg(test)]
mod tests {
   use phencord_sigscan::StyleOffsets;
   use phencord_themes::ElementStyle;

   use super::*;

   fn mock_offsets() -> StyleOffsets {
      StyleOffsets {
         bytes:           0x100,
         font_weight:     0x08,
         font_size:       0x10,
         line_height:     0x18,
         text_color:      0x20,
         flex_grow:       0x38,
         flex_shrink:     0x40,
         opacity:         0x48,
         border_widths:   0x80,
         corner_radii:    0xA0,
         background:      0xB0,
         padding:         0xC0,
         gap:             0xC0,
         size:            0xC0,
         min_size:        0xC0,
         max_size:        0xC0,
         margin:          0xC0,
         inset:           0xC0,
         border_color:    0xC0,
         overflow:        0xF0,
         position:        0xF4,
         flex_wrap:       0xF5,
         align_items:     0xF6,
         justify_content: 0xF7,
         mouse_cursor:    0xF8,
         display:         None,
         flex_direction:  None,
         align_self:      None,
      }
   }

   #[test]
   fn font_family_writes_inline_and_static_without_touching_neighbors() {
      const FONT_OFF: usize = 0x60;
      let mut buf = [0xAAu8; 0x100];
      buf[FONT_OFF] = 0xFF; // Option<SharedString>::None niche

      // Inline family (`<= 23` B).
      // SAFETY: `buf` is a 0x100-byte mock `StyleRefinement` with space at
      // `FONT_OFF..FONT_OFF + 24`.
      unsafe {
         let mut sm = StyleMut::new(buf.as_mut_ptr(), mock_offsets());
         sm.set_font_family_off(Some(FONT_OFF));
         sm.font_family("DM Mono");
      }
      assert!(buf[..FONT_OFF].iter().all(|&b| b == 0xAA));
      assert!(buf[FONT_OFF + 24..].iter().all(|&b| b == 0xAA));
      assert_eq!(buf[FONT_OFF], 7);
      assert_eq!(&buf[FONT_OFF + 1..FONT_OFF + 8], b"DM Mono");
      assert!(buf[FONT_OFF + 8..FONT_OFF + 24].iter().all(|&b| b == 0));

      // Static family (`> 23` B) wired via `apply_element_style`.
      let long_family = "Source Code Pro Extra Bold Italic";
      assert!(long_family.len() > SharedString::MAX_INLINE);
      buf = [0xBBu8; 0x100];
      buf[FONT_OFF] = 0xFF;
      let style = ElementStyle {
         font_family: Some(long_family.to_owned()),
         ..ElementStyle::default()
      };

      // Without `font_family_off`, `apply_element_style` leaves the niche
      // alone. SAFETY: `buf` stays valid for `StyleMut`.
      unsafe {
         let mut sm = StyleMut::new(buf.as_mut_ptr(), mock_offsets());
         sm.apply_element_style(&style);
      }
      assert_eq!(buf[FONT_OFF], 0xFF);

      // With `font_family_off = Some(0x60)`, `apply_element_style` writes
      // `SharedString::Static`.
      // SAFETY: `buf` stays valid for `StyleMut`.
      unsafe {
         let mut sm = StyleMut::new(buf.as_mut_ptr(), mock_offsets());
         sm.set_font_family_off(Some(FONT_OFF));
         sm.apply_element_style(&style);
      }
      assert!(buf[..FONT_OFF].iter().all(|&b| b == 0xBB));
      assert!(buf[FONT_OFF + 24..].iter().all(|&b| b == 0xBB));
      assert_eq!(buf[FONT_OFF], SharedString::STATIC);
      let ptr =
         usize::from_ne_bytes(buf[FONT_OFF + 8..FONT_OFF + 16].try_into().unwrap()) as *const u8;
      let len = usize::from_ne_bytes(buf[FONT_OFF + 16..FONT_OFF + 24].try_into().unwrap());
      assert_eq!(len, long_family.len());
      // SAFETY: `SharedString::Static` points to the interned `'static str`.
      let got = unsafe { std::str::from_utf8(std::slice::from_raw_parts(ptr, len)) };
      assert_eq!(got, Ok(long_family));
   }

   #[test]
   fn font_family_bounds_checks_offset_and_skips_arc_slot() {
      const FONT_OFF: usize = 0x60;
      let mut buf = [0xCCu8; 0x100];
      buf[FONT_OFF] = SharedString::ARC;
      buf[0xF0] = 0xFF;

      // Out-of-bounds offset and lowered `style_limit` must leave `buf`
      // unchanged. SAFETY: `buf` is 0x100 bytes matching `mock_offsets()`.
      unsafe {
         let mut sm = StyleMut::new(buf.as_mut_ptr(), mock_offsets());
         sm.set_font_family_off(Some(0xF0));
         sm.font_family("DM Mono");
         sm.set_font_family_off(Some(usize::MAX));
         sm.font_family("DM Mono");
         sm.set_font_family_off(Some(FONT_OFF));
         sm.set_style_limit(FONT_OFF + 23);
         sm.font_family("DM Mono");
      }
      assert_eq!(buf[0xF0], 0xFF);
      assert_eq!(buf[FONT_OFF], SharedString::ARC);

      // Existing `SharedString::ARC` tag must not be overwritten directly.
      // SAFETY: `buf` is 0x100 bytes matching `mock_offsets()`.
      unsafe {
         let mut sm = StyleMut::new(buf.as_mut_ptr(), mock_offsets());
         sm.set_font_family_off(Some(FONT_OFF));
         sm.font_family("DM Mono");
      }
      assert_eq!(buf[FONT_OFF], SharedString::ARC);
      assert!(buf[FONT_OFF + 1..FONT_OFF + 24].iter().all(|&b| b == 0xCC));
   }

   #[test]
   fn opacity_ignores_non_finite_and_clamps_range() {
      let offs = mock_offsets();
      for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
         let mut buf = [0u8; 0x100];
         let style = ElementStyle {
            opacity: Some(bad),
            ..ElementStyle::default()
         };
         // SAFETY: `buf` is 0x100 bytes matching `offs`.
         unsafe {
            let mut sm = StyleMut::new(buf.as_mut_ptr(), offs);
            sm.apply_element_style(&style);
         }
         assert_eq!(
            u32::from_ne_bytes(buf[offs.opacity..offs.opacity + 4].try_into().unwrap()),
            0
         );
      }

      for (raw, expected) in [(-0.5_f32, 0.0_f32), (1.7_f32, 1.0_f32), (0.4_f32, 0.4_f32)] {
         let mut buf = [0u8; 0x100];
         let style = ElementStyle {
            opacity: Some(raw),
            ..ElementStyle::default()
         };
         // SAFETY: `buf` is 0x100 bytes matching `offs`.
         unsafe {
            let mut sm = StyleMut::new(buf.as_mut_ptr(), offs);
            sm.apply_element_style(&style);
         }
         assert_eq!(
            u32::from_ne_bytes(buf[offs.opacity..offs.opacity + 4].try_into().unwrap()),
            1
         );
         let val = f32::from_ne_bytes(buf[offs.opacity + 4..offs.opacity + 8].try_into().unwrap());
         assert_eq!(val, expected);
      }
   }

   #[test]
   fn display_and_flex_direction_respect_offsets_and_limit() {
      let mut offs = mock_offsets();
      offs.display = Some(0xF9);
      offs.flex_direction = Some(0xFA);
      let mut buf = [0xAAu8; 0x100];
      // SAFETY: `buf` is 0x100 bytes matching `offs`.
      unsafe {
         let mut sm = StyleMut::new(buf.as_mut_ptr(), offs);
         sm.display(DISPLAY_FLEX);
         sm.flex_direction(FLEX_DIR_ROW);
         sm.align_items(ALIGN_CENTER);
         sm.gap(4.0, 4.0);
      }
      assert_eq!(buf[0xF9], DISPLAY_FLEX);
      assert_eq!(buf[0xFA], FLEX_DIR_ROW);
      assert_eq!(buf[offs.align_items], ALIGN_CENTER);
      assert_eq!(
         u64::from_ne_bytes(buf[offs.gap..offs.gap + 8].try_into().unwrap()),
         gpui_px(4.0)
      );

      let mut bounded = [0xBBu8; 0x100];
      // SAFETY: `bounded` is 0x100 bytes matching `offs`, clamped below 0xF9.
      unsafe {
         let mut sm = StyleMut::new(bounded.as_mut_ptr(), offs);
         sm.set_style_limit(0xF9);
         sm.display(DISPLAY_FLEX);
         sm.flex_direction(FLEX_DIR_ROW);
      }
      assert_eq!(bounded[0xF9], 0xBB);
      assert_eq!(bounded[0xFA], 0xBB);
   }
}
