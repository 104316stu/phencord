//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) locators of
//! the pickers the message box opens since `2.0.102043`. They live in a crate
//! of their own, `discord-desktop-expression-picker-view`:
//! - `gif_view_new_rva` builds the GIF picker, one byte of it is the page it
//!   starts on (`BetterGifPicker`)
//! - `gif_view_load_rva` fills this page
//! - `emoji_view_new_rva` builds the emoji picker, one byte of it is the "Super
//!   Reactions" switch (`SuperReactionTweaks`)
//! - `emoji_view_sends_burst_rva` tells whether a pick in it goes out as a
//!   Super Reaction, which takes the switch and Nitro
//!
//! Older builds have neither, there the pickers of `wave3` and
//! `composer_hooks` are the ones on screen.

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
   expression_view_decode::{
      byte_reads,
      keeps_three_args,
      passes_none_query,
      reads_only_arg0,
      saves_sret,
      writes_reg,
   },
   wave3::Wave3HookSigs,
   wave3b_part2::{
      location_slots_either,
      owner_funcs_all,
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
      func_calls,
      through_outlined,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

const GIF_RS: &[u8] = b"expression-picker-view/src/gif.rs";
const GIF_RS_WIN: &[u8] = b"expression-picker-view/src\\gif.rs";
const EMOJI_RS: &[u8] = b"expression-picker-view/src/legacy_emoji.rs";
const EMOJI_RS_WIN: &[u8] = b"expression-picker-view/src\\legacy_emoji.rs";
/// The hint in the search box, chosen by what the picker is for and by its
/// "Super Reactions" switch.
const SUPER_REACTION_HINT: &[u8] = b"SEARCH_FOR_SUPER_REACTION";

const NEW_SIZE_RANGE: RangeInclusive<u64> = 0x200..=0x4000;
/// `0xD8..=0xFB` on `2.0.102043`, the older pickers have it inside functions of
/// `0x32C` and more.
const HINT_SIZE_RANGE: RangeInclusive<u64> = 0x80..=0x200;
/// `0x3D..=0x50` on `2.0.102043`.
const SENDS_BURST_MAX_SIZE: u64 = 0x80;
const VIEW_LEN_RANGE: RangeInclusive<u64> = 0x200..=0x4000;
/// The bytes wanted here are the last fields of both pickers.
const VIEW_TAIL_MAX: u64 = 0x10;
/// The GIF picker starts on its home page with this value.
const GIF_HOME_PAGE: u64 = 0xFF;
/// The byte in front of the page, written together with it.
const GIF_BEFORE_PAGE_MAX: u64 = 0x0F;
/// What the emoji picker is for comes early in it, the switch comes late.
const EMOJI_INTENTION_MAX: usize = 0x400;

pub(crate) struct ExpressionViewAnchors {
   gif_rs:   HashSet<u64>,
   emoji_rs: HashSet<u64>,
   hint:     HashSet<u64>,
}

impl ExpressionViewAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         gif_rs:   location_slots_either(img, GIF_RS, GIF_RS_WIN),
         emoji_rs: location_slots_either(img, EMOJI_RS, EMOJI_RS_WIN),
         hint:     img
            .find_bytes_in_rodata(SUPER_REACTION_HINT)
            .into_iter()
            .collect(),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.gif_rs);
      out.extend(&self.emoji_rs);
      out.extend(&self.hint);
   }
}

pub(crate) fn populate_expression_view(
   img: &BinaryImage<'_>,
   anchors: &ExpressionViewAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   if let Some((new, len, page)) = locate_gif_view(img, anchors, all_refs) {
      out.gif_view_new_rva = Some(img.va_to_rva(new.0));
      out.gif_view_load_rva =
         locate_gif_load(img, anchors, all_refs, new).map(|load| img.va_to_rva(load.0));
      out.gif_view_struct_len = Some(len);
      out.gif_view_page_off = Some(page);
   }
   if let Some((new, len, tail)) = locate_emoji_view(img, anchors, all_refs) {
      out.emoji_view_new_rva = Some(img.va_to_rva(new.0));
      out.emoji_view_sends_burst_rva =
         locate_sends_burst(img, anchors, all_refs, tail.burst).map(|sends| img.va_to_rva(sends.0));
      out.emoji_view_struct_len = Some(len);
      out.emoji_view_intention_off = Some(tail.intention);
      out.emoji_view_burst_off = Some(tail.burst);
   }
}

