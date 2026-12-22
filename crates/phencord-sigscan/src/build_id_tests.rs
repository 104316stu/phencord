use super::*;
use crate::{
   image::Section,
   patcher::{
      macho_inject_load_dylib,
      pe_inject_import_dll,
      tests::synthetic_pe64,
   },
};

const UUID: [u8; 16] = *b"phoenix-build-01";
const GUID_AGE: [u8; 20] = *b"pdb-guid-16-bytes\x07\0\0";
const TEXT_OFF: usize = 0x400;
const TEXT_LEN: usize = 20_000;

fn put(buf: &mut [u8], off: usize, bytes: &[u8]) {
   buf[off..off + bytes.len()].copy_from_slice(bytes);
}

fn put_u32(buf: &mut [u8], off: usize, v: u32) {
   put(buf, off, &v.to_le_bytes());
}

fn put_u64(buf: &mut [u8], off: usize, v: u64) {
   put(buf, off, &v.to_le_bytes());
}

/// Code that differs at every offset a sample could start at.
fn code(len: usize) -> Vec<u8> {
   (0..len).map(|i| (i * 31 + i / 251) as u8).collect()
}

/// Mach-O arm64 file with `__TEXT,__text`, `LC_FUNCTION_STARTS` (3 functions)
/// and an `LC_UUID`, with header padding left for another load command.
fn macho_file(uuid: Option<&[u8]>) -> Vec<u8> {
   let starts_off = TEXT_OFF + TEXT_LEN;
   let mut buf = vec![0u8; starts_off + 8];
   put_u32(&mut buf, 0, 0xFEED_FACF);
   put_u32(&mut buf, 4, 0x0100_000C);
   put_u32(&mut buf, 12, 2);

   put_u32(&mut buf, 32, 0x19);
   put_u32(&mut buf, 36, 152);
   put(&mut buf, 40, b"__TEXT");
   put_u64(&mut buf, 32 + 24, 0x1_0000_0000);
   put_u64(&mut buf, 32 + 32, 0x1_0000);
   put_u64(&mut buf, 32 + 48, (TEXT_OFF + TEXT_LEN) as u64);
   put_u32(&mut buf, 32 + 60, 5);
   put_u32(&mut buf, 32 + 64, 1);
   let sect = 32 + 72;
   put(&mut buf, sect, b"__text");
   put(&mut buf, sect + 16, b"__TEXT");
   put_u64(&mut buf, sect + 32, 0x1_0000_0000 + TEXT_OFF as u64);
   put_u64(&mut buf, sect + 40, TEXT_LEN as u64);
   put_u32(&mut buf, sect + 48, TEXT_OFF as u32);
   put_u32(&mut buf, sect + 64, 0x8000_0400);

   let mut off = 32 + 152;
   put_u32(&mut buf, off, 0x26);
   put_u32(&mut buf, off + 4, 16);
   put_u32(&mut buf, off + 8, starts_off as u32);
   put_u32(&mut buf, off + 12, 8);
   off += 16;
   let mut ncmds = 2;
   if let Some(uuid) = uuid {
      put_u32(&mut buf, off, 0x1B);
      put_u32(&mut buf, off + 4, 8 + uuid.len() as u32);
      put(&mut buf, off + 8, uuid);
      off += 8 + uuid.len();
      ncmds += 1;
   }
   put_u32(&mut buf, 16, ncmds);
   put_u32(&mut buf, 20, (off - 32) as u32);

   put(&mut buf, TEXT_OFF, &code(TEXT_LEN));
   put(&mut buf, starts_off, &[0x80, 0x08, 0x10, 0x10]);
   buf
}

