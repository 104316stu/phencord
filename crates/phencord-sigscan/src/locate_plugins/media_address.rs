//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) locators of
//! what decides about the previews of pictures in chat:
//! - `mosaic_targets_rva` gives every picture of a message the size of its tile
//!   and tells whether it is cut to it (`noMosaic`)
//! - `lossy_preview_rva` turns the address of a lossless preview into the one
//!   of a compressed preview (`fixImagesQuality`)

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeSet,
      HashSet,
   },
   ops::RangeInclusive,
};

use super::{
   channel_list::unique,
   composer_decode::{
      Func,
      size,
   },
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_part2::{
      func_calls_set,
      owner_funcs_all,
   },
   wave3c::has_u64_imm,
   wave4_muted_badge::caller_funcs_through_thunks,
};
use crate::image::{
   BinaryImage,
   CodeRef,
};

/// Stands in for a picture that is still being uploaded. The function that
/// knows this address asks for the tiles.
const UPLOAD_PLACEHOLDER: &[u8] = b"https://upload.libdiscord.invalid/";
/// Height of a large and of a small tile.
const TILE_HEIGHTS: [f64; 2] = [350.0, 173.0];
/// `0x200..=0x34C` on `2.0.102043`.
const TARGETS_SIZE_RANGE: RangeInclusive<u64> = 0x100..=0x600;

const AVIF: &[u8] = b"avif";
/// What the addresses of animated, stretched and small pictures say. Those are
/// left as they are. The comparison reads eight letters at once.
const KEPT_AS_THEY_ARE: [&[u8; 8]; 3] = [b"animated", b"dynamic_", b"force_sd"];
const LOSSY_SIZE_RANGE: RangeInclusive<u64> = 0x200..=0x2000;

pub(crate) struct MediaAddressAnchors {
   upload_placeholder: HashSet<u64>,
   avif:               HashSet<u64>,
}

impl MediaAddressAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         upload_placeholder: direct_and_slots(img, UPLOAD_PLACEHOLDER),
         avif:               direct_and_slots(img, AVIF),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.upload_placeholder);
      out.extend(&self.avif);
   }
}

pub(crate) fn populate_media_address(
   img: &BinaryImage<'_>,
   anchors: &MediaAddressAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   let rva = |f: Func| img.va_to_rva(f.0);
   out.mosaic_targets_rva = locate_mosaic_targets(img, anchors, all_refs).map(rva);
   out.lossy_preview_rva = locate_lossy_preview(img, anchors, all_refs).map(rva);
}

fn locate_mosaic_targets(
   img: &BinaryImage<'_>,
   anchors: &MediaAddressAnchors,
   all_refs: &[CodeRef],
) -> Option<Func> {
   let mut called = BTreeSet::new();
   for f in owner_funcs_all(img, all_refs, &[&anchors.upload_placeholder]) {
      called.extend(func_calls_set(img, f));
   }
   unique(
      called
         .into_iter()
         .filter_map(|va| img.find_function(va).filter(|fr| fr.start == va))
         .map(|fr| (fr.start, fr.end))
         .filter(|&f| {
            TARGETS_SIZE_RANGE.contains(&size(f))
               && TILE_HEIGHTS
                  .iter()
                  .all(|height| has_u64_imm(img, f, height.to_bits()))
         })
         .collect(),
   )
}

fn locate_lossy_preview(
   img: &BinaryImage<'_>,
   anchors: &MediaAddressAnchors,
   all_refs: &[CodeRef],
) -> Option<Func> {
   unique(
      owner_funcs_all(img, all_refs, &[&anchors.avif])
         .into_iter()
         .filter(|&f| {
            LOSSY_SIZE_RANGE.contains(&size(f))
               && KEPT_AS_THEY_ARE
                  .iter()
                  .all(|word| has_u64_imm(img, f, u64::from_le_bytes(**word)))
               && caller_funcs_through_thunks(img, f.0).len() == 1
         })
         .collect(),
   )
}
