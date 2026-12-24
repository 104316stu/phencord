//! Locates what `pinDms` changes in the list of direct messages (Windows
//! `x86_64`):
//! - `dm_list_ids_rva` hands the ids of the list to everything that shows it or
//!   walks through it. It is the only function that names the model of the
//!   order and returns a slice.
//! - `dm_menu_rows_rva` collects the rows for the menu of a direct message. The
//!   one for Discord's own "Pin" carries what `is_pinned` answered.
//! - `group_dm_menu_rva` builds the menu of a group.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   composer_decode::{
      Func,
      size,
   },
   find_location_slots_by_suffix,
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_part2::{
      owner_funcs_all,
      unique_owner_all,
   },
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
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
};

const ORDER_MODEL: &[u8] = b"discord_desktop_shared::selectors::Model<libdiscord::selector_router::Of<libdiscord_channels::selectors::DmListOrder>>";
const DM_MENU_RS: &[u8] = b"dm_user_menu.rs";
const GROUP_MENU_RS: &[u8] = b"menus\\group_dm.rs";

const RAX: u8 = 0;
const RDX: u8 = 2;

/// `0xBF` on `2.0.102170`.
const LIST_IDS_MAX_SIZE: u64 = 0x180;
/// A model lies behind the header and the memo of its entity.
const MIN_MODEL_OFF: i64 = 0x100;
/// `is_pinned` asks for the flags of the channel and keeps one bit of them.
const IS_PINNED_MAX_SIZE: u64 = 0x40;
/// `shr eax, 11; and eax, 1`
const PINNED_BIT: [u8; 6] = [0xC1, 0xE8, 0x0B, 0x83, 0xE0, 0x01];
/// Steps between a call and what is done with its arguments or answer.
const NEAR_CALL: usize = 6;
/// Kinds of rows, 26 on `2.0.102170`.
const MAX_ROW_TAG: u64 = 0x40;

/// Texts and `core::panic::Location` slots only the wanted functions name.
pub(crate) struct DmPinAnchors {
   order_model:   HashSet<u64>,
   dm_menu_rs:    HashSet<u64>,
   group_menu_rs: HashSet<u64>,
}

impl DmPinAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      if img.arch != Arch::X64 || img.format != BinaryFormat::Pe {
         return Self {
            order_model:   HashSet::new(),
            dm_menu_rs:    HashSet::new(),
            group_menu_rs: HashSet::new(),
         };
      }
      Self {
         order_model:   direct_and_slots(img, ORDER_MODEL),
         dm_menu_rs:    find_location_slots_by_suffix(img, DM_MENU_RS),
         group_menu_rs: find_location_slots_by_suffix(img, GROUP_MENU_RS),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.order_model);
      out.extend(&self.dm_menu_rs);
      out.extend(&self.group_menu_rs);
   }
}

pub(crate) fn populate_dm_pins(
   img: &BinaryImage<'_>,
   anchors: &DmPinAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   out.dm_list_ids_rva = locate_list_ids(img, anchors, all_refs).map(|f| img.va_to_rva(f.0));
   let Some((rows, tag, is_pinned)) = locate_menu_rows(img, anchors, all_refs) else {
      return;
   };
   out.dm_menu_rows_rva = Some(img.va_to_rva(rows.0));
   out.dm_menu_pin_tag = Some(tag);
   out.group_dm_menu_rva =
      locate_group_menu(img, anchors, all_refs, is_pinned).map(|f| img.va_to_rva(f.0));
}

/// `ids(&workspace, &app) -> &[Id]`
fn locate_list_ids(
   img: &BinaryImage<'_>,
   anchors: &DmPinAnchors,
   all_refs: &[CodeRef],
) -> Option<Func> {
   let mut found = owner_funcs_all(img, all_refs, &[&anchors.order_model])
      .into_iter()
      .filter(|&f| size(f) <= LIST_IDS_MAX_SIZE && returns_ids(&decode_func(img, f.0, f.1)));
   found.next().filter(|_| found.next().is_none())
}

/// Reads the pointer and the length of a `Vec` behind two `Arc`s into the two
/// registers of a returned slice.
fn returns_ids(steps: &[Step]) -> bool {
   let loads: Vec<(u8, u8, i64)> = steps
      .iter()
      .filter_map(|step| {
         match step.op {
            StepOp::Load {
               reg,
               base,
               offset,
               size: 8,
            } => Some((reg, base, offset)),
            _ => None,
         }
      })
      .collect();
   loads.windows(4).any(|w| {
      let [
         (model, _, model_off),
         (list, list_base, 0x10),
         (RAX, ptr_base, 0x18),
         (RDX, len_base, 0x20),
      ] = w
      else {
         return false;
      };
      *model_off >= MIN_MODEL_OFF && list_base == model && ptr_base == list && len_base == list
   })
}

