use std::{
   fs,
   io,
   path::{
      Path,
      PathBuf,
   },
};

use super::{
   linux::{
      is_elf_file,
      phencord_orig_path,
      shell_single_quote,
   },
   macho::{
      LC_SEGMENT_64,
      MH_MAGIC_64,
   },
   pe_header::{
      LOAD_CONFIG_DEP_FLAGS_OFF,
      LOAD_LIBRARY_SEARCH_APPLICATION_DIR,
      PE_DIR_BOUND_IMPORT,
      PE_DIR_IMPORT,
      PE_DIR_LOAD_CONFIG,
      PE_DIR_SECURITY,
      PE_MACHINE_AMD64,
      PE_MACHINE_ARM64,
      PE_OPT_MAGIC_64,
      PE_SECTION_NAME,
      PeHeaderInfo,
      stream_pe_checksum,
   },
   *,
};

fn synthetic_macho() -> Vec<u8> {
   let mut buf = vec![0u8; 4096];
   wr_u32(&mut buf, 0, MH_MAGIC_64);
   wr_u32(&mut buf, 16, 1); // ncmds = 1
   wr_u32(&mut buf, 20, 152); // sizeofcmds = 72 + 80
   // LC_SEGMENT_64 "__TEXT" with 1 section at fileoff = 1024
   wr_u32(&mut buf, 32, LC_SEGMENT_64);
   wr_u32(&mut buf, 32 + 4, 152);
   buf[32 + 8..32 + 14].copy_from_slice(b"__TEXT");
   wr_u32(&mut buf, 32 + 64, 1); // nsects = 1
   wr_u32(&mut buf, 32 + 72 + 48, 1024); // section.offset = 1024
   buf
}

#[test]
fn macho_load_dylib_inject_idempotent_and_remove_roundtrip() {
   let orig = synthetic_macho();
   let mut buf = orig.clone();
   assert!(!macho_has_load_dylib(&buf, MACOS_DYLIB_LOAD_PATH));

   // First inject succeeds
   assert!(macho_inject_load_dylib(&mut buf, MACOS_DYLIB_LOAD_PATH).unwrap());
   assert!(macho_has_load_dylib(&buf, MACOS_DYLIB_LOAD_PATH));

   // Second inject is idempotent (no duplicate command)
   assert!(!macho_inject_load_dylib(&mut buf, MACOS_DYLIB_LOAD_PATH).unwrap());
   assert_eq!(rd_u32(&buf, 16), Some(2));

   // Remove restores exact byte-for-byte original header
   assert!(macho_remove_load_dylib(&mut buf, MACOS_DYLIB_LOAD_PATH).unwrap());
   assert!(!macho_has_load_dylib(&buf, MACOS_DYLIB_LOAD_PATH));
   assert_eq!(buf, orig);
}

#[test]
fn macho_inject_rejects_malformed_cmdsize() {
   let mut zero_cmd = synthetic_macho();
   wr_u32(&mut zero_cmd, 32 + 4, 0);
   assert!(macho_inject_load_dylib(&mut zero_cmd, MACOS_DYLIB_LOAD_PATH).is_err());

   let mut short_seg = synthetic_macho();
   wr_u32(&mut short_seg, 20, 40);
   wr_u32(&mut short_seg, 32 + 4, 40);
   assert!(macho_inject_load_dylib(&mut short_seg, MACOS_DYLIB_LOAD_PATH).is_err());
}

#[test]
fn linux_orig_path_and_shell_quoting_are_safe() {
   assert_eq!(
      phencord_orig_path(Path::new("/opt/discord/Discord.bin")),
      PathBuf::from("/opt/discord/Discord.bin.phencord-orig")
   );
   assert_eq!(
      shell_single_quote("Discord'$(id)`x`"),
      "'Discord'\\''$(id)`x`'"
   );

   let elf_path = std::env::temp_dir().join(format!("phencord-elf-{}", std::process::id()));
   let non_elf_path = std::env::temp_dir().join(format!("phencord-sh-{}", std::process::id()));
   fs::write(&elf_path, b"\x7fELF\x02\x01\x01\x00").unwrap();
   fs::write(&non_elf_path, b"#!/bin/sh\n").unwrap();
   assert!(is_elf_file(&elf_path).unwrap());
   assert!(!is_elf_file(&non_elf_path).unwrap());
   let _ = fs::remove_file(&elf_path);
   let _ = fs::remove_file(&non_elf_path);
}

