//! Locates what builds a person's round avatar in a direct call (Windows
//! `x86_64`).
//!
//! It is the only function that names `dm-call-avatar-face-…`. Its first
//! argument is the person, with the status icon as an `Option<u16>` whose
//! `None` is `0xFFFF`. The same field decides whether a badge is drawn and
//! whether a hole for it is cut out of the picture.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
};

use super::wave3::Wave3HookSigs;
use crate::{
   func_decode::{
      Step,
      StepOp,
      arg0_reg,
      decode_func,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

const FACE_ID: &[u8] = b"dm-call-avatar-face-";
/// `cmp ax, -1` and `setne`, which turn the icon into "cut a hole".
const CMP_NONE: [u8; 4] = [0x66, 0x83, 0xF8, 0xFF];
const SETNE: [u8; 2] = [0x0F, 0x95];
/// Between reading the icon and `setne`.
const ICON_TO_FLAG: usize = 0x20;
/// Larger offsets are not a field of the person.
const MAX_ICON_OFF: i64 = 0x400;

pub(crate) struct DmCallAvatarAnchors {
   face_id: HashSet<u64>,
}

impl DmCallAvatarAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      let face_id = if img.arch == Arch::X64 && cfg!(any(target_os = "windows", test)) {
         // The text is part of a format string, which starts with its length.
         img.find_bytes_in_rodata(FACE_ID)
            .into_iter()
            .flat_map(|va| [va, va.saturating_sub(1)])
            .collect()
      } else {
         HashSet::new()
      };
      Self { face_id }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.face_id);
   }
}

fn only<T: Ord>(mut set: BTreeSet<T>) -> Option<T> {
   set.pop_first().filter(|_| set.is_empty())
}

/// Offset of the status icon in the first argument, if the function reads it
/// once and then checks it for `None`. `code` starts at `start`.
fn icon_offset(steps: &[Step], start: u64, code: &[u8], arg0: u8) -> Option<usize> {
   let person = steps.iter().find_map(|s| {
      match s.op {
         StepOp::MovReg { rd, rm } if rm == arg0 => Some(rd),
         _ => None,
      }
   })?;
   let (offset, after) = only(
      steps
         .iter()
         .filter_map(|s| {
            match s.op {
               StepOp::Load {
                  base,
                  offset,
                  size: 2,
                  ..
               } if base == person => Some((offset, s.va + u64::from(s.len))),
               _ => None,
            }
         })
         .collect(),
   )?;
   let after = usize::try_from(after.checked_sub(start)?).ok()?;
   let rest = code.get(after..)?;
   let rest = &rest[..rest.len().min(ICON_TO_FLAG)];
   let cmp = rest.windows(4).position(|w| w == CMP_NONE)?;
   rest[cmp..].windows(2).position(|w| w == SETNE)?;
   (0..=MAX_ICON_OFF)
      .contains(&offset)
      .then(|| usize::try_from(offset).ok())
      .flatten()
}

/// The function and the offset of the icon.
fn locate(
   img: &BinaryImage<'_>,
   anchors: &DmCallAvatarAnchors,
   all_refs: &[CodeRef],
) -> Option<(u64, usize)> {
   let (start, end) = only(
      all_refs
         .iter()
         .filter(|r| anchors.face_id.contains(&r.target_va))
         .filter_map(|r| img.find_function(r.insn_va))
         .map(|f| (f.start, f.end))
         .collect(),
   )?;
   let code = img
      .text
      .slice_at(start, usize::try_from(end - start).ok()?)?;
   let offset = icon_offset(&decode_func(img, start, end), start, code, arg0_reg(img))?;
   Some((start, offset))
}

pub(crate) fn populate_dm_call_avatar(
   img: &BinaryImage<'_>,
   anchors: &DmCallAvatarAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   if let Some((va, offset)) = locate(img, anchors, all_refs) {
      out.dm_call_avatar_rva = Some(img.va_to_rva(va));
      out.dm_call_avatar_icon_off = Some(offset);
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const RCX: u8 = 1;
   const RSI: u8 = 6;
   /// `movzx eax, word [rsi+50h]`, `mov [rbp+226h], ax`, `cmp ax, -1`, `setne
   /// [r15+9Ch]`.
   const CODE: [u8; 23] = [
      0x0F, 0xB7, 0x46, 0x50, 0x66, 0x89, 0x85, 0x26, 0x02, 0x00, 0x00, 0x66, 0x83, 0xF8, 0xFF,
      0x41, 0x0F, 0x95, 0x87, 0x9C, 0x00, 0x00, 0x00,
   ];

   fn step(va: u64, len: u8, op: StepOp) -> Step {
      Step { va, len, op }
   }

   fn icon(offset: i64) -> StepOp {
      StepOp::Load {
         reg: 0,
         base: RSI,
         offset,
         size: 2,
      }
   }

   fn steps() -> Vec<Step> {
      vec![
         step(0xFF0, 3, StepOp::MovReg { rd: RSI, rm: RCX }),
         step(0x1000, 4, icon(0x50)),
      ]
   }

   #[test]
   fn reads_the_offset_of_the_icon() {
      assert_eq!(icon_offset(&steps(), 0x1000, &CODE, RCX), Some(0x50));
   }

   #[test]
   fn another_shape_is_none() {
      let mut two = steps();
      two.push(step(0x1008, 4, icon(0x60)));
      assert_eq!(icon_offset(&two, 0x1000, &CODE, RCX), None, "two icons");
      assert_eq!(icon_offset(&steps()[1..], 0x1000, &CODE, RCX), None);
      assert_eq!(icon_offset(&steps(), 0x1000, &CODE[..15], RCX), None);
      let mut unchecked = CODE;
      unchecked[14] = 0x00;
      assert_eq!(icon_offset(&steps(), 0x1000, &unchecked, RCX), None);
      let far = [steps()[0], step(0x1000, 4, icon(-8))];
      assert_eq!(icon_offset(&far, 0x1000, &CODE, RCX), None);
   }

   #[test]
   fn more_than_one_function_is_none() {
      assert_eq!(only(BTreeSet::from([1])), Some(1));
      assert_eq!(only(BTreeSet::from([1, 2])), None);
   }
}
