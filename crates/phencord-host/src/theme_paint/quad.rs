#![forbid(unsafe_code)]
#![cfg_attr(
   all(target_os = "macos", target_arch = "x86_64"),
   allow(dead_code, unused_imports)
)]

//! Pure layout and mutation helpers for `gpui::PaintQuad`, `Corners<Pixels>`,
//! `Edges<Pixels>`, `element_opacity`, and `rem_size`.

use phencord_sigscan::ThemePaintSigs;
use phencord_themes::{
   CornerRadii,
   EdgeLengths,
   ElementStyle,
   LengthVal,
   PathNode,
};

/// Resolved Phase 2 paint hook addresses and `gpui::Window` field offsets.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PaintSyms {
   pub(crate) paint_svg:            Option<usize>,
   pub(crate) paint_image:          Option<usize>,
   pub(crate) paint_quad:           Option<usize>,
   #[cfg_attr(target_os = "windows", allow(dead_code))]
   pub(crate) paint_glyph:          Option<usize>,
   pub(crate) window_id_stack_off:  usize,
   pub(crate) window_opacity_off:   Option<usize>,
   pub(crate) window_scale_off:     Option<usize>,
   pub(crate) window_rem_size_off:  Option<usize>,
   pub(crate) window_rem_stack_off: Option<usize>,
}

impl PaintSyms {
   pub(crate) fn from_sigs(base: usize, p: &ThemePaintSigs, id_stack_off: usize) -> Self {
      let at = |rva: u64| base.wrapping_add(rva as usize);
      Self {
         paint_svg:            p.paint_svg_rva.map(at),
         paint_image:          p.paint_image_rva.map(at),
         paint_quad:           p.paint_quad_rva.map(at),
         paint_glyph:          p.paint_glyph_rva.map(at),
         window_id_stack_off:  id_stack_off,
         window_opacity_off:   p.window_opacity_off,
         window_scale_off:     p.window_scale_factor_off,
         window_rem_size_off:  p.window_rem_size_off,
         window_rem_stack_off: p.window_rem_size_stack_off,
      }
   }
}

/// Size of `gpui::PaintQuad` (`0x8C` B) and its interior offsets (`BG_OFF =
/// 0x04`, `BG_SOLID_ALPHA_OFF = 0x18`, `CORNER_RADII_OFF = 0x5C`,
/// `BORDER_WIDTHS_OFF = 0x6C`, `BORDER_COLOR_OFF = 0x7C`) match the verified
/// Discord Phoenix `2.0.101686` Mach-O arm64, Windows PE x64, and Linux ELF
/// x64 disassembly and live-lab runs.
pub(crate) const PAINT_QUAD_SIZE: usize = 0x8C;

/// 4-byte-aligned stack copy of `gpui::PaintQuad` forwarded to `paint_quad`.
#[repr(C, align(4))]
#[derive(Clone, Copy)]
pub(crate) struct AlignedPaintQuad(pub(crate) [u8; PAINT_QUAD_SIZE]);

const BG_OFF: usize = 0x04;
const BG_END: usize = 0x4C;
const BG_FILL_TAG_OFF: usize = 0x04;
const BG_SOLID_HSLA_OFF: usize = 0x0C;
const BG_SOLID_ALPHA_OFF: usize = 0x18;
// Verified in `Window::paint_quad` on macOS arm64 `2.0.101686`; `Style::paint`
// post-child border calls and `outline` always emit `FILL_SOLID_TAG` (`0`).
const BG_GRAD_STOP0_ALPHA_OFF: usize = 0x2C;
const BG_GRAD_STOP1_ALPHA_OFF: usize = 0x40;
const BOUNDS_ORIGIN_OFF: usize = 0x4C;
const BOUNDS_SIZE_OFF: usize = 0x54;
const CORNER_RADII_OFF: usize = 0x5C;
const BORDER_WIDTHS_OFF: usize = 0x6C;
const BORDER_COLOR_OFF: usize = 0x7C;

/// `gpui::Fill` discriminants at `PaintQuad::background + 0x00`.
pub(crate) const FILL_SOLID_TAG: u32 = 0;
const FILL_GRADIENT_TAG: u32 = 1;
const FILL_PATTERN_TAG: u32 = 2;
const COLORED_PSEUDO_SUFFIX: &str = "-colored";

/// Fallback `rem_size` when `Window::rem_size` is unavailable, non-finite, or
/// non-positive.
pub(crate) const DEFAULT_REM_SIZE: f32 = 16.0;
/// `Window::rem_size_stack` is `SmallVec<[Pixels; 8]>` (`cap` at `+0x20`).
pub(crate) const REM_STACK_INLINE: usize = 8;
pub(crate) const REM_STACK_CAP_OFF: usize = REM_STACK_INLINE * std::mem::size_of::<f32>();
pub(crate) const MAX_REM_STACK_LEN: usize = 1024;

