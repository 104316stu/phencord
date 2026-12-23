//! Locates Discord's `MESSAGE_DELETE` Gateway handler on Windows `x86_64`.
//!
//! Handlers are listed in static tables of `{name_ptr, name_len, fn}` entries.
//! `MESSAGE_DELETE` and `MESSAGE_DELETE_BULK` share one function:
//! `handler(sret, state, event: &{name, payload}, out: &mut Vec<_>) -> sret`.
//! It borrows `event`, and on success writes only `-2` to `*sret`.

use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
};

const SINGLE: &[u8] = b"MESSAGE_DELETE";
const BULK: &[u8] = b"MESSAGE_DELETE_BULK";
const ENTRY: u64 = 24;
/// `mov rax, [r8+0x10]; mov rcx, [r8+0x18]`: reads the borrowed payload slice.
const READS_PAYLOAD: &[u8] = &[0x49, 0x8B, 0x40, 0x10, 0x49, 0x8B, 0x48, 0x18];
/// `mov qword ptr [rsi], -2`: the success result.
const WRITES_OK: &[u8] = &[0x48, 0xC7, 0x06, 0xFE, 0xFF, 0xFF, 0xFF];
const PROLOGUE_LEN: usize = 0x80;
/// `cmp [rax-0x30], rsi`, `[rax-0x18]`, `[rax]`, `[rax+0x18]`: the search for a
/// message id in a list, unrolled four times.
const FINDS_ID: [&[u8]; 4] = [
   &[0x48, 0x39, 0x70, 0xD0],
   &[0x48, 0x39, 0x70, 0xE8],
   &[0x48, 0x39, 0x30],
   &[0x48, 0x39, 0x70, 0x18],
];
const FINDS_ID_LEN: usize = 0xC0;

/// RVA of the handler, only if every table agrees on it and its code matches
/// the expected ABI.
pub(super) fn locate(img: &BinaryImage<'_>) -> Option<u64> {
   if img.arch != Arch::X64 || img.format != BinaryFormat::Pe {
      return None;
   }
   let mut handler = None;
   for sec in img.rodata.iter().chain(&img.data) {
      let (words, _) = sec.bytes.as_chunks::<8>();
      for (i, word) in words.iter().enumerate() {
         if *word != (SINGLE.len() as u64).to_le_bytes() || i == 0 {
            continue;
         }
         let entry = sec.va + 8 * (i as u64 - 1);
         let Some(func) = entry_handler(img, entry) else {
            continue;
         };
         if handler.is_some_and(|known| known != func) {
            return None;
         }
         handler = Some(func);
      }
   }
   let func = handler?;
   let range = img.find_function(func).filter(|r| r.start == func)?;
   let code = img.read_va(func, usize::try_from(range.end - range.start).ok()?)?;
   let reads_payload = memchr::memmem::find(code.get(..PROLOGUE_LEN)?, READS_PAYLOAD).is_some();
   let ok_writes = memchr::memmem::find_iter(code, WRITES_OK).count();
   (reads_payload && ok_writes == 1).then(|| img.va_to_rva(func))
}

/// RVA of `remove(channel, message_id) -> bool`, which takes a message out of a
/// loaded channel. The handler at `handler_rva` calls it, and so does the queue
/// of the account's own deletes. `None` unless exactly one callee matches.
pub(super) fn locate_remove(img: &BinaryImage<'_>, handler_rva: u64) -> Option<u64> {
   let start = img.rva_to_live(handler_rva) as u64;
   let range = img.find_function(start)?;
   let code = img.read_va(start, usize::try_from(range.end - start).ok()?)?;
   let mut found = None;
   for at in memchr::memchr_iter(0xE8, code) {
      let Some(rel) = code.get(at + 1..at + 5) else {
         break;
      };
      let rel = i32::from_le_bytes(rel.try_into().ok()?);
      let target = (start + at as u64 + 5).wrapping_add_signed(i64::from(rel));
      let is_start = img.find_function(target).is_some_and(|r| r.start == target);
      if !is_start || found == Some(target) {
         continue;
      }
      let finds_id = img.read_va(target, FINDS_ID_LEN).is_some_and(|c| {
         FINDS_ID
            .iter()
            .all(|p| memchr::memmem::find(c, p).is_some())
      });
      if finds_id && found.replace(target).is_some() {
         return None;
      }
   }
   found.map(|va| img.va_to_rva(va))
}

/// The function of the `MESSAGE_DELETE` entry at `entry`, if the entry after it
/// is `MESSAGE_DELETE_BULK` with the same function.
fn entry_handler(img: &BinaryImage<'_>, entry: u64) -> Option<u64> {
   let named = |at: u64, name: &[u8]| {
      let is_name = img.read_u64(at + 8)? == name.len() as u64
         && img.read_va(img.read_ptr(at)?, name.len())? == name;
      is_name.then(|| img.read_ptr(at + 16)).flatten()
   };
   let func = named(entry, SINGLE)?;
   (named(entry + ENTRY, BULK)? == func).then_some(func)
}
