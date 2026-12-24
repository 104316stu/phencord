//! Locates how Discord turns the text of a message into what it draws, for the
//! old versions of `messageLogger` (Windows `x86_64`):
//! - two functions prepare a row of the chat. Each asks one of
//!   `edit_reuse_rvas` for the row of before, then calls `edit_prepare_rva`
//!   and, for some rows, `edit_lower_rva`.
//! - those two read the text through `edit_parse_rva`.
//! - `edit_note_rva` adds a piece of text that has something about it, as a
//!   time has its tooltip.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeSet,
      HashSet,
   },
   ops::Range,
};

use memchr::memmem;

use super::wave3::Wave3HookSigs;
use crate::{
   func_decode::func_calls,
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
   },
};

/// In a message: its id, and its text (`Arc<str>`).
pub const MESSAGE_ID_OFF: usize = 0x1E8;
/// In what `edit_parse_rva` finds a text again by: 0 for the text of a message
/// and the id of that.
pub const PARSE_KIND_OFF: usize = 0;
pub const PARSE_ID_OFF: usize = 0x60;
/// In the text `edit_note_rva` adds to, a `String`: its address and length.
pub const NOTE_TEXT_PTR_OFF: usize = 8;
pub const NOTE_TEXT_LEN_OFF: usize = 0x10;
/// The colour in the style of a piece of text, -1 for the usual one.
pub const NOTE_COLOR_OFF: usize = 0x28;
pub const NOTE_STYLE_SIZE: usize = 0x60;

/// Both rows and those that find them again compare the id of the message of
/// the row before with the new one: `mov r, [r + 0x698]; mov r, [r + 0x1F8];
/// cmp r, [r + 0x1E8]`. `None` is the byte that says which registers.
const SAME_MESSAGE: [Option<u8>; 21] = [
   None,
   Some(0x8B),
   None,
   Some(0x98),
   Some(0x06),
   Some(0),
   Some(0),
   None,
   Some(0x8B),
   None,
   Some(0xF8),
   Some(0x01),
   Some(0),
   Some(0),
   None,
   Some(0x3B),
   None,
   Some(0xE8),
   Some(0x01),
   Some(0),
   Some(0),
];
/// `mov byte ptr [rcx + 0x6F2], 1` begins `edit_lower_rva`.
const LOWER_START: &[u8] = &[0xC6, 0x81, 0xF2, 0x06, 0x00, 0x00, 0x01];
/// `mov ecx, 0x2B0` and `mov ecx, 0x2C0`: `edit_prepare_rva` copies the
/// message.
const COPY_SIZES: [&[u8]; 2] = [&[0xB9, 0xB0, 0x02, 0, 0], &[0xB9, 0xC0, 0x02, 0, 0]];
/// What the text is found again by gets the id (`mov [rcx + 0x60], rsi`) and
/// the text (`add r8, 0x1D8; mov qword ptr [rcx + 0x70], 0; mov [rcx + 0x78],
/// r8`).
const KEY_PARTS: [&[u8]; 4] = [
   &[0xC7, 0x01, 0, 0, 0, 0],
   &[0x48, 0x89, 0x71, 0x60],
   &[0x49, 0x81, 0xC0, 0xD8, 0x01, 0, 0],
   &[0x48, 0xC7, 0x41, 0x70, 0, 0, 0, 0, 0x4C, 0x89, 0x41, 0x78],
];
/// Parts of `edit_note_rva`: `mov rsi, [rcx + 0x10]` for the length before,
/// `mov rcx, [rbp + 0x50]` for what there is about the text, and copying the
/// ten words of an entry.
const NOTE_PARTS: [&[u8]; 3] = [
   &[0x48, 0x8B, 0x71, 0x10],
   &[0x48, 0x8B, 0x4D, 0x50, 0x0F, 0x10, 0x01],
   &[0xB9, 0x0A, 0, 0, 0, 0xF3, 0x48, 0xA5],
];
const MAX_NOTE_LEN: u64 = 0xC0;
const MAX_ROW_LEN: u64 = 0x4000;
const MAX_WRAPPER_LEN: u64 = 0x200;

fn code<'a>(img: &BinaryImage<'a>, f: &Range<u64>) -> &'a [u8] {
   img.text
      .slice_at(f.start, (f.end - f.start) as usize)
      .unwrap_or_default()
}

fn has_all(img: &BinaryImage<'_>, f: &Range<u64>, parts: &[&[u8]]) -> bool {
   let code = code(img, f);
   parts.iter().all(|part| memmem::find(code, part).is_some())
}

fn only<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
   let one = all.next()?;
   all.next().is_none().then_some(one)
}