pub(crate) fn synthetic_pe64(
   machine: u16,
   dep_load_flags: u16,
   with_security_cert: bool,
) -> Vec<u8> {
   // File layout:
   //   0x000..0x400  Headers (DOS + PE32+ + 2 section headers + zero padding)
   //   0x400..0x600  .text  (VA 0x1000)
   //   0x600..0xA00  .rdata (VA 0x2000): Import Directory + strings +
   // LoadConfig   0xA00..0xB4D  Optional Authenticode cert blob (333 bytes,
   // intentionally unaligned)
   let mut buf = vec![0u8; 0xA00];
   buf[0..2].copy_from_slice(b"MZ");
   let pe_off = 0x80usize;
   wr_u32(&mut buf, 0x3C, pe_off as u32);
   buf[pe_off..pe_off + 4].copy_from_slice(b"PE\0\0");

   let coff = pe_off + 4;
   wr_u16(&mut buf, coff, machine);
   wr_u16(&mut buf, coff + 2, 2); // NumberOfSections = 2
   wr_u16(&mut buf, coff + 16, 240); // SizeOfOptionalHeader = 240

   let opt = coff + 20;
   wr_u16(&mut buf, opt, PE_OPT_MAGIC_64);
   wr_u64(&mut buf, opt + 24, 0x1_4000_0000); // ImageBase
   wr_u32(&mut buf, opt + 32, 0x1000); // SectionAlignment
   wr_u32(&mut buf, opt + 36, 0x200); // FileAlignment
   wr_u32(&mut buf, opt + 56, 0x3000); // SizeOfImage
   wr_u32(&mut buf, opt + 60, 0x400); // SizeOfHeaders
   wr_u32(&mut buf, opt + 108, 16); // NumberOfRvaAndSizes

   let dir_off = opt + 112;
   // DataDirectory[1]: IMPORT at VA 0x2000 (2 existing descriptors + null = 60
   // bytes)
   wr_u32(&mut buf, dir_off + PE_DIR_IMPORT * 8, 0x2000);
   wr_u32(&mut buf, dir_off + PE_DIR_IMPORT * 8 + 4, 60);
   // DataDirectory[10]: LOAD_CONFIG at VA 0x2200 (0x100 bytes)
   wr_u32(&mut buf, dir_off + PE_DIR_LOAD_CONFIG * 8, 0x2200);
   wr_u32(&mut buf, dir_off + PE_DIR_LOAD_CONFIG * 8 + 4, 0x100);
   // DataDirectory[11]: BOUND_IMPORT sentinel (non-zero to test clearing &
   // restore)
   wr_u32(&mut buf, dir_off + PE_DIR_BOUND_IMPORT * 8, 0x280);
   wr_u32(&mut buf, dir_off + PE_DIR_BOUND_IMPORT * 8 + 4, 0x20);

   let sect_off = opt + 240;
   // Section 0: .text
   buf[sect_off..sect_off + 5].copy_from_slice(b".text");
   wr_u32(&mut buf, sect_off + 8, 0x200);
   wr_u32(&mut buf, sect_off + 12, 0x1000);
   wr_u32(&mut buf, sect_off + 16, 0x200);
   wr_u32(&mut buf, sect_off + 20, 0x400);
   wr_u32(&mut buf, sect_off + 36, 0x6000_0020);
   buf[0x400] = 0xC3; // ret

   // Section 1: .rdata
   let s1 = sect_off + 40;
   buf[s1..s1 + 6].copy_from_slice(b".rdata");
   wr_u32(&mut buf, s1 + 8, 0x400);
   wr_u32(&mut buf, s1 + 12, 0x2000);
   wr_u32(&mut buf, s1 + 16, 0x400);
   wr_u32(&mut buf, s1 + 20, 0x600);
   wr_u32(&mut buf, s1 + 36, 0x4000_0040);

   // Populate 2 existing import descriptors at .rdata + 0 (file 0x600, VA
   // 0x2000) Descriptor 0: kernel32.dll (name at VA 0x2100, bound timestamp =
   // u32::MAX)
   wr_u32(&mut buf, 0x600, 0x2140);
   wr_u32(&mut buf, 0x604, u32::MAX);
   wr_u32(&mut buf, 0x608, 1);
   wr_u32(&mut buf, 0x60C, 0x2100);
   wr_u32(&mut buf, 0x610, 0x2150);
   // Descriptor 1: user32.dll (name at VA 0x2120)
   wr_u32(&mut buf, 0x614, 0x2160);
   wr_u32(&mut buf, 0x620, 0x2120);
   wr_u32(&mut buf, 0x624, 0x2170);
   // Descriptor 2 (0x628..0x63c): null terminator (already zeroed)
   buf[0x700..0x70C].copy_from_slice(b"kernel32.dll");
   buf[0x720..0x72A].copy_from_slice(b"user32.dll");

   // LoadConfig at .rdata + 0x200 (file 0x800, VA 0x2200)
   wr_u32(&mut buf, 0x800, 0x100);
   wr_u16(&mut buf, 0x800 + LOAD_CONFIG_DEP_FLAGS_OFF, dep_load_flags);

   if with_security_cert {
      let cert_off = buf.len() as u32;
      let cert: Vec<u8> = (0..333usize).map(|i| ((i * 37) & 0xFF) as u8).collect();
      let cert_len = cert.len() as u32;
      buf.extend_from_slice(&cert);
      wr_u32(&mut buf, dir_off + PE_DIR_SECURITY * 8, cert_off);
      wr_u32(&mut buf, dir_off + PE_DIR_SECURITY * 8 + 4, cert_len);
   }

   // Write a valid initial PE checksum.
   let mut cursor = io::Cursor::new(&mut buf);
   let csum = stream_pe_checksum(&mut cursor, opt + 64).unwrap();
   wr_u32(&mut buf, opt + 64, csum);
   buf
}

fn read_cstr_at_rva(buf: &[u8], info: &PeHeaderInfo, rva: u32) -> String {
   let (off, avail) = info.rva_to_file_off(rva).expect("valid RVA");
   let slice = &buf[off as usize..(off as usize + avail as usize).min(buf.len())];
   let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
   String::from_utf8_lossy(&slice[..end]).into_owned()
}