#[inline]
pub(crate) fn sanitize_rem_size(val: f32) -> f32 {
   if val.is_finite() && val > 0.0 {
      val
   } else {
      DEFAULT_REM_SIZE
   }
}

#[inline]
pub(crate) fn effective_opacity(old: f32, rule_opacity: f32) -> f32 {
   if !old.is_finite() || !rule_opacity.is_finite() {
      return old;
   }
   (old * rule_opacity).clamp(0.0, 1.0)
}

#[inline]
fn is_rem(val: Option<LengthVal>) -> bool {
   matches!(val, Some(LengthVal::Rem(_)))
}

#[inline]
pub(crate) fn radii_has_rem(spec: &CornerRadii) -> bool {
   is_rem(spec.top_left)
      || is_rem(spec.top_right)
      || is_rem(spec.bottom_right)
      || is_rem(spec.bottom_left)
}

#[inline]
pub(crate) fn edges_has_rem(spec: &EdgeLengths) -> bool {
   is_rem(spec.top) || is_rem(spec.right) || is_rem(spec.bottom) || is_rem(spec.left)
}

#[inline]
pub(crate) fn box_has_rem(style: &ElementStyle) -> bool {
   edges_has_rem(&style.border_widths) || radii_has_rem(&style.corner_radii)
}

#[inline]
pub(crate) fn resolve_length_px(val: LengthVal, rem_size: f32) -> Option<f32> {
   let rem = sanitize_rem_size(rem_size);
   match val {
      LengthVal::DevicePx(px) => px.is_finite().then_some(px),
      LengthVal::Rem(r) => {
         let px = r * rem;
         px.is_finite().then_some(px)
      },
      LengthVal::Fraction(_) => None,
   }
}

/// Overwrites only the corners present in `spec`, leaving unspecified corners
/// untouched. Returns `true` when at least one corner was written.
pub(crate) fn apply_corner_radii(radii: &mut [f32; 4], spec: &CornerRadii, rem_size: f32) -> bool {
   let mut changed = false;
   if let Some(px) = spec.top_left.and_then(|v| resolve_length_px(v, rem_size)) {
      radii[0] = px;
      changed = true;
   }
   if let Some(px) = spec.top_right.and_then(|v| resolve_length_px(v, rem_size)) {
      radii[1] = px;
      changed = true;
   }
   if let Some(px) = spec
      .bottom_right
      .and_then(|v| resolve_length_px(v, rem_size))
   {
      radii[2] = px;
      changed = true;
   }
   if let Some(px) = spec
      .bottom_left
      .and_then(|v| resolve_length_px(v, rem_size))
   {
      radii[3] = px;
      changed = true;
   }
   changed
}

/// Overwrites only the edges present in `spec`, leaving unspecified edges
/// untouched. Returns `true` when at least one edge was written.
pub(crate) fn apply_edge_lengths(edges: &mut [f32; 4], spec: &EdgeLengths, rem_size: f32) -> bool {
   let mut changed = false;
   if let Some(px) = spec.top.and_then(|v| resolve_length_px(v, rem_size)) {
      edges[0] = px;
      changed = true;
   }
   if let Some(px) = spec.right.and_then(|v| resolve_length_px(v, rem_size)) {
      edges[1] = px;
      changed = true;
   }
   if let Some(px) = spec.bottom.and_then(|v| resolve_length_px(v, rem_size)) {
      edges[2] = px;
      changed = true;
   }
   if let Some(px) = spec.left.and_then(|v| resolve_length_px(v, rem_size)) {
      edges[3] = px;
      changed = true;
   }
   changed
}

/// Reads the existing solid background alpha (`> 0.0`) from a `PaintQuad`
/// copy. Returns `None` for transparent solid fills, linear gradients (`1`),
/// pattern slashes (`2`), or non-finite values.
pub(crate) fn read_solid_bg_alpha(quad: &[u8; PAINT_QUAD_SIZE]) -> Option<f32> {
   let tag = u32::from_ne_bytes(quad[BG_FILL_TAG_OFF..BG_FILL_TAG_OFF + 4].try_into().ok()?);
   if tag != FILL_SOLID_TAG {
      return None;
   }
   let alpha = read_f32(quad, BG_SOLID_ALPHA_OFF);
   (alpha.is_finite() && alpha > 0.0).then_some(alpha)
}

fn read_f32(quad: &[u8; PAINT_QUAD_SIZE], off: usize) -> f32 {
   f32::from_ne_bytes([quad[off], quad[off + 1], quad[off + 2], quad[off + 3]])
}

