#![forbid(unsafe_code)]
#![cfg_attr(
   not(all(target_os = "macos", target_arch = "aarch64")),
   allow(dead_code, unused_imports)
)]

//! Pure byte-buffer mutation helpers for `gpui::Style` (`0x278` B on
//! `2.0.101686`).
//!
//! Callers copy the live `gpui::Style` bytes onto the stack, call
//! [`apply_resolved_style`], pass the copy pointer as a read-only borrow to
//! `TaffyLayoutEngine::request_layout_inner`, and never drop the copy (heap
//! fields such as `text` and `box_shadow` remain owned by the caller).

use phencord_sigscan::ResolvedStyleOffsets;
use phencord_themes::{
   CornerRadii,
   EdgeLengths,
   ElementStyle,
   LengthVal,
};

/// `gpui::Display::None` discriminant in resolved `gpui::Style`.
pub(crate) const DISPLAY_NONE: u8 = 3;
/// `gpui::Fill::Solid` discriminant inside `Option<Fill>` (`0x48` B).
pub(crate) const FILL_SOLID_TAG: u32 = 0;

/// Offsets inside `Option<Fill>` (`0x48` B), matching `StyleRefinement` and
/// `ui_tap::raw::read_background` verbatim (`Style::refine` copies the `0x48` B
/// block unchanged from `StyleRefinement::background` to `Style::background`).
const FILL_SIZE: usize = 0x48;
const FILL_TAG_OFF: usize = 0x04;
const FILL_SOLID_HSLA_OFF: usize = 0x08;
const FILL_SOLID_ALPHA_OFF: usize = 0x14;

const LEN_PX_TAG: u32 = 0;
const LEN_REM_TAG: u32 = 1;
const LEN_FRAC_TAG: u32 = 2;

fn encode_length(val: LengthVal) -> Option<(u32, f32)> {
   match val {
      LengthVal::DevicePx(px) => px.is_finite().then_some((LEN_PX_TAG, px)),
      LengthVal::Rem(r) => r.is_finite().then_some((LEN_REM_TAG, r)),
      LengthVal::Fraction(f) => f.is_finite().then_some((LEN_FRAC_TAG, f)),
   }
}

fn encode_absolute_length(val: LengthVal) -> Option<(u32, f32)> {
   match val {
      LengthVal::DevicePx(px) => px.is_finite().then_some((LEN_PX_TAG, px)),
      LengthVal::Rem(r) => r.is_finite().then_some((LEN_REM_TAG, r)),
      LengthVal::Fraction(_) => None,
   }
}

fn write_len(buf: &mut [u8], off: usize, enc: (u32, f32)) {
   buf[off..off + 4].copy_from_slice(&enc.0.to_ne_bytes());
   buf[off + 4..off + 8].copy_from_slice(&enc.1.to_ne_bytes());
}

fn write_f32(buf: &mut [u8], off: usize, val: f32) {
   buf[off..off + 4].copy_from_slice(&val.to_ne_bytes());
}

fn write_hsla(buf: &mut [u8], off: usize, hsla: [f32; 4]) {
   for (i, comp) in hsla.into_iter().enumerate() {
      write_f32(buf, off + i * 4, comp);
   }
}

fn write_opt_f32(buf: &mut [u8], off: usize, val: f32) {
   buf[off..off + 4].copy_from_slice(&1u32.to_ne_bytes());
   write_f32(buf, off + 4, val);
}

fn write_opt_hsla(buf: &mut [u8], off: usize, hsla: [f32; 4]) {
   buf[off..off + 4].copy_from_slice(&1u32.to_ne_bytes());
   write_hsla(buf, off + 4, hsla);
}

fn read_solid_bg_alpha(buf: &[u8], bg_off: usize) -> Option<f32> {
   let tag_off = bg_off + FILL_TAG_OFF;
   let tag = u32::from_ne_bytes(buf[tag_off..tag_off + 4].try_into().ok()?);
   if tag != FILL_SOLID_TAG {
      return None;
   }
   let alpha_off = bg_off + FILL_SOLID_ALPHA_OFF;
   let alpha = f32::from_ne_bytes(buf[alpha_off..alpha_off + 4].try_into().ok()?);
   (alpha.is_finite() && alpha > 0.0).then_some(alpha)
}

fn write_solid_bg(buf: &mut [u8], bg_off: usize, hsla: [f32; 4]) {
   // `gpui::Fill` is POD (solid `Hsla` or inline gradient stops, no heap drop).
   buf[bg_off..bg_off + FILL_SIZE].fill(0);
   buf[bg_off + FILL_TAG_OFF..bg_off + FILL_TAG_OFF + 4]
      .copy_from_slice(&FILL_SOLID_TAG.to_ne_bytes());
   write_hsla(buf, bg_off + FILL_SOLID_HSLA_OFF, hsla);
}

fn apply_edges(
   buf: &mut [u8],
   base_off: usize,
   edges: &EdgeLengths,
   encode: fn(LengthVal) -> Option<(u32, f32)>,
) -> bool {
   let mut changed = false;
   let slots = [
      (0, edges.top),
      (8, edges.right),
      (16, edges.bottom),
      (24, edges.left),
   ];
   for (rel, val) in slots {
      if let Some(enc) = val.and_then(encode) {
         write_len(buf, base_off + rel, enc);
         changed = true;
      }
   }
   changed
}