/// The only `sret` function of `gif.rs` that writes the home page into a
/// picker and copies a picker which ends right behind this byte.
fn locate_gif_view(
   img: &BinaryImage<'_>,
   anchors: &ExpressionViewAnchors,
   all_refs: &[CodeRef],
) -> Option<(Func, usize, usize)> {
   let mut found = BTreeSet::new();
   for f in owner_funcs_all(img, all_refs, &[&anchors.gif_rs]) {
      if !NEW_SIZE_RANGE.contains(&size(f)) {
         continue;
      }
      let steps = decode_func(img, f.0, f.1);
      if !saves_sret(img, &steps) {
         continue;
      }
      let lens = copied_lens(img, f, &steps);
      for page in home_page_writes(&steps) {
         for &len in lens.iter().filter(|&&len| ends_with(len, page)) {
            found.insert((f, len as usize, page as usize));
         }
      }
   }
   only(found)
}

/// `load(&mut picker, Option<Query>, cx)` asks for the GIFs of the page on
/// screen. The constructor calls it with `None` (`-1`) for the query, and the
/// callee saves all three arguments and spans at least two locations of
/// `gif.rs`.
fn locate_gif_load(
   img: &BinaryImage<'_>,
   anchors: &ExpressionViewAnchors,
   all_refs: &[CodeRef],
   new: Func,
) -> Option<Func> {
   let new_steps = decode_func(img, new.0, new.1);
   let called_with_none: HashSet<u64> = new_steps
      .iter()
      .enumerate()
      .filter_map(|(idx, step)| {
         let StepOp::Call { target } = step.op else {
            return None;
         };
         passes_none_query(img, &new_steps[..idx]).then(|| through_outlined(img, target))
      })
      .collect();
   let places = |f: Func| {
      all_refs
         .iter()
         .filter(|at| (f.0..f.1).contains(&at.insn_va) && anchors.gif_rs.contains(&at.target_va))
         .map(|at| at.target_va)
         .collect::<BTreeSet<_>>()
         .len()
   };
   unique(
      owner_funcs_all(img, all_refs, &[&anchors.gif_rs])
         .into_iter()
         .filter(|&f| called_with_none.contains(&f.0) && places(f) >= 2 && keeps_three_args(img, f))
         .collect(),
   )
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct EmojiTail {
   intention: usize,
   burst:     usize,
}

/// The hint in the search box tells where the switch is, the constructor is the
/// only `sret` function of `legacy_emoji.rs` that copies a picker ending there.
fn locate_emoji_view(
   img: &BinaryImage<'_>,
   anchors: &ExpressionViewAnchors,
   all_refs: &[CodeRef],
) -> Option<(Func, usize, EmojiTail)> {
   let hint = unique(
      owner_funcs_all(img, all_refs, &[&anchors.hint])
         .into_iter()
         .filter(|&f| HINT_SIZE_RANGE.contains(&size(f)))
         .collect(),
   )?;
   let tail = decode_hint(img, hint)?;
   let mut found = BTreeSet::new();
   for f in owner_funcs_all(img, all_refs, &[&anchors.emoji_rs]) {
      if !NEW_SIZE_RANGE.contains(&size(f)) {
         continue;
      }
      let steps = decode_func(img, f.0, f.1);
      if !saves_sret(img, &steps) {
         continue;
      }
      for len in copied_lens(img, f, &steps) {
         if ends_with(len, tail.burst as u64) {
            found.insert((f, len as usize, tail));
         }
      }
   }
   only(found)
}

/// `sends_burst(&picker) -> bool` asks the switch first, then the account. The
/// picker calls it for every pick, and it is the only such read-only 1-arg
/// helper.
fn locate_sends_burst(
   img: &BinaryImage<'_>,
   anchors: &ExpressionViewAnchors,
   all_refs: &[CodeRef],
   burst: usize,
) -> Option<Func> {
   let mut called = BTreeSet::new();
   for f in owner_funcs_all(img, all_refs, &[&anchors.emoji_rs]) {
      called.extend(func_calls(img, f.0, f.1).into_iter().map(|(_, to)| to));
   }
   unique(
      called
         .into_iter()
         .filter_map(|va| img.find_function(va).filter(|fr| fr.start == va))
         .map(|fr| (fr.start, fr.end))
         .filter(|&f| looks_like_sends_burst(img, f, burst))
         .collect(),
   )
}

fn looks_like_sends_burst(img: &BinaryImage<'_>, f: Func, burst: usize) -> bool {
   if size(f) > SENDS_BURST_MAX_SIZE {
      return false;
   }
   let steps = decode_func(img, f.0, f.1);
   let has_branch = steps
      .iter()
      .any(|step| matches!(step.op, StepOp::CondBranch { .. }));
   let has_ret = steps.iter().any(|step| matches!(step.op, StepOp::Ret));
   has_branch
      && has_ret
      && byte_reads(img, &steps, arg0_reg(img)) == [burst]
      && reads_only_arg0(img, &steps)
}

fn only<T: Ord>(found: BTreeSet<T>) -> Option<T> {
   (found.len() == 1)
      .then(|| found.into_iter().next())
      .flatten()
}

fn ends_with(len: u64, field: u64) -> bool {
   len > field && len - field <= VIEW_TAIL_MAX
}

const COPY_CALL_LOOKAHEAD: usize = 8;

/// Lengths given to `memcpy` as its third argument right before a direct,
/// indirect, or external tail-call jump.
fn copied_lens(img: &BinaryImage<'_>, f: Func, steps: &[Step]) -> BTreeSet<u64> {
   let len_reg = arg2_reg(img);
   let mut lens = BTreeSet::new();
   for (idx, step) in steps.iter().enumerate() {
      let StepOp::MovImm { reg, value } = step.op else {
         continue;
      };
      if reg != len_reg || !VIEW_LEN_RANGE.contains(&value) || !value.is_multiple_of(8) {
         continue;
      }
      for next in steps[idx + 1..].iter().take(COPY_CALL_LOOKAHEAD) {
         match next.op {
            StepOp::Call { .. } | StepOp::IndirectBranch => {
               lens.insert(value);
               break;
            },
            StepOp::Jump { target } if !(f.0..f.1).contains(&target) => {
               lens.insert(value);
               break;
            },
            StepOp::Jump { .. } | StepOp::Ret => break,
            _ if writes_reg(img, next, len_reg) => break,
            _ => {},
         }
      }
   }
   lens
}

/// Offsets of the page byte in `mov word [picker + off - 1], 0xFF01`. On arm64
/// the address and the value come in two steps right before the store.
fn home_page_writes(steps: &[Step]) -> BTreeSet<u64> {
   let is_home = |value: u64| value >> 8 == GIF_HOME_PAGE && (value & 0xFF) <= GIF_BEFORE_PAGE_MAX;
   let mut out = BTreeSet::new();
   for (idx, step) in steps.iter().enumerate() {
      let before = match step.op {
         StepOp::Store {
            offset,
            size: 2,
            imm: Some(value),
            ..
         } if is_home(value) => Some(offset),
         StepOp::MovImm { value, .. } if is_home(value) => {
            steps[..idx].iter().rev().take(3).find_map(|prev| {
               match prev.op {
                  StepOp::AddImm { rd, rn, imm } if rd != rn => Some(imm),
                  _ => None,
               }
            })
         },
         _ => None,
      };
      if let Some(offset) = before.and_then(|offset| u64::try_from(offset).ok()) {
         out.insert(offset + 1);
      }
   }
   out
}

/// `hint(sret; &picker)` first asks what the picker is for, then how its switch
/// stands. Both are single bytes of its only argument.
fn decode_hint(img: &BinaryImage<'_>, f: Func) -> Option<EmojiTail> {
   let picker = match img.arch {
      Arch::Arm64 => arg0_reg(img),
      Arch::X64 => arg1_reg(img),
   };
   let &[intention, burst] = &byte_reads(img, &decode_func(img, f.0, f.1), picker)[..] else {
      return None;
   };
   (0 < intention && intention < EMOJI_INTENTION_MAX && burst > EMOJI_INTENTION_MAX)
      .then_some(EmojiTail { intention, burst })
}