#[test]
fn pe_import_inject_idempotent_and_bit_exact_remove_roundtrip() {
   for machine in [PE_MACHINE_AMD64, PE_MACHINE_ARM64] {
      let orig = synthetic_pe64(machine, 0x0800, true);
      let mut buf = orig.clone();
      assert!(!pe_has_phencord_section(&buf));

      assert!(pe_inject_import_dll(&mut buf, WINDOWS_DLL_NAME, WINDOWS_ENTRY_SYMBOL).unwrap());
      assert!(pe_has_phencord_section(&buf));

      // Verify patched PE header, descriptors, DependentLoadFlags, cleared
      // Security/Bound, and valid checksum.
      let info = PeHeaderInfo::parse(&buf).unwrap();
      assert_eq!(info.num_sections, 3);
      assert_eq!(info.sections[2].name, PE_SECTION_NAME);
      assert_eq!(info.data_dir(&buf, PE_DIR_SECURITY), (0, 0));
      assert_eq!(info.data_dir(&buf, PE_DIR_BOUND_IMPORT), (0, 0));
      assert_eq!(
         rd_u16(&buf, 0x800 + LOAD_CONFIG_DEP_FLAGS_OFF),
         Some(0x0800 | LOAD_LIBRARY_SEARCH_APPLICATION_DIR)
      );

      let (imp_rva, imp_size) = info.data_dir(&buf, PE_DIR_IMPORT);
      assert_eq!(imp_size, 4 * 20); // 2 original + phencord.dll + null terminator
      let (imp_off, _) = info.rva_to_file_off(imp_rva).unwrap();
      let imp_off = imp_off as usize;

      // Existing descriptors preserved with stale bound timestamp cleared.
      assert_eq!(
         read_cstr_at_rva(&buf, &info, rd_u32(&buf, imp_off + 12).unwrap()),
         "kernel32.dll"
      );
      assert_eq!(rd_u32(&buf, imp_off + 4), Some(0));
      assert_eq!(
         read_cstr_at_rva(&buf, &info, rd_u32(&buf, imp_off + 20 + 12).unwrap()),
         "user32.dll"
      );
      // Phencord descriptor appended with valid ILT/IAT ->
      // IMAGE_IMPORT_BY_NAME("phencord_entry").
      let ph_off = imp_off + 40;
      assert_eq!(
         read_cstr_at_rva(&buf, &info, rd_u32(&buf, ph_off + 12).unwrap()),
         WINDOWS_DLL_NAME
      );
      let ilt_rva = rd_u32(&buf, ph_off).unwrap();
      let iat_rva = rd_u32(&buf, ph_off + 16).unwrap();
      let (ilt_off, _) = info.rva_to_file_off(ilt_rva).unwrap();
      let (iat_off, _) = info.rva_to_file_off(iat_rva).unwrap();
      let hint_rva = rd_u64(&buf, ilt_off as usize).unwrap() as u32;
      assert_eq!(rd_u64(&buf, iat_off as usize), Some(u64::from(hint_rva)));
      assert_eq!(rd_u64(&buf, ilt_off as usize + 8), Some(0));
      assert_eq!(rd_u64(&buf, iat_off as usize + 8), Some(0));
      assert_eq!(
         read_cstr_at_rva(&buf, &info, hint_rva + 2),
         WINDOWS_ENTRY_SYMBOL
      );
      // Null terminator descriptor present.
      assert!(buf[imp_off + 60..imp_off + 80].iter().all(|&b| b == 0));

      // Checksum matches recomputed streaming PE checksum.
      let stored_csum = info.checksum;
      let mut c = io::Cursor::new(&mut buf);
      assert_eq!(
         stream_pe_checksum(&mut c, info.checksum_off).unwrap(),
         stored_csum
      );

      // Offline PE parser still parses the patched binary cleanly.
      #[cfg(any(target_os = "windows", feature = "all-targets"))]
      {
         let parsed = crate::pe::parse_offline(&buf).unwrap();
         assert_eq!(parsed.format, crate::BinaryFormat::Pe);
      }

      // Second inject is a strict idempotent no-op.
      let after_first = buf.clone();
      assert!(!pe_inject_import_dll(&mut buf, WINDOWS_DLL_NAME, WINDOWS_ENTRY_SYMBOL).unwrap());
      assert_eq!(buf, after_first);

      // Remove restores the exact original signed PE bit-for-bit.
      assert!(pe_remove_import_dll(&mut buf).unwrap());
      assert!(!pe_has_phencord_section(&buf));
      assert_eq!(buf, orig);
      assert!(!pe_remove_import_dll(&mut buf).unwrap());
   }
}

