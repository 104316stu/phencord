use crate::{
   build_id::{
      elf_note_build_id,
      elf_segment_build_id,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      ParseError,
      PointerMode,
      RelativeReloc,
      Section,
      Tables,
   },
};

const EM_X86_64: u16 = 0x3E;
const EM_AARCH64: u16 = 0xB7;
const SHT_RELA: u32 = 4;
#[cfg(all(unix, not(target_os = "macos")))]
const SHT_NOBITS: u32 = 8;
#[cfg(all(unix, not(target_os = "macos")))]
const SHF_ALLOC: u64 = 0x2;
const SHF_EXECINSTR: u64 = 0x4;
const R_X86_64_RELATIVE: u32 = 8;
const R_AARCH64_RELATIVE: u32 = 1027;

fn rd_u16(b: &[u8], o: usize) -> Option<u16> {
   let end = o.checked_add(2)?;
   Some(u16::from_le_bytes(b.get(o..end)?.try_into().ok()?))
}
fn rd_u32(b: &[u8], o: usize) -> Option<u32> {
   let end = o.checked_add(4)?;
   Some(u32::from_le_bytes(b.get(o..end)?.try_into().ok()?))
}
fn rd_u64(b: &[u8], o: usize) -> Option<u64> {
   let end = o.checked_add(8)?;
   Some(u64::from_le_bytes(b.get(o..end)?.try_into().ok()?))
}
fn rd_i64(b: &[u8], o: usize) -> Option<i64> {
   let end = o.checked_add(8)?;
   Some(i64::from_le_bytes(b.get(o..end)?.try_into().ok()?))
}

fn cstr_at(tbl: &[u8], off: usize) -> String {
   if off >= tbl.len() {
      return String::new();
   }
   let slice = &tbl[off..];
   let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
   String::from_utf8_lossy(&slice[..end]).into_owned()
}

/// Parses `.eh_frame_hdr` binary search table to extract sorted function start
/// VAs.
fn parse_eh_frame_hdr(sec: &Section<'_>) -> Vec<u64> {
   let b = sec.bytes;
   if b.len() < 12 || b[0] != 1 {
      return Vec::new();
   }
   let eh_frame_ptr_enc = b[1];
   let fde_count_enc = b[2];
   let table_enc = b[3];

   let mut pos = 4usize;
   let skip_size = |enc: u8| -> Option<usize> {
      match enc & 0x0F {
         0x02 => Some(2),
         0x03 | 0x0B => Some(4),
         0x04 | 0x0C => Some(8),
         _ => None,
      }
   };

   let Some(s1) = skip_size(eh_frame_ptr_enc) else {
      return Vec::new();
   };
   let Some(next_pos) = pos.checked_add(s1) else {
      return Vec::new();
   };
   pos = next_pos;

   let fde_count = match fde_count_enc & 0x0F {
      0x03 | 0x0B => rd_u32(b, pos).unwrap_or(0) as usize,
      _ => return Vec::new(),
   };
   let Some(next_pos) = pos.checked_add(4) else {
      return Vec::new();
   };
   pos = next_pos;

   // Only standard datarel sdata4 (0x3b) table is needed for modern ld/lld
   // ELF64 binaries.
   if table_enc != 0x3B {
      return Vec::new();
   }
   let Some(remaining) = b.len().checked_sub(pos) else {
      return Vec::new();
   };
   let clamped_count = fde_count.min(remaining / 8).min(2_000_000);
   let mut starts = Vec::with_capacity(clamped_count);
   for _ in 0..clamped_count {
      let Some(end) = pos.checked_add(8) else {
         break;
      };
      if end > b.len() {
         break;
      }
      let rel = i32::from_le_bytes(b[pos..pos + 4].try_into().unwrap()) as i64;
      let va = (sec.va as i64).wrapping_add(rel) as u64;
      starts.push(va);
      pos = end;
   }
   starts.sort_unstable();
   starts.dedup();
   starts
}

struct SectionHeader {
   name:   String,
   kind:   u32,
   flags:  u64,
   va:     u64,
   offset: usize,
   size:   usize,
}