/// PE file of the patcher tests with a `CodeView` debug directory.
fn pe_file(codeview: Option<&[u8; 20]>) -> Vec<u8> {
   let mut buf = synthetic_pe64(0x8664, 0x0800, true);
   let coff = 0x84;
   let optional = coff + 20;
   put_u32(&mut buf, coff + 4, 0x6745_2301);
   put_u32(&mut buf, optional + 4, 0x200);
   put_u32(&mut buf, optional + 16, 0x1040);
   if let Some(guid_age) = codeview {
      // `.rdata` starts at file offset 0x600 and RVA 0x2000.
      put_u32(&mut buf, optional + 112 + 6 * 8, 0x2300);
      put_u32(&mut buf, optional + 112 + 6 * 8 + 4, 2 * 28);
      put_u32(&mut buf, 0x900 + 12, 13);
      let entry = 0x900 + 28;
      put_u32(&mut buf, entry + 12, 2);
      put_u32(&mut buf, entry + 16, 64);
      put_u32(&mut buf, entry + 20, 0x2380);
      put(&mut buf, 0x980, b"RSDS");
      put(&mut buf, 0x984, guid_age);
   }
   buf
}

fn note(name: &[u8], kind: u32, desc: &[u8]) -> Vec<u8> {
   let mut out = Vec::new();
   out.extend_from_slice(&(name.len() as u32).to_le_bytes());
   out.extend_from_slice(&(desc.len() as u32).to_le_bytes());
   out.extend_from_slice(&kind.to_le_bytes());
   for part in [name, desc] {
      out.extend_from_slice(part);
      out.resize(out.len().next_multiple_of(4), 0);
   }
   out
}

/// ELF64 file with `.text` and a note area, reachable by section name, by
/// `PT_NOTE`, or both.
fn elf_file(notes: &[u8], named_section: bool, segment: bool) -> Vec<u8> {
   const NAMES: &[u8] = b"\0.text\0.note.gnu.build-id\0.other\0.shstrtab\0";
   let name_at = |name: &[u8]| {
      NAMES
         .windows(name.len())
         .position(|w| w == name)
         .expect("section name") as u32
   };
   let (text_off, notes_off, names_off, table) = (0x200, 0x3000, 0x3800, 0x4000);
   let mut buf = vec![0u8; table + 4 * 64];
   put(&mut buf, 0, b"\x7fELF\x02\x01\x01");
   put(&mut buf, 18, &0xB7u16.to_le_bytes());
   put_u64(&mut buf, 32, 64);
   put_u64(&mut buf, 40, table as u64);
   put(&mut buf, 54, &56u16.to_le_bytes());
   put(&mut buf, 56, &u16::from(segment).to_le_bytes());
   put(&mut buf, 58, &64u16.to_le_bytes());
   put(&mut buf, 60, &4u16.to_le_bytes());
   put(&mut buf, 62, &3u16.to_le_bytes());
   put_u32(&mut buf, 64, PT_NOTE);
   put_u64(&mut buf, 64 + 8, notes_off as u64);
   put_u64(&mut buf, 64 + 32, notes.len() as u64);

   let text = code(9000);
   put(&mut buf, text_off, &text);
   put(&mut buf, notes_off, notes);
   put(&mut buf, names_off, NAMES);
   let note_name: &[u8] = if named_section {
      b".note.gnu.build-id"
   } else {
      b".other"
   };
   for (i, (name, kind, va, off, len)) in [
      (&b".text"[..], 1u32, 0x1_0200u64, text_off, text.len()),
      (note_name, 7, 0x1_3000, notes_off, notes.len()),
      (b".shstrtab", 3, 0, names_off, NAMES.len()),
   ]
   .into_iter()
   .enumerate()
   {
      let h = table + (i + 1) * 64;
      put_u32(&mut buf, h, name_at(name));
      put_u32(&mut buf, h + 4, kind);
      put_u64(&mut buf, h + 16, va);
      put_u64(&mut buf, h + 24, off as u64);
      put_u64(&mut buf, h + 32, len as u64);
   }
   buf
}

fn key(file: &[u8]) -> String {
   BinaryImage::from_bytes(file).unwrap().sig_cache_key()
}