fn write_f32(quad: &mut [u8; PAINT_QUAD_SIZE], off: usize, val: f32) {
   quad[off..off + 4].copy_from_slice(&val.to_ne_bytes());
}

/// Alphas of a `PaintQuad::background`: of the solid color, or of both ends of
/// a gradient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Fill {
   Solid(f32),
   Gradient([f32; 2]),
   Other,
}

pub(super) fn fill(quad: &[u8; PAINT_QUAD_SIZE]) -> Fill {
   match u32::from_ne_bytes([
      quad[BG_FILL_TAG_OFF],
      quad[BG_FILL_TAG_OFF + 1],
      quad[BG_FILL_TAG_OFF + 2],
      quad[BG_FILL_TAG_OFF + 3],
   ]) {
      FILL_SOLID_TAG => Fill::Solid(read_f32(quad, BG_SOLID_ALPHA_OFF)),
      FILL_GRADIENT_TAG => {
         Fill::Gradient(
            [BG_GRAD_STOP0_ALPHA_OFF, BG_GRAD_STOP1_ALPHA_OFF].map(|off| read_f32(quad, off)),
         )
      },
      _ => Fill::Other,
   }
}

pub(super) fn set_solid_alpha(quad: &mut [u8; PAINT_QUAD_SIZE], alpha: f32) {
   write_f32(quad, BG_SOLID_ALPHA_OFF, alpha);
}

pub(super) fn set_gradient_alphas(quad: &mut [u8; PAINT_QUAD_SIZE], alphas: [f32; 2]) {
   write_f32(quad, BG_GRAD_STOP0_ALPHA_OFF, alphas[0]);
   write_f32(quad, BG_GRAD_STOP1_ALPHA_OFF, alphas[1]);
}

/// Width and height out of `PaintQuad::bounds`.
pub(super) fn size(quad: &[u8; PAINT_QUAD_SIZE]) -> [f32; 2] {
   [
      read_f32(quad, BOUNDS_SIZE_OFF),
      read_f32(quad, BOUNDS_SIZE_OFF + 4),
   ]
}

/// Whether this is only a border, with a line down its left side that starts
/// `x` points from the left edge of the window.
pub(super) fn is_line_at(quad: &[u8; PAINT_QUAD_SIZE], x: f32) -> bool {
   let [_, right, bottom, left] = read_f32x4(quad, BORDER_WIDTHS_OFF);
   fill(quad) == Fill::Solid(0.0)
      && left > 0.0
      && [right, bottom] == [0.0; 2]
      && (read_f32(quad, BOUNDS_ORIGIN_OFF) - x).abs() < 0.5
}

/// Takes `points` off the lower end.
pub(super) fn cut_bottom(quad: &mut [u8; PAINT_QUAD_SIZE], points: f32) {
   let [_, height] = size(quad);
   write_f32(quad, BOUNDS_SIZE_OFF + 4, (height - points).max(0.0));
}

/// Returns `true` when `PaintQuad::background` is transparent (or non-finite)
/// according to `Window::paint_quad`'s own visibility check.
fn is_bg_transparent(quad: &[u8; PAINT_QUAD_SIZE]) -> bool {
   let tag = u32::from_ne_bytes([
      quad[BG_FILL_TAG_OFF],
      quad[BG_FILL_TAG_OFF + 1],
      quad[BG_FILL_TAG_OFF + 2],
      quad[BG_FILL_TAG_OFF + 3],
   ]);
   let is_transparent = |off| {
      let a = read_f32(quad, off);
      !a.is_finite() || a <= 0.0
   };
   match tag {
      FILL_SOLID_TAG | FILL_PATTERN_TAG => is_transparent(BG_SOLID_ALPHA_OFF),
      FILL_GRADIENT_TAG => {
         is_transparent(BG_GRAD_STOP0_ALPHA_OFF) && is_transparent(BG_GRAD_STOP1_ALPHA_OFF)
      },
      _ => false,
   }
}

/// Returns `true` when any side of `PaintQuad::border_widths` is positive
/// and finite.
fn has_nonzero_border(quad: &[u8; PAINT_QUAD_SIZE]) -> bool {
   read_f32x4(quad, BORDER_WIDTHS_OFF)
      .iter()
      .any(|&w| w.is_finite() && w > 0.0)
}

fn write_solid_bg(quad: &mut [u8; PAINT_QUAD_SIZE], hsla: [f32; 4]) {
   quad[BG_OFF..BG_END].fill(0);
   quad[BG_FILL_TAG_OFF..BG_FILL_TAG_OFF + 4].copy_from_slice(&FILL_SOLID_TAG.to_ne_bytes());
   write_f32x4(quad, BG_SOLID_HSLA_OFF, hsla);
}