fn apply_corners(buf: &mut [u8], base_off: usize, radii: &CornerRadii) -> bool {
   let mut changed = false;
   let slots = [
      (0, radii.top_left),
      (8, radii.top_right),
      (16, radii.bottom_right),
      (24, radii.bottom_left),
   ];
   for (rel, val) in slots {
      if let Some(enc) = val.and_then(encode_absolute_length) {
         write_len(buf, base_off + rel, enc);
         changed = true;
      }
   }
   changed
}

fn apply_size_pair(
   buf: &mut [u8],
   base_off: usize,
   first: Option<LengthVal>,
   second: Option<LengthVal>,
) -> bool {
   let mut changed = false;
   if let Some(enc) = first.and_then(encode_length) {
      write_len(buf, base_off, enc);
      changed = true;
   }
   if let Some(enc) = second.and_then(encode_length) {
      write_len(buf, base_off + 8, enc);
      changed = true;
   }
   changed
}

/// Applies matching fields from `style` onto a stack copy of `gpui::Style`.
///
/// Rejects truncated buffers via [`ResolvedStyleOffsets::fits_in`]. Overwrites
/// only POD / numeric / enum / solid-`Fill` slots and individual specified
/// edges/corners. Returns `true` if at least one field was modified.
pub(crate) fn apply_resolved_style(
   buf: &mut [u8],
   offs: &ResolvedStyleOffsets,
   style: &ElementStyle,
) -> bool {
   if !offs.fits_in(buf.len()) {
      return false;
   }
   let mut changed = false;

   if let Some(bg_off) = offs.background {
      let orig_solid_alpha = style
         .background_tint
         .and_then(|_| read_solid_bg_alpha(buf, bg_off));
      if let Some(bg) = style.background {
         write_solid_bg(buf, bg_off, bg.to_hsla_f32());
         changed = true;
      }
      if let (Some(tint), Some(orig_a)) = (style.background_tint, orig_solid_alpha) {
         let mut hsla = tint.to_hsla_f32();
         hsla[3] = (orig_a * hsla[3]).clamp(0.0, 1.0);
         write_solid_bg(buf, bg_off, hsla);
         changed = true;
      }
   }
   if let (Some(off), Some(bc)) = (offs.border_color, style.border_color) {
      write_opt_hsla(buf, off, bc.to_hsla_f32());
      changed = true;
   }
   if let Some(off) = offs.border_widths {
      changed |= apply_edges(buf, off, &style.border_widths, encode_absolute_length);
   }
   if let Some(off) = offs.corner_radii {
      changed |= apply_corners(buf, off, &style.corner_radii);
   }
   if let Some(off) = offs.padding {
      changed |= apply_edges(buf, off, &style.padding, encode_length);
   }
   if let Some(off) = offs.margin {
      changed |= apply_edges(buf, off, &style.margin, encode_length);
   }
   if let Some(off) = offs.inset {
      changed |= apply_edges(buf, off, &style.inset, encode_length);
   }
   if let Some(off) = offs.gap {
      // `Size<DefiniteLength>`: `width` (+0) is column-gap, `height` (+8) is
      // row-gap.
      changed |= apply_size_pair(buf, off, style.column_gap, style.row_gap);
   }
   if let Some(off) = offs.size {
      changed |= apply_size_pair(buf, off, style.width, style.height);
   }
   if let Some(off) = offs.min_size {
      changed |= apply_size_pair(buf, off, style.min_width, style.min_height);
   }
   if let Some(off) = offs.max_size {
      changed |= apply_size_pair(buf, off, style.max_width, style.max_height);
   }
   if let (Some(off), Some(op)) = (offs.opacity, style.opacity) {
      if op.is_finite() {
         write_opt_f32(buf, off, op.clamp(0.0, 1.0));
         changed = true;
      }
   }
   if let (Some(off), Some(grow)) = (offs.flex_grow, style.flex_grow) {
      if grow.is_finite() {
         write_f32(buf, off, grow);
         changed = true;
      }
   }
   if let (Some(off), Some(shrink)) = (offs.flex_shrink, style.flex_shrink) {
      if shrink.is_finite() {
         write_f32(buf, off, shrink);
         changed = true;
      }
   }
   if let (Some(off), Some(pos)) = (offs.position, style.position) {
      buf[off] = pos as u8;
      changed = true;
   }
   if style.display_none {
      if let Some(off) = offs.display {
         buf[off] = DISPLAY_NONE;
         changed = true;
      }
   }
   if let (Some(off), Some(dir)) = (offs.flex_direction, style.flex_direction) {
      buf[off] = dir as u8;
      changed = true;
   }
   if let (Some(off), Some(wrap)) = (offs.flex_wrap, style.flex_wrap) {
      buf[off] = wrap as u8;
      changed = true;
   }
   if let (Some(off), Some(align)) = (offs.align_items, style.align_items) {
      buf[off] = align as u8;
      changed = true;
   }
   if let (Some(off), Some(align)) = (offs.align_self, style.align_self) {
      buf[off] = align as u8;
      changed = true;
   }
   if let (Some(off), Some(justify)) = (offs.justify_content, style.justify_content) {
      buf[off] = justify as u8;
      changed = true;
   }
   if let Some(off) = offs.overflow {
      if let Some(ox) = style.overflow_x {
         buf[off] = ox as u8;
         changed = true;
      }
      if let Some(oy) = style.overflow_y {
         buf[off + 1] = oy as u8;
         changed = true;
      }
   }
   changed
}