#[test]
fn pe_import_file_streaming_roundtrip() {
   let orig = synthetic_pe64(PE_MACHINE_AMD64, 0, true);
   let path = std::env::temp_dir().join(format!("phencord-pe-test-{}.exe", std::process::id()));
   fs::write(&path, &orig).unwrap();

   let mut f = fs::OpenOptions::new()
      .read(true)
      .write(true)
      .open(&path)
      .unwrap();
   assert!(pe_inject_import_file(&mut f, WINDOWS_DLL_NAME, WINDOWS_ENTRY_SYMBOL).unwrap());
   assert!(!pe_inject_import_file(&mut f, WINDOWS_DLL_NAME, WINDOWS_ENTRY_SYMBOL).unwrap());
   assert!(pe_remove_import_file(&mut f).unwrap());
   drop(f);

   let restored = fs::read(&path).unwrap();
   let _ = fs::remove_file(&path);
   assert_eq!(restored, orig);
}

#[test]
fn pe_inject_rejects_malformed_headers_and_missing_padding() {
   // Non-PE buffer rejected.
   let mut garbage = vec![0u8; 4096];
   assert!(pe_inject_import_dll(&mut garbage, WINDOWS_DLL_NAME, WINDOWS_ENTRY_SYMBOL).is_err());

   // 32-bit PE (magic 0x10b) rejected.
   let mut pe32 = synthetic_pe64(PE_MACHINE_AMD64, 0, false);
   wr_u16(&mut pe32, 0x80 + 4 + 20, 0x10B);
   assert!(pe_inject_import_dll(&mut pe32, WINDOWS_DLL_NAME, WINDOWS_ENTRY_SYMBOL).is_err());

   // Non-zero bytes in header slot after section table rejected without
   // corrupting buffer.
   let mut dirty_pad = synthetic_pe64(PE_MACHINE_AMD64, 0, false);
   let new_sect_off = 0x80 + 4 + 20 + 240 + 2 * 40;
   dirty_pad[new_sect_off] = 0xFF;
   assert!(pe_inject_import_dll(&mut dirty_pad, WINDOWS_DLL_NAME, WINDOWS_ENTRY_SYMBOL).is_err());

   // Unterminated import directory rejected.
   let mut bad_imp = synthetic_pe64(PE_MACHINE_AMD64, 0, false);
   bad_imp[0x628..0xA00].fill(0x11);
   assert!(pe_inject_import_dll(&mut bad_imp, WINDOWS_DLL_NAME, WINDOWS_ENTRY_SYMBOL).is_err());
}

#[test]
fn resolve_executable_supports_linux_2_0_101686_bin_discord_phoenix_layout() {
   let root =
      std::env::temp_dir().join(format!("phencord-linux-layout-test-{}", std::process::id()));
   let _ = fs::remove_dir_all(&root);
   let bin_dir = root.join("bin");
   fs::create_dir_all(&bin_dir).unwrap();

   let elf_bin = bin_dir.join("discord-phoenix");
   let wrapper = root.join("DiscordDevelopment");
   fs::write(&elf_bin, b"\x7fELF\x02\x01\x01\x00").unwrap();
   fs::write(
      &wrapper,
      "#!/bin/sh\nexec \"$(dirname \"$0\")/bin/discord-phoenix\" \"$@\"\n",
   )
   .unwrap();

   // Directory, shell wrapper, and direct ELF path all resolve to
   // `bin/discord-phoenix`.
   assert_eq!(resolve_executable(&root).unwrap(), elf_bin);
   assert_eq!(resolve_executable(&wrapper).unwrap(), elf_bin);
   assert_eq!(resolve_executable(&elf_bin).unwrap(), elf_bin);

   // Legacy layout where root `DiscordDevelopment` is itself an ELF binary
   // stays intact, even when a large ELF sits beside a `bin/discord-phoenix`
   // file (bounded prefix read).
   let legacy = root.join("legacy");
   fs::create_dir_all(legacy.join("bin")).unwrap();
   fs::write(
      legacy.join("bin/discord-phoenix"),
      b"\x7fELF\x02\x01\x01\x00",
   )
   .unwrap();
   let legacy_elf = legacy.join("DiscordDevelopment");
   let mut big_elf = vec![0u8; 64 * 1024];
   big_elf[..8].copy_from_slice(b"\x7fELF\x02\x01\x01\x00");
   // Embed `discord-phoenix` past the 4 KiB bounded prefix; must still be
   // treated as ELF.
   big_elf[8192..8207].copy_from_slice(b"discord-phoenix");
   fs::write(&legacy_elf, &big_elf).unwrap();
   assert_eq!(resolve_executable(&legacy_elf).unwrap(), legacy_elf);

   let _ = fs::remove_dir_all(&root);
}