/// Reads the section table out of a file. `read` returns the bytes at an offset
/// of the file.
fn read_section_table(
   read: impl Fn(usize, usize) -> Option<Vec<u8>>,
) -> Result<(Arch, Vec<SectionHeader>), ParseError> {
   let header = read(0, 64).ok_or(ParseError::Malformed("ELF header"))?;
   if header.get(0..4) != Some(b"\x7fELF") || header.get(4) != Some(&2) {
      return Err(ParseError::UnknownFormat);
   }
   if header.get(5) != Some(&1) {
      return Err(ParseError::Malformed(
         "expected little-endian ELF (EI_DATA == 1)",
      ));
   }
   let machine = rd_u16(&header, 18).ok_or(ParseError::Malformed("e_machine"))?;
   let arch = match machine {
      EM_X86_64 => Arch::X64,
      EM_AARCH64 => Arch::Arm64,
      other => return Err(ParseError::UnsupportedArch(format!("ELF {other:#x}"))),
   };
   let shoff = usize::try_from(rd_u64(&header, 40).ok_or(ParseError::Malformed("e_shoff"))?)
      .map_err(|_| ParseError::Malformed("e_shoff overflow"))?;
   let shentsize = rd_u16(&header, 58).ok_or(ParseError::Malformed("e_shentsize"))? as usize;
   let shnum = rd_u16(&header, 60).ok_or(ParseError::Malformed("e_shnum"))? as usize;
   let shstrndx = rd_u16(&header, 62).ok_or(ParseError::Malformed("e_shstrndx"))? as usize;

   if shnum > 0 && shentsize < 64 {
      return Err(ParseError::Malformed("e_shentsize < 64"));
   }

   let entry = |i: usize| read(shoff.checked_add(i.checked_mul(shentsize)?)?, 64);
   let names = entry(shstrndx)
      .and_then(|h| {
         let offset = usize::try_from(rd_u64(&h, 24)?).ok()?;
         read(offset, usize::try_from(rd_u64(&h, 32)?).ok()?)
      })
      .unwrap_or_default();

   let sections = (0..shnum)
      .map_while(entry)
      .filter_map(|h| {
         Some(SectionHeader {
            name:   cstr_at(&names, rd_u32(&h, 0)? as usize),
            kind:   rd_u32(&h, 4)?,
            flags:  rd_u64(&h, 8)?,
            va:     rd_u64(&h, 16)?,
            offset: usize::try_from(rd_u64(&h, 24)?).ok()?,
            size:   usize::try_from(rd_u64(&h, 32)?).ok()?,
         })
      })
      .collect();
   Ok((arch, sections))
}

/// Builds the image from the section table and the contents of the sections,
/// with every address moved by `base`.
fn build_image<'a>(
   arch: Arch,
   sections: Vec<SectionHeader>,
   base: u64,
   tables: Tables,
   contents: impl Fn(&SectionHeader) -> Option<&'a [u8]>,
   segment_build_id: Option<Vec<u8>>,
) -> Result<BinaryImage<'a>, ParseError> {
   let mut text_sec: Option<Section<'a>> = None;
   let mut rodata = Vec::new();
   let mut data = Vec::new();
   let mut eh_hdr: Option<Section<'a>> = None;
   let mut relocs = Vec::new();
   let mut build_id = None;
   let rel_type = match arch {
      Arch::Arm64 => R_AARCH64_RELATIVE,
      Arch::X64 => R_X86_64_RELATIVE,
   };

   for header in sections {
      let Some(bytes) = contents(&header) else {
         continue;
      };
      if header.kind == SHT_RELA {
         if tables == Tables::Skip {
            continue;
         }
         for entry in bytes.as_chunks::<24>().0 {
            let r_offset = rd_u64(entry, 0).unwrap_or(0);
            let r_info = rd_u64(entry, 8).unwrap_or(0);
            let r_addend = rd_i64(entry, 16).unwrap_or(0);
            if (r_info as u32) == rel_type && r_addend > 0 {
               relocs.push(RelativeReloc {
                  va:        r_offset.wrapping_add(base),
                  target_va: (r_addend as u64).wrapping_add(base),
               });
            }
         }
         continue;
      }

      let SectionHeader {
         name, flags, va, ..
      } = header;
      let is_data = (flags & SHF_EXECINSTR) == 0
         && va != 0
         && (name == ".data" || name == ".data.rel.ro" || name == ".got");
      let section = Section {
         executable: name == ".text",
         va: va.wrapping_add(base),
         name,
         bytes,
      };
      if section.executable {
         text_sec = Some(section);
      } else if section.name == ".eh_frame_hdr" {
         eh_hdr = Some(section);
      } else if section.name == ".note.gnu.build-id" {
         build_id = elf_note_build_id(bytes);
      } else if section.name == ".rodata" {
         rodata.push(section.clone());
         data.push(section);
      } else if is_data {
         data.push(section);
      }
   }

   let text = text_sec.ok_or(ParseError::MissingSection(".text"))?;
   let function_starts = eh_hdr
      .filter(|_| tables == Tables::Read)
      .as_ref()
      .map(parse_eh_frame_hdr)
      .unwrap_or_default();
   relocs.sort_unstable_by_key(|r| r.va);

   Ok(BinaryImage {
      format: BinaryFormat::Elf,
      arch,
      base_va: base,
      slide: base as i64,
      text,
      rodata,
      data,
      function_starts,
      pointer_mode: PointerMode::Direct,
      relocs,
      build_id: build_id.or(segment_build_id),
   })
}

