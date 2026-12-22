//! Build identity of a Discord executable: the id its linker stored, and the
//! signature cache key derived from it.
//!
//! Everything here reads the parsed image only, so a file on disk and the same
//! build mapped into a running process give the same answer.

use std::fmt::Write as _;

use sha2::{
   Digest,
   Sha256,
};

use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
};

const KEY_DOMAIN: &[u8] = b"phencord-sigkey-v2\0";
const OLD_KEY_DOMAIN: &[u8] = b"phencord-sigkey-v1\0";
/// Size of each `.text` sample that goes into the key.
const TEXT_SAMPLE_BYTES: usize = 4096;

const PT_NOTE: u32 = 4;
const NT_GNU_BUILD_ID: u32 = 3;
const PE_DEBUG_DIRECTORY_INDEX: u64 = 6;
const PE_DEBUG_ENTRY_BYTES: u64 = 28;
const PE_MAX_DEBUG_ENTRIES: u64 = 64;
const IMAGE_DEBUG_TYPE_CODEVIEW: u32 = 2;

fn rd_u16(b: &[u8], o: usize) -> Option<u16> {
   Some(u16::from_le_bytes(
      b.get(o..o.checked_add(2)?)?.try_into().ok()?,
   ))
}

fn rd_u32(b: &[u8], o: usize) -> Option<u32> {
   Some(u32::from_le_bytes(
      b.get(o..o.checked_add(4)?)?.try_into().ok()?,
   ))
}

fn rd_u64(b: &[u8], o: usize) -> Option<u64> {
   Some(u64::from_le_bytes(
      b.get(o..o.checked_add(8)?)?.try_into().ok()?,
   ))
}

/// UUID of an `LC_UUID` load command (`command` spans its whole `cmdsize`).
pub(crate) fn macho_uuid(command: &[u8]) -> Option<Vec<u8>> {
   command.get(8..24).map(<[u8]>::to_vec)
}

/// COFF `TimeDateStamp`, `SizeOfCode` and `AddressOfEntryPoint`, followed by
/// the PDB GUID and age when the executable has a `CodeView` record.
///
/// The headers are a section of `img` like any other, so one RVA lookup serves
/// file offsets and live memory alike.
pub(crate) fn pe_build_id(img: &BinaryImage<'_>) -> Option<Vec<u8>> {
   let read = |rva: u64, len: usize| img.read_va(img.base_va.checked_add(rva)?, len);
   let coff = u64::from(rd_u32(read(0x3C, 4)?, 0)?) + 4;
   let optional = coff + 20;

   let mut id = Vec::with_capacity(32);
   id.extend_from_slice(read(coff + 4, 4)?);
   id.extend_from_slice(read(optional + 4, 4)?);
   id.extend_from_slice(read(optional + 16, 4)?);
   if let Some(pdb) = pe_codeview_guid_age(img, optional) {
      id.extend_from_slice(pdb);
   }
   Some(id)
}

fn pe_codeview_guid_age<'a>(img: &BinaryImage<'a>, optional: u64) -> Option<&'a [u8]> {
   let read = |rva: u64, len: usize| img.read_va(img.base_va.checked_add(rva)?, len);
   let directories = u64::from(rd_u32(read(optional + 108, 4)?, 0)?);
   if directories <= PE_DEBUG_DIRECTORY_INDEX {
      return None;
   }
   let directory = read(optional + 112 + PE_DEBUG_DIRECTORY_INDEX * 8, 8)?;
   let table = u64::from(rd_u32(directory, 0)?);
   let entries = u64::from(rd_u32(directory, 4)?) / PE_DEBUG_ENTRY_BYTES;
   if table == 0 {
      return None;
   }
   for i in 0..entries.min(PE_MAX_DEBUG_ENTRIES) {
      let entry = read(
         table + i * PE_DEBUG_ENTRY_BYTES,
         PE_DEBUG_ENTRY_BYTES as usize,
      )?;
      let data = u64::from(rd_u32(entry, 20)?);
      if rd_u32(entry, 12)? != IMAGE_DEBUG_TYPE_CODEVIEW || rd_u32(entry, 16)? < 24 || data == 0 {
         continue;
      }
      // `RSDS`, then a 16-byte GUID and a 4-byte age.
      if let Some(guid_age) = read(data, 24).and_then(|r| r.strip_prefix(b"RSDS")) {
         return Some(guid_age);
      }
   }
   None
}