/// Packages for Linux put such a link into `/usr/bin`.
#[cfg(unix)]
#[test]
fn a_link_to_discord_leads_to_the_program_and_stays_a_link() {
   let root = std::env::temp_dir().join(format!("phencord-link-test-{}", std::process::id()));
   let _ = fs::remove_dir_all(&root);
   let dir = root.join("opt/discord-development");
   let bin = root.join("usr/bin");
   let resources = if cfg!(target_os = "macos") {
      root.join("opt/Resources")
   } else {
      dir.join("resources")
   };
   for dir in [&dir, &bin, &resources] {
      fs::create_dir_all(dir).unwrap();
   }
   let program = dir.join("DiscordDevelopment");
   let link = bin.join("discord-development");
   let library = root.join("libphencord.so");
   fs::write(&program, b"\x7fELF\x02\x01\x01\x00").unwrap();
   fs::write(&library, b"library").unwrap();
   std::os::unix::fs::symlink(&program, &link).unwrap();

   fs::write(resources.join("app.asar"), b"").unwrap();
   let said = refuse_usual_discord(&link).unwrap_err().to_string();
   assert!(said.starts_with("This is the usual Discord."), "{said}");
   fs::remove_file(resources.join("app.asar")).unwrap();
   refuse_usual_discord(&link).unwrap();

   // As `patch_install` and `unpatch_install` do on Linux.
   let exe = resolve_executable(&link).unwrap();
   assert_eq!(exe, fs::canonicalize(&program).unwrap());
   let backup = phencord_orig_path(&program);
   let only_the_link_is_in_bin = || {
      assert_eq!(fs::read_link(&link).unwrap(), program);
      assert_eq!(fs::read_dir(&bin).unwrap().count(), 1);
   };
   linux::patch_install(&exe, exe.parent().unwrap(), &library).unwrap();
   only_the_link_is_in_bin();
   assert!(is_elf_file(&backup).unwrap());
   assert!(!is_elf_file(&program).unwrap());
   assert_eq!(resolve_executable(&link).unwrap(), exe);
   linux::unpatch_install(&exe, exe.parent().unwrap()).unwrap();
   only_the_link_is_in_bin();
   assert!(is_elf_file(&program).unwrap());
   assert!(!backup.exists());

   // The program can be a script that starts the one in `bin`.
   let inner = dir.join("bin/discord-phoenix");
   fs::create_dir_all(inner.parent().unwrap()).unwrap();
   fs::rename(&program, &inner).unwrap();
   fs::write(
      &program,
      "#!/bin/sh\nexec \"$(dirname \"$0\")/bin/discord-phoenix\" \"$@\"\n",
   )
   .unwrap();
   assert_eq!(
      resolve_executable(&link).unwrap(),
      fs::canonicalize(&inner).unwrap()
   );

   let _ = fs::remove_dir_all(&root);
}

/// The least that `codesign` takes for a program, with room for the library of
/// Phencord. The programs of macOS have none.
#[cfg(target_os = "macos")]
fn signable_macho() -> Vec<u8> {
   let mut buf = vec![0u8; 0x4010];
   wr_u32(&mut buf, 0, MH_MAGIC_64);
   wr_u32(&mut buf, 4, 0x0100_000C); // arm64
   wr_u32(&mut buf, 12, 2); // a program
   wr_u32(&mut buf, 16, 2); // ncmds
   wr_u32(&mut buf, 20, 2 * 72); // sizeofcmds
   for (at, name, start, len) in [
      (32, b"__TEXT".as_slice(), 0, 0x4000),
      (32 + 72, b"__LINKEDIT", 0x4000, 0x10),
   ] {
      wr_u32(&mut buf, at, LC_SEGMENT_64);
      wr_u32(&mut buf, at + 4, 72);
      buf[at + 8..at + 8 + name.len()].copy_from_slice(name);
      wr_u64(&mut buf, at + 24, 0x1_0000_0000 + start); // vmaddr
      wr_u64(&mut buf, at + 32, 0x4000); // vmsize
      wr_u64(&mut buf, at + 40, start); // fileoff
      wr_u64(&mut buf, at + 48, len); // filesize
   }
   buf
}

