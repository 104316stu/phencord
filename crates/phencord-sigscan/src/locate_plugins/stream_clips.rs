//! Locates where the pictures of streams come by (`streamClips`, Windows
//! `x86_64`):
//! - `stream_picture_rva` draws one. It is the only function that names both
//!   reasons why a shared texture can't be drawn.
//! - `stream_announced_rva` notes that a stream or a camera begins, and writes
//!   so to the log.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_part2::unique_owner_all,
};
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   CodeRef,
};

const NO_HANDLE: &[u8] = b"a D3D11 frame without a share handle";
const NOT_DRAWN: &[u8] = b"GPUI couldn't draw the shared texture";
const ANNOUNCED: &[u8] = b"video: stream announced";

/// Texts and slots only the wanted functions name.
#[derive(Default)]
pub(crate) struct StreamClipAnchors {
   no_handle: HashSet<u64>,
   not_drawn: HashSet<u64>,
   announced: HashSet<u64>,
}

impl StreamClipAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      if img.arch != Arch::X64 || img.format != BinaryFormat::Pe {
         return Self::default();
      }
      Self {
         no_handle: direct_and_slots(img, NO_HANDLE),
         not_drawn: direct_and_slots(img, NOT_DRAWN),
         announced: direct_and_slots(img, ANNOUNCED),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.no_handle);
      out.extend(&self.not_drawn);
      out.extend(&self.announced);
   }
}

pub(crate) fn populate_stream_clips(
   img: &BinaryImage<'_>,
   anchors: &StreamClipAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   let owner =
      |sets: &[&HashSet<u64>]| unique_owner_all(img, all_refs, sets).map(|f| img.va_to_rva(f.0));
   out.stream_picture_rva = owner(&[&anchors.no_handle, &anchors.not_drawn]);
   out.stream_announced_rva = owner(&[&anchors.announced]);
}
