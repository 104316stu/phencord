//! Locates how Discord loads a page of messages (Windows `x86_64`):
//! - `poll(out, future: &mut PageRequest, cx)` asks for
//!   `/channels/<id>/messages` and, in the call in which the answer is there,
//!   reads it. Its future starts with which part of the channel is wanted, and
//!   keeps that until the end.
//! - `parse(sret, body: &StrRead) -> sret` makes the messages of the JSON.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   func_decode::{
      Step,
      StepOp,
      arg1_reg,
      decode_func,
      func_calls,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
};

/// The names of the parameters and the path, as the compiler joined them.
const TEXTS: &[u8] = b"limitpreloadbeforeafteraround\n/channels/\xc0\t/messages\x00";
const LIMIT: u64 = 0;
const PRELOAD: u64 = 5;
const BEFORE: u64 = 12;
const AFTER: u64 = 18;
const AROUND: u64 = 23;
const PATH: u64 = 29;
const ALL: [u64; 6] = [LIMIT, PRELOAD, BEFORE, AFTER, AROUND, PATH];

/// In the future: which part, the message it is about, and the channel.
pub const PAGE_PART_OFF: usize = 0;
pub const PAGE_ANCHOR_OFF: usize = 8;
pub const PAGE_CHANNEL_OFF: usize = 0x18;
/// From the state of the future to the number of messages asked for.
pub const PAGE_LIMIT_FROM_STATE: usize = 1;

const POLL_SIZE: std::ops::RangeInclusive<u64> = 0x300..=0x1000;
const CALLBACK_SIZE: std::ops::RangeInclusive<u64> = 0x40..=0x100;
const PARSE_SIZE: std::ops::RangeInclusive<u64> = 0x80..=0x200;
const STATE_RANGE: std::ops::RangeInclusive<i64> = 0x100..=0x1000;

/// Makes `StrRead { text, len, 0, 0, text, len }` on the stack and passes it
/// second.
const MAKES_READ: &[u8] = &[
   0x48, 0x89, 0x44, 0x24, 0x20, // mov [rsp+0x20], rax
   0x48, 0x89, 0x4C, 0x24, 0x28, // mov [rsp+0x28], rcx
   0x0F, 0x57, 0xC0, // xorps xmm0, xmm0
   0x0F, 0x11, 0x44, 0x24, 0x30, // movups [rsp+0x30], xmm0
   0x48, 0x89, 0x44, 0x24, 0x40, // mov [rsp+0x40], rax
   0x48, 0x89, 0x4C, 0x24, 0x48, // mov [rsp+0x48], rcx
   0x48, 0x8D, 0x54, 0x24, 0x20, // lea rdx, [rsp+0x20]
   0x48, 0x89, 0xF1, // mov rcx, rsi
   0xE8,
];
/// `movups xmm0, [rdx]`, `xmm1, [rdx+0x10]`, `xmm2, [rdx+0x20]`: copies it.
const COPIES_READ: &[u8] = &[
   0x0F, 0x10, 0x02, 0x0F, 0x10, 0x4A, 0x10, 0x0F, 0x10, 0x52, 0x20,
];
const COPIES_WITHIN: usize = 0x40;
/// `mov [rsi+8], rax` and `mov qword [rsi], -1`: how it says that it failed,
/// with the result in `rsi`.
const FAILS: &[u8] = &[
   0x48, 0x89, 0x46, 0x08, 0x48, 0xC7, 0x06, 0xFF, 0xFF, 0xFF, 0xFF,
];
/// First word of a result that is an error.
pub const PAGE_PARSE_FAILED: u64 = u64::MAX;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagePageSigs {
   pub poll_rva:  u64,
   pub parse_rva: u64,
   /// Of the state in the future: 0 before the first call, 3 while it waits.
   pub state_off: usize,
}

pub(crate) struct MessagePageAnchors {
   /// Where [`TEXTS`] stands; every crate that uses the path has a copy.
   texts: Vec<u64>,
}

impl MessagePageAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      let texts = if img.arch == Arch::X64 && img.format == BinaryFormat::Pe {
         img.find_bytes_in_rodata(TEXTS)
      } else {
         Vec::new()
      };
      Self { texts }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      for &text in &self.texts {
         out.extend(ALL.map(|off| text + off));
      }
   }
}

/// `None` unless exactly one function that starts as expected names all the
/// parameters.
pub(crate) fn locate_message_page(
   img: &BinaryImage<'_>,
   anchors: &MessagePageAnchors,
   all_refs: &[CodeRef],
) -> Option<MessagePageSigs> {
   let mut found = None;
   for &text in &anchors.texts {
      let mut named: BTreeMap<(u64, u64), BTreeSet<u64>> = BTreeMap::new();
      let all = text..=text + PATH;
      for r in all_refs.iter().filter(|r| all.contains(&r.target_va)) {
         if let Some(f) = img.find_function(r.insn_va) {
            let names = named.entry((f.start, f.end)).or_default();
            names.insert(r.target_va - text);
         }
      }
      for (func, names) in named {
         let has_all = ALL.iter().all(|off| names.contains(off));
         let Some(sigs) = has_all.then(|| request(img, func, text)).flatten() else {
            continue;
         };
         if found.replace(sigs).is_some() {
            return None;
         }
      }
   }
   found
}

