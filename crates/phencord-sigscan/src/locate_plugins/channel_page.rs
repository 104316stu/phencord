//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) locator of
//! `leaves_channel_rva` (`showHiddenChannels`). After every change in the
//! client the view of a server asks this function whether it has to leave the
//! channel it has open, which is so when the account may not view it.

#![forbid(unsafe_code)]

use std::{
   collections::HashSet,
   ops::RangeInclusive,
};

use super::{
   channel_list::{
      CHANNEL_KIND_OFF,
      unique,
   },
   composer_decode::{
      Func,
      size,
   },
   find_location_slots_by_suffix,
   wave3b_decode::has_u32_imm,
   wave3b_part2::owner_funcs_all,
};
use crate::{
   func_decode::{
      Step,
      StepOp,
      arg0_reg,
      arg1_reg,
      arg2_reg,
      decode_func,
   },
   image::{
      BinaryImage,
      CodeRef,
   },
};

const WORKSPACE_NEW_RS: &[u8] = b"workspace_new.rs";

/// `0x1C4..=0x224` on `2.0.102043`.
const LEAVES_CHANNEL_SIZE_RANGE: RangeInclusive<u64> = 0x100..=0x400;
/// Voice and stage channels, the only kinds this function tells apart.
const CALL_KINDS: [u32; 2] = [2, 13];

/// `core::panic::Location` slots of the source file above.
pub(crate) struct ChannelPageAnchors(HashSet<u64>);

impl ChannelPageAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self(find_location_slots_by_suffix(img, WORKSPACE_NEW_RS))
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.0);
   }
}

pub(super) fn locate_leaves_channel(
   img: &BinaryImage<'_>,
   anchors: &ChannelPageAnchors,
   all_refs: &[CodeRef],
) -> Option<Func> {
   unique(
      owner_funcs_all(img, all_refs, &[&anchors.0])
         .into_iter()
         .filter(|&f| is_leaves_channel(img, f))
         .collect(),
   )
}

fn is_leaves_channel(img: &BinaryImage<'_>, f: Func) -> bool {
   if !LEAVES_CHANNEL_SIZE_RANGE.contains(&size(f)) {
      return false;
   }
   let steps = decode_func(img, f.0, f.1);
   takes_view_guild_cx(img, &steps)
      && CALL_KINDS.iter().all(|&kind| has_u32_imm(img, f, kind))
      && reads_channel_kind(&steps)
}

/// `leaves(&view, guild_id, &cx)` keeps its first two arguments and follows the
/// third one before it calls anything.
fn takes_view_guild_cx(img: &BinaryImage<'_>, steps: &[Step]) -> bool {
   let (view, guild, cx) = (arg0_reg(img), arg1_reg(img), arg2_reg(img));
   let (mut keeps_view, mut keeps_guild, mut follows_cx) = (false, false, false);
   for step in steps {
      match step.op {
         StepOp::MovReg { rm, .. } => {
            keeps_view |= rm == view;
            keeps_guild |= rm == guild;
         },
         StepOp::Load {
            base,
            offset: 0,
            size: 8,
            ..
         } => follows_cx |= base == cx,
         StepOp::Call { .. } => break,
         _ => {},
      }
   }
   keeps_view && keeps_guild && follows_cx
}

fn reads_channel_kind(steps: &[Step]) -> bool {
   steps.iter().any(|step| {
      matches!(step.op, StepOp::Load { offset, size: 2, .. } if offset == CHANNEL_KIND_OFF as i64)
   })
}