/// The functions that contain `part` where `is_at` agrees.
fn functions_with(
   img: &BinaryImage<'_>,
   part: &[u8],
   is_at: impl Fn(&[u8], usize) -> bool,
) -> BTreeSet<u64> {
   let bytes = img.text.bytes;
   memmem::find_iter(bytes, part)
      .filter(|&at| is_at(bytes, at))
      .filter_map(|at| img.find_function(img.text.va + at as u64))
      .map(|f| f.start)
      .collect()
}

fn is_same_message(bytes: &[u8], at: usize) -> bool {
   // The search is for the last four bytes that are always the same.
   at.checked_sub(3)
      .and_then(|start| bytes.get(start..start + SAME_MESSAGE.len()))
      .is_some_and(|found| {
         found
            .iter()
            .zip(SAME_MESSAGE)
            .all(|(&byte, wanted)| wanted.is_none_or(|wanted| wanted == byte))
      })
}

struct Found {
   reuse:   Vec<u64>,
   prepare: u64,
   lower:   u64,
   parse:   u64,
   note:    u64,
}

fn locate(img: &BinaryImage<'_>) -> Option<Found> {
   let calls = |va: u64| {
      let f = img.find_function(va)?;
      Some(func_calls(img, f.start, f.end))
   };
   let same = functions_with(img, &[0x98, 0x06, 0, 0], is_same_message);
   let (mut reuse, mut prepare, mut lower) = (Vec::new(), BTreeSet::new(), BTreeSet::new());
   for &row in &same {
      let f = img.find_function(row)?;
      if f.end - f.start > MAX_ROW_LEN {
         continue;
      }
      let calls = calls(row)?;
      let Some(before) = calls.iter().position(|(_, to)| same.contains(to)) else {
         continue;
      };
      reuse.push(calls[before].1);
      let is_lower = |to: u64| {
         img.find_function(to).is_some_and(|f| {
            let code = code(img, &f);
            f.start == to && memmem::find(&code[..code.len().min(0x40)], LOWER_START).is_some()
         })
      };
      let is_prepare = |to: u64| {
         img.find_function(to)
            .is_some_and(|f| f.start == to && has_all(img, &f, &COPY_SIZES))
      };
      let rest = &calls[before + 1..];
      let lower_at = rest.iter().position(|&(_, to)| is_lower(to))?;
      lower.insert(rest[lower_at].1);
      prepare.insert(rest[..lower_at].iter().rev().find(|c| is_prepare(c.1))?.1);
   }
   reuse.sort_unstable();
   reuse.dedup();
   if reuse.is_empty() || reuse.len() > MAX_EDIT_ROWS {
      return None;
   }
   let (prepare, lower) = (only(prepare.into_iter())?, only(lower.into_iter())?);

   // Both read the text through small functions that first build what it is
   // found again by.
   let parse_of = |reader: u64| -> Option<BTreeSet<u64>> {
      let small: HashSet<u64> = calls(reader)?.into_iter().map(|(_, to)| to).collect();
      let mut found = BTreeSet::new();
      for to in small {
         let Some(f) = img
            .find_function(to)
            .filter(|f| f.start == to && f.end - f.start <= MAX_WRAPPER_LEN)
         else {
            continue;
         };
         let calls = func_calls(img, f.start, f.end);
         let key = calls.iter().position(|&(_, to)| {
            img.find_function(to)
               .is_some_and(|f| f.start == to && has_all(img, &f, &KEY_PARTS))
         });
         if let Some((_, parse)) = key.and_then(|key| calls.get(key + 1)) {
            found.insert(*parse);
         }
      }
      Some(found)
   };
   let parse = only(parse_of(lower)?.into_iter())?;
   if only(parse_of(prepare)?.into_iter()) != Some(parse) {
      return None;
   }

   let note = only(
      functions_with(img, NOTE_PARTS[1], |_, _| true)
         .into_iter()
         .filter(|&va| {
            img.find_function(va)
               .is_some_and(|f| f.end - f.start <= MAX_NOTE_LEN && has_all(img, &f, &NOTE_PARTS))
         }),
   )?;
   Some(Found {
      reuse,
      prepare,
      lower,
      parse,
      note,
   })
}

/// There are two on `2.0.102170`.
pub const MAX_EDIT_ROWS: usize = 2;

pub(crate) fn populate_old_edits(img: &BinaryImage<'_>, out: &mut Wave3HookSigs) {
   if img.arch != Arch::X64 || img.format != BinaryFormat::Pe {
      return;
   }
   // One without the others is of no use.
   let Some(found) = locate(img) else {
      return;
   };
   let rva = |va| img.va_to_rva(va);
   out.edit_reuse_rvas = found.reuse.into_iter().map(rva).collect();
   out.edit_prepare_rva = Some(rva(found.prepare));
   out.edit_lower_rva = Some(rva(found.lower));
   out.edit_parse_rva = Some(rva(found.parse));
   out.edit_note_rva = Some(rva(found.note));
}