fn read_f32x4(quad: &[u8; PAINT_QUAD_SIZE], off: usize) -> [f32; 4] {
   let mut out = [0.0f32; 4];
   for (i, slot) in out.iter_mut().enumerate() {
      *slot = read_f32(quad, off + i * 4);
   }
   out
}

fn write_f32x4(quad: &mut [u8; PAINT_QUAD_SIZE], off: usize, vals: [f32; 4]) {
   for (i, val) in vals.into_iter().enumerate() {
      let start = off + i * 4;
      quad[start..start + 4].copy_from_slice(&val.to_ne_bytes());
   }
}

/// Applies `::box` properties (`background`, `background-tint`, `border-color`,
/// `border-width`, `border-radius`) onto a stack copy of `PaintQuad`.
///
/// Post-child border-only quads emitted by `gpui::Style::paint` (transparent
/// background with positive border widths) keep their transparent background so
/// borders never paint over children. `opacity` is applied separately through
/// `Window::element_opacity`. Returns `true` when any byte of `quad` changed.
pub(crate) fn apply_box_style(
   quad: &mut [u8; PAINT_QUAD_SIZE],
   style: &ElementStyle,
   rem_size: f32,
) -> bool {
   let is_border_only = is_bg_transparent(quad) && has_nonzero_border(quad);
   let orig_solid_alpha = (!is_border_only)
      .then_some(style.background_tint)
      .flatten()
      .and_then(|_| read_solid_bg_alpha(quad));
   let mut changed = false;

   if let Some(bg) = style.background {
      if !is_border_only {
         write_solid_bg(quad, bg.to_hsla_f32());
         changed = true;
      }
   }
   if let (Some(tint), Some(orig_a)) = (style.background_tint, orig_solid_alpha) {
      let mut hsla = tint.to_hsla_f32();
      hsla[3] = (orig_a * hsla[3]).clamp(0.0, 1.0);
      write_solid_bg(quad, hsla);
      changed = true;
   }
   if let Some(bc) = style.border_color {
      write_f32x4(quad, BORDER_COLOR_OFF, bc.to_hsla_f32());
      changed = true;
   }
   if !style.border_widths.is_empty() {
      let mut widths = read_f32x4(quad, BORDER_WIDTHS_OFF);
      if apply_edge_lengths(&mut widths, &style.border_widths, rem_size) {
         write_f32x4(quad, BORDER_WIDTHS_OFF, widths);
         changed = true;
      }
   }
   if !style.corner_radii.is_empty() {
      let mut radii = read_f32x4(quad, CORNER_RADII_OFF);
      if apply_corner_radii(&mut radii, &style.corner_radii, rem_size) {
         write_f32x4(quad, CORNER_RADII_OFF, radii);
         changed = true;
      }
   }
   changed
}

/// Returns `true` when the trailing entry is a theme-injected pseudo element
/// carrying an explicit `color` (`phencord-theme-pseudo-*-colored`), so
/// `paint_glyph` leaves its color untouched.
pub(crate) fn has_colored_pseudo_tail(nodes: &[PathNode<'_>], prefix: &str) -> bool {
   nodes
      .last()
      .and_then(|n| n.id)
      .is_some_and(|name| name.starts_with(prefix) && name.ends_with(COLORED_PSEUDO_SUFFIX))
}

/// Returns the length of `nodes` with any trailing theme-injected pseudo
/// entries (`::before` / `::after`) stripped, keeping all real ancestors
/// intact.
pub(crate) fn strip_pseudo_tail_len(nodes: &[PathNode<'_>], prefix: &str) -> usize {
   let mut end = nodes.len();
   while end > 0 {
      if nodes[end - 1]
         .id
         .is_some_and(|name| name.starts_with(prefix))
      {
         end -= 1;
      } else {
         break;
      }
   }
   end
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Surface {
   Svg,
   Image,
   Quad,
   Glyph,
}

impl Surface {
   pub(super) const ALL: [Self; 4] = [Self::Svg, Self::Image, Self::Quad, Self::Glyph];

   pub(super) fn needed(self, r: &phencord_themes::ElementRules) -> bool {
      match self {
         Self::Svg => r.needs_paint_svg_hook(),
         Self::Image => r.needs_paint_image_hook(),
         Self::Quad => r.needs_paint_quad_hook(),
         #[cfg(target_os = "windows")]
         Self::Glyph => false,
         #[cfg(not(target_os = "windows"))]
         Self::Glyph => r.needs_paint_glyph_hook(),
      }
   }
}
