//! Locates what opens the small profile card (Windows `x86_64`).
//!
//! The action `profile::OpenAuthorPopout` leads to it: the function that names
//! the action holds its `TypeId`, the function that registers the handler loads
//! that `TypeId` and the handler's closure, and the handler calls the opener.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
};

use super::{
   wave3::Wave3HookSigs,
   wave3b_decode::find_closure_vtable,
};
use crate::{
   func_decode::{
      StepOp,
      decode_func_at,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

/// The start of the action's description, which repeats its name.
const ACTION: &[u8] = b"profile::OpenAuthorPopoutprofile::OpenAuthorPopout cannot be";
/// Between the instructions that load the name and the `TypeId`.
const NAME_TO_TYPE: usize = 0x30;
/// The closure of the handler.
const HANDLER_SIZE: u64 = 0x38;
/// What the opener defers: its arguments (`0x90`) and the window (`0x28`).
const DEFERRED_SIZE: u64 = 0xB8;

pub(crate) struct ProfileCardAnchors {
   action: HashSet<u64>,
}

impl ProfileCardAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         action: if is_supported(img) {
            img.find_bytes_in_rodata(ACTION).into_iter().collect()
         } else {
            HashSet::new()
         },
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.action);
   }
}

fn is_supported(img: &BinaryImage<'_>) -> bool {
   img.arch == Arch::X64 && cfg!(any(target_os = "windows", test))
}

/// The address loaded by the first `movups xmm0, [rip + x]` in `code`.
fn first_movups(code: &[u8], va: u64) -> Option<u64> {
   let at = code.windows(3).position(|w| w == [0x0F, 0x10, 0x05])?;
   let disp = i32::from_le_bytes(code.get(at + 3..at + 7)?.try_into().ok()?);
   (va + at as u64 + 7).checked_add_signed(i64::from(disp))
}

fn only<T: Ord>(mut set: BTreeSet<T>) -> Option<T> {
   set.pop_first().filter(|_| set.is_empty())
}

fn calls(img: &BinaryImage<'_>, va: u64) -> Vec<u64> {
   decode_func_at(img, va)
      .into_iter()
      .filter_map(|s| {
         match s.op {
            StepOp::Call { target } => Some(target),
            _ => None,
         }
      })
      .collect()
}

/// The opener, and the getter of the function it is given.
fn locate(
   img: &BinaryImage<'_>,
   anchors: &ProfileCardAnchors,
   all_refs: &[CodeRef],
) -> Option<(u64, u64)> {
   let type_id = only(
      all_refs
         .iter()
         .filter(|r| anchors.action.contains(&r.target_va))
         .filter_map(|r| first_movups(img.text.slice_at(r.insn_va, NAME_TO_TYPE)?, r.insn_va))
         .collect(),
   )?;
   let copies: HashSet<u64> = img
      .find_bytes_in_rodata(img.read_va(type_id, 16)?)
      .into_iter()
      .collect();
   let registers: BTreeSet<(u64, u64)> = crate::locate::find_code_refs(img, &copies)
      .into_iter()
      .filter_map(|r| img.find_function(r.insn_va))
      .filter_map(|f| {
         let closure = find_closure_vtable(img, f.start, HANDLER_SIZE..=HANDLER_SIZE)?;
         Some((f.start, closure))
      })
      .collect();
   let (register, closure) = only(registers)?;
   let getter = *calls(img, register).first()?;
   let handler = img.read_ptr(closure + 0x20)?;
   let opener = only(
      calls(img, handler)
         .into_iter()
         .filter(|va| find_closure_vtable(img, *va, DEFERRED_SIZE..=DEFERRED_SIZE).is_some())
         .collect(),
   )?;
   Some((opener, getter))
}

pub(crate) fn populate_profile_card(
   img: &BinaryImage<'_>,
   anchors: &ProfileCardAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   if let Some((opener, getter)) = locate(img, anchors, all_refs) {
      out.open_profile_card_rva = Some(img.va_to_rva(opener));
      out.profile_card_fn_rva = Some(img.va_to_rva(getter));
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_the_address_of_the_type() {
      let mut code = vec![0x48, 0x89, 0x08, 0x0F, 0x10, 0x05];
      code.extend(0x100i32.to_le_bytes());
      assert_eq!(first_movups(&code, 0x1000), Some(0x1000 + 10 + 0x100));
      assert_eq!(first_movups(&code[..8], 0x1000), None);
      assert_eq!(first_movups(&[0x90; 16], 0x1000), None);
   }

   #[test]
   fn more_than_one_match_is_none() {
      assert_eq!(only(BTreeSet::from([1])), Some(1));
      assert_eq!(only(BTreeSet::from([1, 2])), None);
      assert_eq!(only(BTreeSet::<u64>::new()), None);
   }
}
