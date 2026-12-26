//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) locators of the
//! two functions behind texts like "8 years ago" (`dontRoundMyTimestamps`):
//! - `relative_time_rva` turns seconds into a unit and a count, rounding to the
//!   nearest
//! - `relative_time_next_rva` tells at which second that text changes next
//!
//! Both or none: Discord walks from zero to a date in steps of the second one,
//! which would take millions of steps if only the first one rounded down.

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
   wave3::Wave3HookSigs,
   wave3b_part2::{
      func_calls_set,
      location_slots_either,
      owner_funcs_all,
   },
   wave4_muted_badge::caller_funcs_through_thunks,
};
use crate::{
   func_decode::{
      StepOp,
      decode_func,
   },
   image::{
      BinaryImage,
      CodeRef,
   },
};

const RELATIVE_RS: &[u8] = b"crates/intl/src/relative.rs";
const RELATIVE_RS_WIN: &[u8] = b"crates/intl/src\\relative.rs";

/// Seconds in a second, minute, hour, day, month and year. The detours count
/// with the same numbers.
const UNITS: [f64; 6] = [1.0, 60.0, 3_600.0, 86_400.0, 2_629_746.0, 31_556_952.0];
/// `0xAC..=0x11C` on `2.0.102043`.
const NEXT_SIZE_RANGE: RangeInclusive<u64> = 0x80..=0x200;
/// `0x188..=0x237` on `2.0.102043`.
const TIME_SIZE_RANGE: RangeInclusive<u64> = 0x100..=0x500;

pub(crate) struct RelativeTimeAnchors(HashSet<u64>);

impl RelativeTimeAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self(location_slots_either(img, RELATIVE_RS, RELATIVE_RS_WIN))
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.0);
   }
}

pub(crate) fn populate_relative_time(
   img: &BinaryImage<'_>,
   anchors: &RelativeTimeAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   if let Some((time, next)) = locate_relative_time(img, anchors, all_refs) {
      out.relative_time_rva = Some(img.va_to_rva(time.0));
      out.relative_time_next_rva = Some(img.va_to_rva(next.0));
   }
}

fn locate_relative_time(
   img: &BinaryImage<'_>,
   anchors: &RelativeTimeAnchors,
   all_refs: &[CodeRef],
) -> Option<(Func, Func)> {
   let owners: BTreeSet<Func> = owner_funcs_all(img, all_refs, &[&anchors.0])
      .into_iter()
      .collect();
   let next = unique(
      owners
         .iter()
         .copied()
         .filter(|&f| NEXT_SIZE_RANGE.contains(&size(f)) && reads_units(img, f))
         .collect(),
   )?;
   // Only the function that writes the text and the one above ask for the unit
   // and the count.
   let time = unique(
      func_calls_set(img, next)
         .into_iter()
         .filter_map(|va| img.find_function(va).filter(|fr| fr.start == va))
         .map(|fr| (fr.start, fr.end))
         .filter(|&f| TIME_SIZE_RANGE.contains(&size(f)))
         .filter(|&f| {
            let callers = caller_funcs_through_thunks(img, f.0);
            callers.len() == 2 && callers.is_subset(&owners)
         })
         .collect(),
   )?;
   Some((time, next))
}

fn reads_units(img: &BinaryImage<'_>, f: Func) -> bool {
   decode_func(img, f.0, f.1).into_iter().any(|step| {
      matches!(step.op, StepOp::Addr { target, .. } if (0..).zip(UNITS).all(|(idx, unit)| {
         target
            .checked_add(idx * 8)
            .and_then(|va| img.read_u64(va))
            == Some(unit.to_bits())
      }))
   })
}