/// The same image after the OS loader moved it by `slide`.
fn loaded_at<'a>(file: &'a [u8], slide: u64) -> BinaryImage<'a> {
   let mut img = BinaryImage::from_bytes(file).unwrap();
   let shift = |sec: &mut Section<'_>| sec.va += slide;
   img.base_va += slide;
   shift(&mut img.text);
   img.rodata.iter_mut().for_each(shift);
   img.data.iter_mut().for_each(shift);
   for start in &mut img.function_starts {
      *start += slide;
   }
   img
}

#[test]
fn macho_uuid_and_key_survive_dylib_injection() {
   let original = macho_file(Some(&UUID));
   let mut patched = original.clone();
   assert!(macho_inject_load_dylib(&mut patched, "@executable_path/libphencord.dylib").unwrap());
   assert_ne!(patched, original);

   for file in [&original, &patched] {
      let img = BinaryImage::from_bytes(file).unwrap();
      assert_eq!(img.build_id.as_deref(), Some(&UUID[..]));
      assert_eq!(img.function_starts.len(), 3);
   }
   assert_eq!(key(&patched), key(&original));
   // Another signature only rewrites bytes behind the code.
   patched.extend_from_slice(&[0xFA; 512]);
   assert_eq!(key(&patched), key(&original));
}

#[test]
fn macho_without_a_whole_uuid_has_no_build_id() {
   for file in [macho_file(None), macho_file(Some(&UUID[..8]))] {
      let img = BinaryImage::from_bytes(&file).unwrap();
      assert_eq!(img.build_id, None);
      assert_ne!(img.sig_cache_key(), key(&macho_file(Some(&UUID))));
   }
}

#[test]
fn pe_identity_and_key_survive_import_injection() {
   for codeview in [None, Some(&GUID_AGE)] {
      let original = pe_file(codeview);
      let mut patched = original.clone();
      assert!(pe_inject_import_dll(&mut patched, "phencord.dll", "phencord_entry").unwrap());
      assert_ne!(patched, original);

      let mut expected = Vec::new();
      expected.extend_from_slice(&0x6745_2301u32.to_le_bytes());
      expected.extend_from_slice(&0x200u32.to_le_bytes());
      expected.extend_from_slice(&0x1040u32.to_le_bytes());
      expected.extend_from_slice(codeview.map_or(&[][..], |g| &g[..]));
      for file in [&original, &patched] {
         let img = BinaryImage::from_bytes(file).unwrap();
         assert_eq!(img.build_id.as_ref(), Some(&expected));
      }
      assert_eq!(key(&patched), key(&original));
   }
}

#[test]
fn pe_debug_directory_out_of_bounds_is_skipped() {
   let optional = 0x84 + 20;
   let with = |off: usize, v: u32| {
      let mut file = pe_file(Some(&GUID_AGE));
      put_u32(&mut file, off, v);
      BinaryImage::from_bytes(&file)
         .unwrap()
         .build_id
         .map(|id| id.len())
   };
   let entry = 0x900 + 28;
   assert_eq!(with(entry + 12, 2), Some(32));
   for (off, v) in [
      (optional + 108, 6),                // no debug slot among the directories
      (optional + 112 + 48, 0),           // no table
      (optional + 112 + 48, 0x23FE),      // table runs past `.rdata`
      (optional + 112 + 48, 0xFFFF_FFF0), // table outside the image
      (optional + 112 + 52, 28),          // the CodeView entry is not listed
      (entry + 12, 4),                    // another debug type
      (entry + 16, 20),                   // record shorter than GUID and age
      (entry + 20, 0),                    // record not mapped
      (entry + 20, 0x23F0),               // record runs past `.rdata`
      (0x980, 0x3031_424E),               // `NB10` record
   ] {
      assert_eq!(with(off, v), Some(12), "field {off:#x} = {v:#x}");
   }
}