fn request(img: &BinaryImage<'_>, func: (u64, u64), text: u64) -> Option<MessagePageSigs> {
   if !POLL_SIZE.contains(&(func.1 - func.0)) {
      return None;
   }
   let steps = decode_func(img, func.0, func.1);
   let state_off = reads_future(img, &steps, text)?;
   if !steps
      .iter()
      .any(|s| is_part_table(img, func, &steps, text, s))
   {
      return None;
   }
   let callbacks: BTreeSet<u64> = steps
      .iter()
      .filter_map(|s| {
         match s.op {
            StepOp::Addr { target, .. } if img.text.contains_va(target) => Some(target),
            _ => None,
         }
      })
      .collect();
   let mut parse = callbacks.into_iter().filter_map(|f| parser_of(img, f));
   let parse_rva = img.va_to_rva(parse.next().filter(|_| parse.next().is_none())?);
   Some(MessagePageSigs {
      poll_rva: img.va_to_rva(func.0),
      parse_rva,
      state_off,
   })
}

/// Where the state is, if the function reads the fields of the future where
/// they are expected before it names a parameter.
fn reads_future(img: &BinaryImage<'_>, steps: &[Step], text: u64) -> Option<usize> {
   let future = arg1_reg(img);
   let names_limit = |s: &Step| matches!(s.op, StepOp::Addr { target, .. } if target == text);
   let start = &steps[..steps.iter().position(names_limit)?];
   let reads = |off: i64, bytes: u8| {
      start.iter().any(|s| {
         matches!(s.op, StepOp::Load { base, offset, size, .. }
            if base == future && offset == off && size == bytes)
      })
   };
   let state = start.iter().find_map(|s| {
      match s.op {
         StepOp::Load {
            base,
            offset,
            size: 1,
            ..
         } if base == future => Some(offset),
         _ => None,
      }
   })?;
   let known = STATE_RANGE.contains(&state)
      && reads(PAGE_PART_OFF as i64, 8)
      && reads(PAGE_ANCHOR_OFF as i64, 8)
      && reads(PAGE_CHANNEL_OFF as i64, 8)
      && reads(state + PAGE_LIMIT_FROM_STATE as i64, 1);
   known.then_some(state as usize)
}

/// Whether `step` names the jump table for the wanted part, in the order
/// latest, before, after, around.
fn is_part_table(
   img: &BinaryImage<'_>,
   func: (u64, u64),
   steps: &[Step],
   text: u64,
   step: &Step,
) -> bool {
   let StepOp::Addr { target: table, .. } = step.op else {
      return false;
   };
   let first_name = |from: u64| {
      steps.iter().filter(|s| s.va >= from).find_map(|s| {
         match s.op {
            StepOp::Addr { target, .. } if (text..text + PATH).contains(&target) => {
               Some(target - text)
            },
            _ => None,
         }
      })
   };
   (1..).zip([BEFORE, AFTER, AROUND]).all(|(part, name)| {
      let entry = img.read_u32(table + 4 * part);
      let code = entry.map(|rel| table.wrapping_add_signed(i64::from(rel as i32)));
      code.is_some_and(|code| (func.0..func.1).contains(&code) && first_name(code) == Some(name))
   })
}

/// The function that makes the messages, if the one at `callback` gives it the
/// body of an answer.
fn parser_of(img: &BinaryImage<'_>, callback: u64) -> Option<u64> {
   let code = |start: u64, sizes: std::ops::RangeInclusive<u64>| {
      let range = img.find_function(start).filter(|r| r.start == start)?;
      let size = range.end - range.start;
      sizes
         .contains(&size)
         .then(|| img.read_va(start, size as usize))?
   };
   let own = code(callback, CALLBACK_SIZE)?;
   let made = memchr::memmem::find(own, MAKES_READ)?;
   let call = callback + (made + MAKES_READ.len() - 1) as u64;
   let end = callback + own.len() as u64;
   let calls = func_calls(img, callback, end);
   let &(_, parse) = calls.iter().find(|&&(at, _)| at == call)?;
   let parser = code(parse, PARSE_SIZE)?;
   memchr::memmem::find(parser.get(..COPIES_WITHIN)?, COPIES_READ)?;
   memchr::memmem::find(parser, FAILS)?;
   (calls.len() == 2).then_some(parse)
}

#[cfg(all(test, any(target_arch = "x86_64", feature = "all-targets")))]
#[path = "message_page_tests.rs"]
mod tests;