pub fn parse_offline<'a>(bytes: &'a [u8]) -> Result<BinaryImage<'a>, ParseError> {
   let part = |offset: usize, len: usize| bytes.get(offset..offset.checked_add(len)?);
   let (arch, sections) = read_section_table(|offset, len| part(offset, len).map(<[u8]>::to_vec))?;
   build_image(
      arch,
      sections,
      0,
      Tables::Read,
      |header| part(header.offset, header.size),
      elf_segment_build_id(bytes),
   )
}

/// Parses the currently executing Linux ELF binary into a live `'static` image
/// view. Only the section table comes from the file, which has some 200 MiB:
/// the loader mapped everything the table names.
///
/// # Safety
/// Assumes the main executable segments remain mapped for the lifetime of the
/// process.
#[cfg(all(unix, not(target_os = "macos")))]
pub unsafe fn parse_live_main(tables: Tables) -> Result<BinaryImage<'static>, ParseError> {
   use std::os::unix::fs::FileExt;

   /// The section names take a few hundred bytes.
   const MAX_PART: usize = 1024 * 1024;

   struct MainProgram {
      base:  u64,
      /// The segment that starts with the ELF header.
      start: &'static [u8],
   }

   unsafe extern "C" fn cb(
      info: *mut libc::dl_phdr_info,
      _size: libc::size_t,
      data: *mut libc::c_void,
   ) -> libc::c_int {
      // SAFETY: The dynamic linker passes a valid entry, and `data` is the
      // `MainProgram` of the caller below.
      let (info, main) = unsafe { (&*info, &mut *data.cast::<MainProgram>()) };
      main.base = info.dlpi_addr;
      if !info.dlpi_phdr.is_null() {
         // SAFETY: The program headers stay mapped with the executable, and so
         // does every loadable segment they list.
         unsafe {
            let segments = std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum.into());
            if let Some(first) = segments
               .iter()
               .find(|s| s.p_type == libc::PT_LOAD && s.p_offset == 0)
            {
               let start = main.base.wrapping_add(first.p_vaddr) as *const u8;
               main.start = std::slice::from_raw_parts(start, first.p_filesz as usize);
            }
         }
      }
      1 // stop on first entry (main executable)
   }

   let mut main = MainProgram {
      base:  0,
      start: &[],
   };
   // SAFETY: `cb` gets the `MainProgram` it expects.
   unsafe {
      libc::dl_iterate_phdr(Some(cb), (&raw mut main).cast());
   }

   let exe = std::fs::File::open("/proc/self/exe")
      .map_err(|_| ParseError::Malformed("open /proc/self/exe"))?;
   let (arch, sections) = read_section_table(|offset, len| {
      if len > MAX_PART {
         return None;
      }
      let mut part = vec![0; len];
      exe.read_exact_at(&mut part, offset as u64).ok()?;
      Some(part)
   })?;
   build_image(
      arch,
      sections,
      main.base,
      tables,
      |header| {
         let mapped = (header.flags & SHF_ALLOC) != 0 && header.kind != SHT_NOBITS;
         let start = main.base.wrapping_add(header.va) as *const u8;
         // SAFETY: The loader mapped the section at its address and keeps it
         // there until the process exits.
         (mapped && header.size > 0)
            .then(|| unsafe { std::slice::from_raw_parts(start, header.size) })
      },
      elf_segment_build_id(main.start),
   )
}