#[test]
fn elf_build_id_comes_from_the_section_or_the_segment() {
   let mut notes = note(b"GNU\0", 5, &[1, 2, 3, 4, 5, 6, 7, 8]);
   notes.extend(note(b"stapsdt\0", 3, b"other"));
   notes.extend(note(b"GNU\0", NT_GNU_BUILD_ID, &[0xAB; 20]));

   let ids = [(true, false), (false, true), (false, false)].map(|(section, segment)| {
      BinaryImage::from_bytes(&elf_file(&notes, section, segment))
         .unwrap()
         .build_id
   });
   assert_eq!(ids, [Some(vec![0xAB; 20]), Some(vec![0xAB; 20]), None]);

   let whole = elf_file(&notes, true, true);
   let other = elf_file(&note(b"GNU\0", NT_GNU_BUILD_ID, &[0xAC; 20]), true, true);
   assert_ne!(key(&whole), key(&other));
}

#[test]
fn damaged_notes_end_the_search() {
   let good = note(b"GNU\0", NT_GNU_BUILD_ID, &[7; 20]);
   assert_eq!(elf_note_build_id(&good), Some(vec![7; 20]));
   for len in 0..good.len() {
      assert_eq!(elf_note_build_id(&good[..len]), None, "cut at {len}");
   }
   for field in [0, 4] {
      let mut huge = good.clone();
      put_u32(&mut huge, field, u32::MAX);
      assert_eq!(elf_note_build_id(&huge), None);
   }
   assert_eq!(
      elf_note_build_id(&note(b"GNU\0", NT_GNU_BUILD_ID, &[])),
      None
   );
}

#[test]
fn key_ignores_the_load_address() {
   for file in [
      macho_file(Some(&UUID)),
      pe_file(Some(&GUID_AGE)),
      elf_file(&note(b"GNU\0", NT_GNU_BUILD_ID, &[1; 20]), true, true),
   ] {
      let moved = loaded_at(&file, 0x4_2C00_0000);
      assert_eq!(moved.sig_cache_key(), key(&file));
      if moved.format == BinaryFormat::Pe {
         assert_eq!(pe_build_id(&moved), moved.build_id);
      }
   }
}

#[test]
fn key_follows_build_id_and_sampled_code() {
   let original = macho_file(Some(&UUID));
   let base = key(&original);
   assert_eq!(base.len(), 64);
   assert!(base.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

   assert_ne!(key(&macho_file(Some(b"phoenix-build-02"))), base);
   let middle = TEXT_LEN / 2;
   for at in [
      0,
      TEXT_SAMPLE_BYTES - 1,
      middle,
      middle + TEXT_SAMPLE_BYTES - 1,
      TEXT_LEN - TEXT_SAMPLE_BYTES,
      TEXT_LEN - 1,
   ] {
      let mut changed = original.clone();
      changed[TEXT_OFF + at] ^= 0xFF;
      assert_ne!(key(&changed), base, "code byte {at}");
   }

   let mut without_tables = BinaryImage::from_bytes(&original).unwrap();
   without_tables.function_starts.clear();
   assert_eq!(without_tables.sig_cache_key(), base);
}

#[test]
fn key_accepts_code_shorter_than_the_samples() {
   let file = macho_file(Some(&UUID));
   let mut seen = std::collections::HashSet::new();
   for len in [0, 1, 4095, 4096, 4097, 8192, 12_287, 12_288, 12_289] {
      let mut img = BinaryImage::from_bytes(&file).unwrap();
      img.text.bytes = &img.text.bytes[..len];
      assert!(seen.insert(img.sig_cache_key()), "text of {len} bytes");
   }
}

/// The keys were printed by the code of Phencord 0.3.3.
#[test]
fn old_key_finds_what_phencord_0_3_3_stored() {
   for (file, stored) in [
      (
         macho_file(Some(&UUID)),
         "45a90a3a20187678986707a88f8299077a6aa6720dacd0618bf5e09cc557ceac",
      ),
      (
         pe_file(Some(&GUID_AGE)),
         "4bc57b41f22a03bccc08b78de2762a45ab05340d4dfd1826df48bc1cbeffd53c",
      ),
   ] {
      let img = BinaryImage::from_bytes(&file).unwrap();
      assert_eq!(img.old_sig_cache_key(), stored);
      assert_ne!(img.sig_cache_key(), stored);
   }
}