/// `NT_GNU_BUILD_ID` descriptor out of a note section or `PT_NOTE` segment.
pub(crate) fn elf_note_build_id(notes: &[u8]) -> Option<Vec<u8>> {
   let mut off = 0usize;
   loop {
      let name_len = rd_u32(notes, off)? as usize;
      let desc_len = rd_u32(notes, off.checked_add(4)?)? as usize;
      let kind = rd_u32(notes, off.checked_add(8)?)?;
      let name_off = off.checked_add(12)?;
      let desc_off = name_off.checked_add(name_len.checked_next_multiple_of(4)?)?;
      let name = notes.get(name_off..name_off.checked_add(name_len)?)?;
      let desc = notes.get(desc_off..desc_off.checked_add(desc_len)?)?;
      if kind == NT_GNU_BUILD_ID && name == b"GNU\0" && !desc.is_empty() {
         return Some(desc.to_vec());
      }
      off = desc_off.checked_add(desc_len.checked_next_multiple_of(4)?)?;
   }
}

/// Searches the `PT_NOTE` segments of an ELF64 file, for executables whose
/// section table does not name `.note.gnu.build-id`.
pub(crate) fn elf_segment_build_id(file: &[u8]) -> Option<Vec<u8>> {
   let table = usize::try_from(rd_u64(file, 32)?).ok()?;
   let entry_size = usize::from(rd_u16(file, 54)?);
   let entries = usize::from(rd_u16(file, 56)?);
   if entry_size < 56 {
      return None;
   }
   (0..entries).find_map(|i| {
      let entry = table.checked_add(i.checked_mul(entry_size)?)?;
      if rd_u32(file, entry)? != PT_NOTE {
         return None;
      }
      let start = usize::try_from(rd_u64(file, entry.checked_add(8)?)?).ok()?;
      let len = usize::try_from(rd_u64(file, entry.checked_add(32)?)?).ok()?;
      elf_note_build_id(file.get(start..start.checked_add(len)?)?)
   })
}

impl BinaryImage<'_> {
   /// Key of the signature cache for this build, 64 lowercase hex digits.
   ///
   /// Covers the linker build id, the shape of `.text` and three samples of its
   /// code, and none of what the installer changes: injecting the load command
   /// or import and signing again keep the key. Reads no files and needs no
   /// tables. In a live process take it before the first hook, a detour inside
   /// a sample changes it.
   pub fn sig_cache_key(&self) -> String {
      self.key_of(KEY_DOMAIN, None)
   }

   /// Key that Phencord up to 0.3.3 stored the report of this build under. It
   /// also counts the functions, so the image needs its tables.
   pub fn old_sig_cache_key(&self) -> String {
      self.key_of(OLD_KEY_DOMAIN, Some(self.function_starts.len()))
   }

   fn key_of(&self, domain: &[u8], functions: Option<usize>) -> String {
      let text = self.text.bytes;
      let build_id = self.build_id.as_deref().unwrap_or_default();
      let format = match self.format {
         BinaryFormat::MachO => 1u8,
         BinaryFormat::Pe => 2,
         BinaryFormat::Elf => 3,
      };
      let arch = match self.arch {
         Arch::Arm64 => 1u8,
         Arch::X64 => 2,
      };

      let mut hasher = Sha256::new();
      hasher.update(domain);
      hasher.update([format, arch]);
      hasher.update((build_id.len() as u64).to_le_bytes());
      hasher.update(build_id);
      hasher.update(self.text.va.wrapping_sub(self.base_va).to_le_bytes());
      hasher.update((text.len() as u64).to_le_bytes());
      if let Some(functions) = functions {
         hasher.update((functions as u64).to_le_bytes());
      }

      let last = text.len().saturating_sub(TEXT_SAMPLE_BYTES);
      for start in [0, (text.len() / 2).min(last), last] {
         let end = start.saturating_add(TEXT_SAMPLE_BYTES).min(text.len());
         hasher.update(&text[start..end]);
      }

      let mut key = String::with_capacity(64);
      for byte in hasher.finalize() {
         let _ = write!(key, "{byte:02x}");
      }
      key
   }
}

#[cfg(test)]
#[path = "build_id_tests.rs"]
mod tests;