/// `rows(&client, &(user, channel, ..), bool) -> (Vec<Row>, ..)`, with the tag
/// of the row for "Pin" and the address of `is_pinned`.
fn locate_menu_rows(
   img: &BinaryImage<'_>,
   anchors: &DmPinAnchors,
   all_refs: &[CodeRef],
) -> Option<(Func, usize, u64)> {
   let rows = unique_owner_all(img, all_refs, &[&anchors.dm_menu_rs])?;
   let steps = decode_func(img, rows.0, rows.1);
   // The second of the ids, kept in a register before anything is called.
   let channel = steps
      .iter()
      .take_while(|step| !matches!(step.op, StepOp::Call { .. }))
      .find_map(|step| {
         match step.op {
            StepOp::Load {
               reg,
               base,
               offset: 8,
               size: 8,
            } if base == arg2_reg(img) => Some(reg),
            _ => None,
         }
      })?;
   let mut pins = steps.iter().enumerate().filter_map(|(at, step)| {
      let StepOp::Call { target } = step.op else {
         return None;
      };
      let asks_for_channel = passes(&steps[..at], arg1_reg(img), channel);
      (asks_for_channel && is_pinned(img, target))
         .then(|| Some((row_tag(&steps[at + 1..])?, target)))
         .flatten()
   });
   let (tag, asked) = pins.next().filter(|_| pins.next().is_none())?;
   Some((rows, tag, asked))
}

/// Whether `from` goes into the argument `to` of the call right after `steps`.
fn passes(steps: &[Step], to: u8, from: u8) -> bool {
   steps
      .iter()
      .rev()
      .take(NEAR_CALL)
      .take_while(|step| !matches!(step.op, StepOp::Call { .. }))
      .any(|step| matches!(step.op, StepOp::MovReg { rd, rm } if rd == to && rm == from))
}

fn is_pinned(img: &BinaryImage<'_>, target: u64) -> bool {
   let Some(f) = img.find_function(target).filter(|f| f.start == target) else {
      return false;
   };
   let len = f.end - f.start;
   len <= IS_PINNED_MAX_SIZE
      && img
         .text
         .slice_at(f.start, len as usize)
         .is_some_and(|code| code.windows(PINNED_BIT.len()).any(|w| w == PINNED_BIT))
}

/// The row is a tag in its first byte and the answer in the second.
fn row_tag(steps: &[Step]) -> Option<usize> {
   let near = &steps[..steps.len().min(NEAR_CALL)];
   near.windows(2).find_map(|w| {
      let StepOp::Store {
         base,
         offset,
         size: 1,
         imm: Some(tag),
         ..
      } = w[0].op
      else {
         return None;
      };
      let StepOp::Store {
         reg: Some(RAX),
         base: second_base,
         offset: second,
         size: 1,
         ..
      } = w[1].op
      else {
         return None;
      };
      (tag <= MAX_ROW_TAG && second_base == base && second == offset + 1)
         .then(|| usize::try_from(tag).ok())
         .flatten()
   })
}

/// `menu(channel, &app) -> Vec<MenuItem>`, the only function of its file that
/// has another one build the row for "Pin" of that channel.
fn locate_group_menu(
   img: &BinaryImage<'_>,
   anchors: &DmPinAnchors,
   all_refs: &[CodeRef],
   is_pinned: u64,
) -> Option<Func> {
   let mut found = owner_funcs_all(img, all_refs, &[&anchors.group_menu_rs])
      .into_iter()
      .filter(|&f| builds_pin_row(img, f, is_pinned));
   found.next().filter(|_| found.next().is_none())
}

fn builds_pin_row(img: &BinaryImage<'_>, menu: Func, is_pinned: u64) -> bool {
   let steps = decode_func(img, menu.0, menu.1);
   let kept = |arg: u8| {
      steps
         .iter()
         .take_while(
            |step| !matches!(step.op, StepOp::Call { target } if !is_stack_probe(img, target)),
         )
         .find_map(|step| {
            match step.op {
               StepOp::MovReg { rd, rm } if rm == arg => Some(rd),
               _ => None,
            }
         })
   };
   let (Some(_), Some(channel)) = (kept(arg0_reg(img)), kept(arg1_reg(img))) else {
      return false;
   };
   steps.iter().enumerate().any(|(at, step)| {
      let StepOp::Call { target } = step.op else {
         return false;
      };
      passes(&steps[..at], arg2_reg(img), channel)
         && img.find_function(target).is_some_and(|f| {
            f.start == target
               && decode_func(img, f.start, f.end)
                  .iter()
                  .any(|inner| matches!(inner.op, StepOp::Call { target } if target == is_pinned))
         })
   })
}

/// A large frame starts with a call of `__chkstk`, which changes no argument.
/// It compares with the end of the stack in `gs:[10h]`.
fn is_stack_probe(img: &BinaryImage<'_>, target: u64) -> bool {
   const STACK_LIMIT: [u8; 9] = [0x65, 0x4C, 0x8B, 0x1C, 0x25, 0x10, 0x00, 0x00, 0x00];
   img.text
      .slice_at(target, 0x40)
      .is_some_and(|code| code.windows(STACK_LIMIT.len()).any(|w| w == STACK_LIMIT))
}