/// Signs without a key, so nothing is asked and no keychain is touched.
#[cfg(target_os = "macos")]
#[test]
fn a_discord_that_does_not_match_its_signature_is_noticed() {
   let root = std::env::temp_dir().join(format!("phencord-signature-test-{}", std::process::id()));
   let _ = fs::remove_dir_all(&root);
   let app = root.join("Discord Development.app");
   let exe = app.join("Contents/MacOS/Discord Development");
   let library = exe.with_file_name("libphencord.dylib");
   let voice = app.join("Contents/Frameworks/libdiscord_media_core.dylib");
   fs::create_dir_all(exe.parent().unwrap()).unwrap();
   fs::create_dir_all(voice.parent().unwrap()).unwrap();
   fs::write(
      app.join("Contents/Info.plist"),
      "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleExecutable</key>\
       <string>Discord Development</string><key>CFBundleIdentifier</key><string>test</string>\
       </dict></plist>",
   )
   .unwrap();
   let mut program = signable_macho();
   let sign = || {
      let run = std::process::Command::new("/usr/bin/codesign")
         .args(["--force", "--deep", "--sign", "-", "--"])
         .arg(&app)
         .output()
         .unwrap();
      assert!(run.status.success(), "{run:?}");
   };
   fs::write(&exe, &program).unwrap();
   fs::copy("/usr/bin/true", &voice).unwrap();
   sign();
   assert!(is_startable(&app));
   // Discord without Phencord does not load what lies beside it.
   fs::write(&library, b"broken").unwrap();
   assert!(is_startable(&app));

   macho_inject_load_dylib(&mut program, MACOS_DYLIB_LOAD_PATH).unwrap();
   fs::write(&exe, &program).unwrap();
   fs::copy("/usr/bin/true", &library).unwrap();
   sign();
   assert!(is_startable(&app));
   assert!(is_startable(&exe));

   // The updater inside Discord does this.
   fs::copy("/usr/bin/false", &library).unwrap();
   assert!(is_startable(&app));

   // The installer has changed one of these and could not sign it.
   for changed in [&voice, &exe, &library] {
      let signed = fs::read(changed).unwrap();
      let mut other = signed.clone();
      other[40] ^= 1;
      fs::write(changed, other).unwrap();
      assert!(!is_startable(&app), "{}", changed.display());
      assert!(!is_startable(&exe), "{}", changed.display());
      fs::write(changed, signed).unwrap();
      assert!(is_startable(&app));
   }

   // Discord looks for the library and ends when it is not there.
   fs::remove_file(&library).unwrap();
   assert!(!is_startable(&app));
   assert!(!is_startable(&exe));

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn resolve_executable_and_wrapper_prefer_stable_names_over_development() {
   let root = std::env::temp_dir().join(format!("phencord-stable-names-{}", std::process::id()));
   let _ = fs::remove_dir_all(&root);

   // Linux Stable wrapper script named `Discord` resolves to
   // `bin/discord-phoenix`.
   let linux = root.join("linux");
   fs::create_dir_all(linux.join("bin")).unwrap();
   let linux_elf = linux.join("bin/discord-phoenix");
   let linux_wrapper = linux.join("Discord");
   fs::write(&linux_elf, b"\x7fELF\x02\x01\x01\x00").unwrap();
   fs::write(
      &linux_wrapper,
      "#!/bin/sh\nexec \"$(dirname \"$0\")/bin/discord-phoenix\" \"$@\"\n",
   )
   .unwrap();
   assert_eq!(resolve_executable(&linux_wrapper).unwrap(), linux_elf);
   assert_eq!(resolve_executable(&linux).unwrap(), linux_elf);

   // Windows directory containing both Stable and Development prefers Stable.
   let win = root.join("win");
   fs::create_dir_all(&win).unwrap();
   let win_stable = win.join("Discord.exe");
   let win_dev = win.join("DiscordDevelopment.exe");
   fs::write(&win_stable, b"MZ\x90\x00").unwrap();
   fs::write(&win_dev, b"MZ\x90\x00").unwrap();
   assert_eq!(resolve_executable(&win).unwrap(), win_stable);
   fs::remove_file(&win_stable).unwrap();
   assert_eq!(resolve_executable(&win).unwrap(), win_dev);

   // macOS parent directory containing Discord Phoenix.app and Discord
   // Development.app prefers Discord Phoenix.app; an in-place updated Discord
   // Development.app with Contents/MacOS/Discord also resolves.
   let mac = root.join("mac");
   let phoenix_exe = mac.join("Discord Phoenix.app/Contents/MacOS/Discord");
   let dev_stable_exe = mac.join("Discord Development.app/Contents/MacOS/Discord");
   fs::create_dir_all(phoenix_exe.parent().unwrap()).unwrap();
   fs::create_dir_all(dev_stable_exe.parent().unwrap()).unwrap();
   fs::write(&phoenix_exe, b"macho").unwrap();
   fs::write(&dev_stable_exe, b"macho").unwrap();
   assert_eq!(resolve_executable(&mac).unwrap(), phoenix_exe);
   fs::remove_dir_all(mac.join("Discord Phoenix.app")).unwrap();
   assert_eq!(resolve_executable(&mac).unwrap(), dev_stable_exe);

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn refuse_usual_discord_blocks_electron_starter_and_embedded_phoenix_copies() {
   let root = std::env::temp_dir().join(format!("phencord-refuse-reg-{}", std::process::id()));
   let _ = fs::remove_dir_all(&root);

   // 1. Windows Squirrel starter beside Update.exe (file and directory).
   let win_reg = root.join("LocalAppData/Discord");
   fs::create_dir_all(&win_reg).unwrap();
   let starter = win_reg.join("Discord.exe");
   fs::write(&starter, b"MZ\x90\x00").unwrap();
   fs::write(win_reg.join("Update.exe"), b"MZ\x90\x00").unwrap();
   for target in [&starter, &win_reg] {
      let msg = refuse_usual_discord(target).unwrap_err().to_string();
      assert!(
         msg.contains("regular Discord") && msg.contains("own copy"),
         "{msg}"
      );
   }

   // 2. Windows Phoenix inside regular Discord (`phoenix-<ver>` beside
   //    Update.exe).
   let win_reg_phx_dir = win_reg.join("phoenix-2.0.102170");
   fs::create_dir_all(&win_reg_phx_dir).unwrap();
   let win_reg_phx_exe = win_reg_phx_dir.join("Discord.exe");
   fs::write(&win_reg_phx_exe, b"MZ\x90\x00").unwrap();
   for target in [&win_reg_phx_exe, &win_reg_phx_dir] {
      let msg = refuse_usual_discord(target).unwrap_err().to_string();
      assert!(
         msg.contains("regular Discord") && msg.contains("own copy"),
         "{msg}"
      );
   }

   // 3. macOS Phoenix inside regular Discord's data folder
   // (`Library/Application Support/discord/phoenix-<ver>/Discord.app`).
   let mac_reg_phx_dir = root.join("Library/Application Support/discord/phoenix-2.0.102170");
   let mac_reg_app = mac_reg_phx_dir.join("Discord.app");
   let mac_reg_exe = mac_reg_app.join("Contents/MacOS/Discord");
   fs::create_dir_all(mac_reg_exe.parent().unwrap()).unwrap();
   fs::write(&mac_reg_exe, b"macho").unwrap();
   for target in [&mac_reg_app, &mac_reg_exe, &mac_reg_phx_dir] {
      let msg = refuse_usual_discord(target).unwrap_err().to_string();
      assert!(
         msg.contains("regular Discord") && msg.contains("own copy"),
         "{msg}"
      );
   }

   // 4. Standalone Phencord copies (Windows managed dir, macOS Applications,
   // macOS Phencord home fallback) MUST be allowed.
   let win_ours = root.join("LocalAppData/Phencord/phoenix");
   fs::create_dir_all(&win_ours).unwrap();
   fs::write(win_ours.join("Discord.exe"), b"MZ\x90\x00").unwrap();
   refuse_usual_discord(&win_ours).unwrap();

   let mac_ours = root.join("Applications/Discord Phoenix.app/Contents/MacOS/Discord");
   fs::create_dir_all(mac_ours.parent().unwrap()).unwrap();
   fs::write(&mac_ours, b"macho").unwrap();
   refuse_usual_discord(root.join("Applications/Discord Phoenix.app").as_path()).unwrap();

   let mac_managed = root.join(
      "Library/Application Support/Phencord/phoenix/Discord Phoenix.app/Contents/MacOS/Discord",
   );
   fs::create_dir_all(mac_managed.parent().unwrap()).unwrap();
   fs::write(&mac_managed, b"macho").unwrap();
   refuse_usual_discord(&mac_managed).unwrap();

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn macos_plist_rewrites_stable_identity_only_and_preserves_nested_dicts() {
   let stable_plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
\t<key>CFBundleDisplayName</key>\n\
\t<string>Discord</string>\n\
\t<key>CFBundleExecutable</key>\n\
\t<string>Discord</string>\n\
\t<key>CFBundleIdentifier</key>\n\
\t<string>com.hnc.Discord</string>\n\
\t<key>CFBundleName</key>\n\
\t<string>Discord</string>\n\
\t<key>NSServices</key>\n\
\t<array>\n\
\t\t<dict>\n\
\t\t\t<key>CFBundleName</key>\n\
\t\t\t<string>NestedKeep</string>\n\
\t\t\t<key>NSRequiredContext</key>\n\
\t\t\t<dict/>\n\
\t\t</dict>\n\
\t</array>\n\
</dict>\n\
</plist>\n";

   let rewritten = macos_plist::rewrite_plist_identity_xml(stable_plist)
      .unwrap()
      .expect("Stable plist must be rewritten");
   assert!(
      rewritten
         .contains("<key>CFBundleIdentifier</key>\n\t<string>com.hnc.DiscordDevelopment</string>")
   );
   assert!(rewritten.contains("<key>CFBundleName</key>\n\t<string>Discord Phoenix</string>"));
   assert!(
      rewritten.contains("<key>CFBundleDisplayName</key>\n\t<string>Discord Phoenix</string>")
   );
   // Executable name and nested dict keys stay untouched.
   assert!(rewritten.contains("<key>CFBundleExecutable</key>\n\t<string>Discord</string>"));
   assert!(rewritten.contains("<key>CFBundleName</key>\n\t\t\t<string>NestedKeep</string>"));

   // Second run is a strict no-op (already com.hnc.DiscordDevelopment).
   assert_eq!(
      macos_plist::rewrite_plist_identity_xml(&rewritten).unwrap(),
      None
   );

   // Canary / Development bundles are never rewritten.
   let canary = stable_plist.replace("com.hnc.Discord", "com.hnc.DiscordCanary");
   assert_eq!(
      macos_plist::rewrite_plist_identity_xml(&canary).unwrap(),
      None
   );

   // Missing CFBundleName / CFBundleDisplayName keys are inserted at root
   // level.
   let minimal = "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>\
      <key>CFBundleIdentifier</key><string>com.hnc.Discord</string></dict></plist>";
   let expanded = macos_plist::rewrite_plist_identity_xml(minimal)
      .unwrap()
      .expect("minimal plist must be rewritten");
   assert!(expanded.contains("com.hnc.DiscordDevelopment"));
   assert!(expanded.contains("<key>CFBundleName</key>\n\t<string>Discord Phoenix</string>"));
   assert!(expanded.contains("<key>CFBundleDisplayName</key>\n\t<string>Discord Phoenix</string>"));

   // Disk helper rewrites atomically, is idempotent, and rejects symlinks.
   let root = std::env::temp_dir().join(format!("phencord-plist-disk-{}", std::process::id()));
   let _ = fs::remove_dir_all(&root);
   let app = root.join("Discord Phoenix.app");
   let plist = app.join("Contents/Info.plist");
   fs::create_dir_all(plist.parent().unwrap()).unwrap();
   fs::write(&plist, stable_plist).unwrap();
   assert!(macos_plist::ensure_macos_bundle_identity(&app).unwrap());
   assert!(!macos_plist::ensure_macos_bundle_identity(&app).unwrap());
   let on_disk = fs::read_to_string(&plist).unwrap();
   assert!(on_disk.contains("com.hnc.DiscordDevelopment"));
   assert!(on_disk.contains("Discord Phoenix"));
   #[cfg(unix)]
   {
      let outside = root.join("outside.plist");
      fs::write(&outside, stable_plist).unwrap();
      fs::remove_file(&plist).unwrap();
      std::os::unix::fs::symlink(&outside, &plist).unwrap();
      assert!(macos_plist::ensure_macos_bundle_identity(&app).is_err());
      assert!(
         fs::read_to_string(&outside)
            .unwrap()
            .contains("<string>com.hnc.Discord</string>")
      );
   }
   let _ = fs::remove_dir_all(&root);
}

/// Tests the macOS patch -> unpatch -> patch roundtrip with ad-hoc signing so
/// no keychain is touched and `codesign` verifies the rewritten identity.
#[cfg(target_os = "macos")]
#[test]
fn macos_patch_rewrites_stable_identity_before_signing_and_roundtrips_unpatch_repatch() {
   let root = std::env::temp_dir().join(format!(
      "phencord-macos-identity-roundtrip-{}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&root);
   let app = root.join("Discord Phoenix.app");
   let exe = app.join("Contents/MacOS/Discord");
   let plist_path = app.join("Contents/Info.plist");
   let loader = root.join("libphencord.dylib");
   fs::create_dir_all(exe.parent().unwrap()).unwrap();
   fs::write(
      &plist_path,
      "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
       <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
       \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
       <plist version=\"1.0\"><dict>\n\
       <key>CFBundleExecutable</key><string>Discord</string>\n\
       <key>CFBundleIdentifier</key><string>com.hnc.Discord</string>\n\
       <key>CFBundleName</key><string>Discord</string>\n\
       <key>CFBundleDisplayName</key><string>Discord</string>\n\
       <key>CFBundlePackageType</key><string>APPL</string>\n\
       </dict></plist>\n",
   )
   .unwrap();
   fs::write(&exe, signable_macho()).unwrap();
   fs::copy("/usr/bin/true", &loader).unwrap();

   let adhoc_sign = |target: &Path| -> Result<MacosSignMode> {
      let out = std::process::Command::new("/usr/bin/codesign")
         .args(["--force", "--deep", "--sign", "-", "--"])
         .arg(target)
         .output()?;
      if !out.status.success() {
         bail!(
            "ad-hoc codesign failed: {}",
            String::from_utf8_lossy(&out.stderr)
         );
      }
      Ok(MacosSignMode::AdHocFallback)
   };

   let read_codesign_id = |target: &Path| -> String {
      let out = std::process::Command::new("/usr/bin/codesign")
         .args(["-dv", "--"])
         .arg(target)
         .output()
         .unwrap();
      assert!(out.status.success(), "{out:?}");
      let combined = format!(
         "{}\n{}",
         String::from_utf8_lossy(&out.stdout),
         String::from_utf8_lossy(&out.stderr)
      );
      combined
         .lines()
         .find_map(|l| l.strip_prefix("Identifier=").map(str::to_owned))
         .expect("Identifier line missing")
   };

   // Pre-sign stock bundle so it starts with Identifier=com.hnc.Discord.
   adhoc_sign(&app).unwrap();
   assert_eq!(read_codesign_id(&app), "com.hnc.Discord");

   // 1. Patch: Info.plist MUST already be rewritten BEFORE signer runs.
   let mut plist_seen_by_signer = String::new();
   macho::patch_install_with_signer(&app, &exe, exe.parent().unwrap(), &loader, |target| {
      plist_seen_by_signer = fs::read_to_string(target.join("Contents/Info.plist"))?;
      adhoc_sign(target)
   })
   .unwrap();
   assert!(
      plist_seen_by_signer.contains("com.hnc.DiscordDevelopment"),
      "Info.plist must be rewritten before codesign runs"
   );
   assert!(plist_seen_by_signer.contains("Discord Phoenix"));
   assert!(is_patched(&app));
   assert!(is_startable(&app));
   assert_eq!(read_codesign_id(&app), "com.hnc.DiscordDevelopment");
   // Verify rewritten Info.plist passes Apple's `plutil -lint`.
   let lint = std::process::Command::new("/usr/bin/plutil")
      .args(["-lint", "--"])
      .arg(&plist_path)
      .output()
      .unwrap();
   assert!(lint.status.success(), "{lint:?}");

   // 2. Unpatch: removes LC_LOAD_DYLIB + dylib, keeps identity, stays
   //    startable.
   macho::unpatch_install_with_signer(&app, &exe, exe.parent().unwrap(), adhoc_sign).unwrap();
   assert!(!is_patched(&app));
   assert!(is_startable(&app));
   assert_eq!(read_codesign_id(&app), "com.hnc.DiscordDevelopment");
   let after_unpatch = fs::read_to_string(&plist_path).unwrap();
   assert!(after_unpatch.contains("com.hnc.DiscordDevelopment"));
   assert!(after_unpatch.contains("Discord Phoenix"));

   // 3. Patch again: succeeds cleanly with the same identity.
   macho::patch_install_with_signer(&app, &exe, exe.parent().unwrap(), &loader, adhoc_sign)
      .unwrap();
   assert!(is_patched(&app));
   assert!(is_startable(&app));
   assert_eq!(read_codesign_id(&app), "com.hnc.DiscordDevelopment");

   let _ = fs::remove_dir_all(&root);
}
