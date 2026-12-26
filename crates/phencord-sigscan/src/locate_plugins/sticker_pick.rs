//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) locator of the
//! function a picked sticker goes to (`stickerPaste`): `picked(pane, sticker,
//! flag, stage, a4, a5, cx)`. With `stage` Discord puts the sticker above the
//! message box as a picture, without it the sticker is sent at once.
//!
//! The way there starts at the task that sends the sticker, whose name is in
//! the binary: it is boxed by one function, spawned by a second, started by a
//! third, and only `picked` calls that one.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   ops::RangeInclusive,
};

use super::{
   channel_list::unique,
   composer_decode::{
      Func,
      size,
   },
   wave4_muted_badge::caller_funcs_through_thunks,
};
use crate::{
   func_decode::{
      StepOp,
      decode_func,
      keeps_args,
   },
   image::BinaryImage,
};

/// Functions between the boxed task and `picked`.
const STEPS_UP: usize = 3;
/// `0x137..=0x140` on `2.0.102043`.
const PICKED_SIZE_RANGE: RangeInclusive<u64> = 0xC0..=0x300;
/// The picker, the suggestions and the answer to a greeting.
const PICKED_CALLERS: RangeInclusive<usize> = 2..=5;

pub(super) fn locate_sticker_picked(
   img: &BinaryImage<'_>,
   boxed_by: &BTreeSet<Func>,
) -> Option<Func> {
   let mut f = unique(boxed_by.clone())?;
   for _ in 0..STEPS_UP {
      f = unique(caller_funcs_through_thunks(img, f.0))?;
   }
   let callers = caller_funcs_through_thunks(img, f.0).len();
   (PICKED_SIZE_RANGE.contains(&size(f))
      && PICKED_CALLERS.contains(&callers)
      && looks_like_sticker_picked(img, f))
   .then_some(f)
}

/// Verifies the 7-argument `(pane, sticker, flag, stage, a4, a5, cx)` ABI and
/// conditional branching before attaching the `stage` override detour.
fn looks_like_sticker_picked(img: &BinaryImage<'_>, f: Func) -> bool {
   let steps = decode_func(img, f.0, f.1);
   steps
      .iter()
      .any(|step| matches!(step.op, StepOp::CondBranch { .. }))
      && keeps_args(img, &steps, 7)
}
