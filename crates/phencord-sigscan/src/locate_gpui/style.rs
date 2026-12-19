//! `gpui::StyleRefinement` field-offset decoder via derived
//! `core::fmt::Debug::fmt`.

use std::collections::{
   HashMap,
   HashSet,
};

use super::StyleOffsets;
use crate::{
   func_decode::{
      self,
      StepOp,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
};

/// Parses `<T as core::fmt::Debug>::fmt` calls to `DebugStruct::field(self,
/// name, value)` to extract `(field_name -> (offset_in_self,
/// optional_sub_fmt_va))`.
fn parse_debug_struct_fields(
   img: &BinaryImage<'_>,
   fmt_va: u64,
) -> HashMap<String, (usize, Option<u64>)> {
   let mut out = HashMap::new();
   let steps = func_decode::decode_func_at(img, fmt_va);
   // Find `DebugStruct::field` callee (the most frequent call inside `fmt_va`).
   let mut call_counts: HashMap<u64, usize> = HashMap::new();
   for s in &steps {
      if let StepOp::Call { target } = s.op {
         *call_counts.entry(target).or_default() += 1;
      }
   }
   let Some((&field_fn, &cnt)) = call_counts.iter().max_by_key(|(_, &c)| c) else {
      return out;
   };
   if cnt < 4 {
      return out;
   }

   let (self_init_reg, name_reg, len_reg, val_reg, vtbl_reg, is_win64): (
      u8,
      u8,
      u8,
      u8,
      Option<u8>,
      bool,
   ) = match (img.arch, img.format) {
      (Arch::Arm64, _) => (0, 1, 2, 3, Some(4), false),
      (Arch::X64, BinaryFormat::Pe) => (1, 2, 8, 9, None, true),
      (Arch::X64, _) => (7, 6, 2, 1, Some(8), false),
   };

   let mut self_off: HashMap<u8, i64> = HashMap::new();
   self_off.insert(self_init_reg, 0);
   let mut self_base_reg: Option<u8> = None;
   let mut addrs: HashMap<u8, u64> = HashMap::new();
   let mut imms: HashMap<u8, u64> = HashMap::new();
   let mut stack_vtbl: Option<u64> = None;

   for s in &steps {
      match s.op {
         StepOp::Addr { reg, target } => {
            addrs.insert(reg, target);
            self_off.remove(&reg);
         },
         StepOp::AddImm { rd, rn, imm } => {
            if let Some(&base_off) = self_off.get(&rn) {
               self_off.insert(rd, base_off + imm);
               addrs.remove(&rd);
            } else {
               self_off.remove(&rd);
            }
         },
         StepOp::MovReg { rd, rm } => {
            if let Some(&off) = self_off.get(&rm) {
               if self_base_reg.is_none() && rm == self_init_reg && off == 0 {
                  self_base_reg = Some(rd);
               }
               self_off.insert(rd, off);
            } else {
               self_off.remove(&rd);
            }
            if let Some(&a) = addrs.get(&rm) {
               addrs.insert(rd, a);
            } else {
               addrs.remove(&rd);
            }
         },
         StepOp::MovImm { reg, value } => {
            imms.insert(reg, value);
            self_off.remove(&reg);
         },
         StepOp::PreIdxLoad { base, offset } => {
            // Update scratch reg `x3` and paired edge-field cursor `x20` (never
            // callee-saved `x19` = self).
            if base == 3 || base == 20 {
               if let Some(&cur) = self_off.get(&base) {
                  self_off.insert(base, cur + offset);
               }
            }
         },
         StepOp::Load { reg, .. } => {
            if reg != 255 {
               self_off.remove(&reg);
               addrs.remove(&reg);
            }
         },
         StepOp::Store {
            reg: Some(sr),
            base: 4,
            offset: 0x20,
            size: 8,
            ..
         } if is_win64 => {
            stack_vtbl = addrs.get(&sr).copied();
         },
         StepOp::Jump { .. } | StepOp::Ret if img.arch == Arch::X64 => {
            // Unconditional control-flow transfer ends the current basic block
            // on x64; restore the callee-saved `self` base register to offset 0
            // so cold-block `add reg, imm` mutations (e.g. `add rsi, 0x240`
            // before a tail jump) don't bleed into later blocks.
            if let Some(base_r) = self_base_reg {
               self_off.clear();
               self_off.insert(base_r, 0);
            }
            addrs.clear();
            imms.clear();
            stack_vtbl = None;
         },
         StepOp::Call { target } => {
            if target == field_fn {
               if let (Some(&name_va), Some(&name_len), Some(&off)) = (
                  addrs.get(&name_reg),
                  imms.get(&len_reg),
                  self_off.get(&val_reg),
               ) {
                  if off >= 0 && (1..=40).contains(&name_len) {
                     if let Some(bytes) = img.read_va(name_va, name_len as usize) {
                        if let Ok(name) = std::str::from_utf8(bytes) {
                           let vt = match vtbl_reg {
                              Some(vr) => addrs.get(&vr).copied(),
                              None => stack_vtbl,
                           };
                           let sub_fmt = vt.and_then(|v| img.read_ptr(v + 24));
                           out.entry(name.to_owned())
                              .or_insert((off as usize, sub_fmt));
                        }
                     }
                  }
               }
            }
            // Clobber ABI caller-saved registers.
            match (img.arch, img.format) {
               (Arch::Arm64, _) => {
                  for r in 0..=18u8 {
                     self_off.remove(&r);
                     addrs.remove(&r);
                     imms.remove(&r);
                  }
               },
               (Arch::X64, BinaryFormat::Pe) => {
                  for r in [0u8, 1, 2, 8, 9, 10, 11] {
                     self_off.remove(&r);
                     addrs.remove(&r);
                     imms.remove(&r);
                  }
                  stack_vtbl = None;
               },
               (Arch::X64, _) => {
                  for r in [0u8, 1, 2, 6, 7, 8, 9, 10, 11] {
                     self_off.remove(&r);
                     addrs.remove(&r);
                     imms.remove(&r);
                  }
               },
            }
         },
         _ => {},
      }
   }
   out
}

pub(super) fn locate_style_offsets(
   img: &BinaryImage<'_>,
   style_ref_vas: &HashSet<u64>,
   justify_vas: &HashSet<u64>,
   refs: &[CodeRef],
) -> (Option<StyleOffsets>, Option<usize>) {
   let mut style_fns = HashSet::new();
   let mut justify_fns = HashSet::new();
   for r in refs {
      let Some(range) = img.find_function(r.insn_va) else {
         continue;
      };
      if style_ref_vas.contains(&r.target_va) {
         style_fns.insert(range.start);
      }
      if justify_vas.contains(&r.target_va) {
         justify_fns.insert(range.start);
      }
   }
   let Some(fmt_va) = style_fns.intersection(&justify_fns).copied().next() else {
      return (None, None);
   };
   let fields = parse_debug_struct_fields(img, fmt_va);
   let get = |k: &str| fields.get(k).map(|&(off, _)| off);

   let Some(&(text_base, text_sub_fmt)) = fields.get("text") else {
      return (None, None);
   };
   let text_fields = text_sub_fmt
      .map(|va| parse_debug_struct_fields(img, va))
      .unwrap_or_default();
   let tget = |k: &str| text_fields.get(k).map(|&(off, _)| text_base + off);
   let font_family_off = tget("font_family");

   let Some(mouse_cursor) = get("mouse_cursor") else {
      return (None, font_family_off);
   };
   let bytes = (mouse_cursor + 8).next_multiple_of(8);

   let (
      Some(font_size),
      Some(line_height),
      Some(text_color),
      Some(flex_grow),
      Some(flex_shrink),
      Some(opacity),
      Some(border_widths),
      Some(corner_radii),
      Some(background),
      Some(padding),
      Some(gap),
      Some(size),
      Some(min_size),
      Some(max_size),
      Some(margin),
      Some(inset),
      Some(border_color),
      Some(overflow),
      Some(position),
      Some(flex_wrap),
      Some(align_items),
      Some(justify_content),
   ) = (
      tget("font_size"),
      tget("line_height"),
      tget("color"),
      get("flex_grow"),
      get("flex_shrink"),
      get("opacity"),
      get("border_widths"),
      get("corner_radii"),
      get("background"),
      get("padding"),
      get("gap"),
      get("size"),
      get("min_size"),
      get("max_size"),
      get("margin"),
      get("inset"),
      get("border_color"),
      get("overflow"),
      get("position"),
      get("flex_wrap"),
      get("align_items"),
      get("justify_content"),
   )
   else {
      return (None, font_family_off);
   };

   let style = StyleOffsets {
      bytes,
      font_weight: tget("font_weight").unwrap_or(0x30),
      font_size,
      line_height,
      text_color,
      flex_grow,
      flex_shrink,
      opacity,
      border_widths,
      corner_radii,
      background,
      padding,
      gap,
      size,
      min_size,
      max_size,
      margin,
      inset,
      border_color,
      overflow,
      position,
      flex_wrap,
      align_items,
      justify_content,
      mouse_cursor,
      display: get("display"),
      flex_direction: get("flex_direction"),
      align_self: get("align_self"),
   };
   (Some(style), font_family_off)
}

impl StyleOffsets {
   /// Returns `true` when every field written by `StyleMut` fits within an
   /// allocation of `alloc_size` bytes without arithmetic overflow.
   pub fn fits_in(&self, alloc_size: usize) -> bool {
      if alloc_size == 0 {
         return false;
      }
      let fits =
         |off: usize, span: usize| off.checked_add(span).is_some_and(|end| end <= alloc_size);
      let opt_fits = |off: Option<usize>, span: usize| off.is_none_or(|o| fits(o, span));

      fits(self.font_weight, 0x08)
         && fits(self.font_size, 0x08)
         && fits(self.line_height, 0x08)
         && fits(self.text_color, 0x14)
         && fits(self.flex_grow, 0x08)
         && fits(self.flex_shrink, 0x08)
         && fits(self.opacity, 0x08)
         && fits(self.border_widths, 0x20)
         && fits(self.corner_radii, 0x20)
         && fits(self.background, 0x48)
         && fits(self.padding, 0x20)
         && fits(self.gap, 0x10)
         && fits(self.size, 0x10)
         && fits(self.min_size, 0x10)
         && fits(self.max_size, 0x10)
         && fits(self.margin, 0x20)
         && fits(self.inset, 0x20)
         && fits(self.border_color, 0x14)
         && fits(self.overflow, 0x02)
         && fits(self.position, 0x01)
         && fits(self.flex_wrap, 0x01)
         && fits(self.align_items, 0x01)
         && fits(self.justify_content, 0x01)
         && fits(self.mouse_cursor, 0x01)
         && opt_fits(self.display, 0x01)
         && opt_fits(self.flex_direction, 0x01)
         && opt_fits(self.align_self, 0x01)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn fits_in_checks_every_field_span_and_overflow() {
      type FieldCase = (&'static str, usize, fn(&mut StyleOffsets, usize));
      const ALLOC: usize = 0x280;
      let cases: &[FieldCase] = &[
         ("font_weight", 0x08, |s, v| s.font_weight = v),
         ("font_size", 0x08, |s, v| s.font_size = v),
         ("line_height", 0x08, |s, v| s.line_height = v),
         ("text_color", 0x14, |s, v| s.text_color = v),
         ("flex_grow", 0x08, |s, v| s.flex_grow = v),
         ("flex_shrink", 0x08, |s, v| s.flex_shrink = v),
         ("opacity", 0x08, |s, v| s.opacity = v),
         ("border_widths", 0x20, |s, v| s.border_widths = v),
         ("corner_radii", 0x20, |s, v| s.corner_radii = v),
         ("background", 0x48, |s, v| s.background = v),
         ("padding", 0x20, |s, v| s.padding = v),
         ("gap", 0x10, |s, v| s.gap = v),
         ("size", 0x10, |s, v| s.size = v),
         ("min_size", 0x10, |s, v| s.min_size = v),
         ("max_size", 0x10, |s, v| s.max_size = v),
         ("margin", 0x20, |s, v| s.margin = v),
         ("inset", 0x20, |s, v| s.inset = v),
         ("border_color", 0x14, |s, v| s.border_color = v),
         ("overflow", 0x02, |s, v| s.overflow = v),
         ("position", 0x01, |s, v| s.position = v),
         ("flex_wrap", 0x01, |s, v| s.flex_wrap = v),
         ("align_items", 0x01, |s, v| s.align_items = v),
         ("justify_content", 0x01, |s, v| s.justify_content = v),
         ("mouse_cursor", 0x01, |s, v| s.mouse_cursor = v),
         ("display", 0x01, |s, v| s.display = Some(v)),
         ("flex_direction", 0x01, |s, v| s.flex_direction = Some(v)),
         ("align_self", 0x01, |s, v| s.align_self = Some(v)),
      ];

      let base = StyleOffsets::default();
      assert!(!base.fits_in(0));
      assert!(base.fits_in(ALLOC));

      for &(name, span, set) in cases {
         let mut exact = base;
         set(&mut exact, ALLOC - span);
         assert!(exact.fits_in(ALLOC), "{name} exact fit should pass");

         let mut short = base;
         set(&mut short, ALLOC - span + 1);
         assert!(!short.fits_in(ALLOC), "{name} 1 byte short should fail");

         let mut overflow = base;
         set(&mut overflow, usize::MAX);
         assert!(!overflow.fits_in(usize::MAX), "{name} overflow should fail");
      }
   }
}
