//! Unit tests for `locate_settings` anchor resolution.

use std::collections::HashSet;

use super::locate_settings_from_refs;
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   CodeRef,
   PointerMode,
   Section,
};

fn build_section_img(arch: Arch, format: BinaryFormat, text: &[u8]) -> BinaryImage<'_> {
   let base = 0x1_0000_1000u64;
   BinaryImage {
      format,
      arch,
      base_va: base,
      slide: 0,
      text: Section {
         name:       ".text".to_owned(),
         va:         base,
         bytes:      text,
         executable: true,
      },
      rodata: Vec::new(),
      data: Vec::new(),
      function_starts: vec![base, base + 0x40, base + 0x80],
      pointer_mode: PointerMode::Direct,
      relocs: Vec::new(),
      build_id: None,
   }
}

#[test]
fn locates_section_without_privacy_loading_and_rejects_multi_intersection() {
   // Arm64 `ldrb w8, [x22, #0x3c8]; ret` at base, dummy decoy at base+0x40.
   let mut arm = vec![0u8; 0x80];
   arm[0..4].copy_from_slice(&0x394F_22C8u32.to_le_bytes()); // ldrb w8, [x22, #0x3c8]
   arm[4..8].copy_from_slice(&0xD65F_03C0u32.to_le_bytes()); // ret
   arm[0x40..0x44].copy_from_slice(&0xD65F_03C0u32.to_le_bytes());
   let img = build_section_img(Arch::Arm64, BinaryFormat::MachO, &arm);

   let empty = HashSet::new();
   let billing = HashSet::from([0x2000u64]);
   let notif = HashSet::from([0x2008u64]);
   let refs = vec![
      CodeRef {
         insn_va:   img.base_va,
         target_va: 0x2000,
      },
      CodeRef {
         insn_va:   img.base_va + 4,
         target_va: 0x2008,
      },
      // Decoy references billing-loading only (not notifications-loading).
      CodeRef {
         insn_va:   img.base_va + 0x40,
         target_va: 0x2000,
      },
   ];
   let sigs = locate_settings_from_refs(
      &img, &empty, &billing, &notif, &empty, &empty, &empty, &empty, &empty, &refs,
   )
   .expect("billing-loading + notifications-loading resolves section");
   assert_eq!(sigs.section_rva, Some(0));
   assert_eq!(sigs.page_offset, Some(0x3C8));

   // Ambiguous: both functions reference both anchors -> section_rva fails
   // closed.
   let mut ambig_refs = refs;
   ambig_refs.push(CodeRef {
      insn_va:   img.base_va + 0x40,
      target_va: 0x2008,
   });
   let res = locate_settings_from_refs(
      &img,
      &empty,
      &billing,
      &notif,
      &empty,
      &empty,
      &empty,
      &empty,
      &empty,
      &ambig_refs,
   );
   assert!(res.is_err());
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn locates_section_without_privacy_loading_x64() {
   let empty = HashSet::new();
   let billing = HashSet::from([0x2000u64]);
   let notif = HashSet::from([0x2008u64]);
   // Equivalent x64 PE `movzx eax, byte ptr [rbx + 0x3d0]; ret`.
   let mut x64 = vec![0x90u8; 0x80];
   x64[0..7].copy_from_slice(&[0x0F, 0xB6, 0x83, 0xD0, 0x03, 0x00, 0x00]);
   x64[7] = 0xC3;
   let x_img = build_section_img(Arch::X64, BinaryFormat::Pe, &x64);
   let x_refs = vec![
      CodeRef {
         insn_va:   x_img.base_va,
         target_va: 0x2000,
      },
      CodeRef {
         insn_va:   x_img.base_va + 7,
         target_va: 0x2008,
      },
   ];
   let x_sigs = locate_settings_from_refs(
      &x_img, &empty, &billing, &notif, &empty, &empty, &empty, &empty, &empty, &x_refs,
   )
   .expect("x64 billing-loading resolves section");
   assert_eq!(x_sigs.section_rva, Some(0));
   assert_eq!(x_sigs.page_offset, Some(0x3D0));
}

#[test]
fn page_setter_falls_through_direct_decoy_to_delegated_setter_with_select() {
   // Layout (arm64 Mach-O):
   // - decoy_direct @ +0x000 (0x20): `strb w1, [x0, #0x3c8]; ret` (no select
   //   caller)
   // - helper       @ +0x040 (0x90): `strb w1, [x20, #0x3c8]; ret`
   //   (0x80..=0x300)
   // - delegated    @ +0x100 (0x20): `bl helper; bl page_changed; b notify`
   // - page_changed @ +0x140 (0x420): `ret`
   // - select_fn    @ +0x580 (0x100): `ret`
   // - caller       @ +0x680 (0x40): `bl select_fn; cmp w0, #2; b.ne +8; bl
   //   delegated; ret`
   // - notify       @ +0x6c0 (0x20): `ret`
   let base = 0x1_0000_1000u64;
   let mut text = vec![0u8; 0x700];
   let put = |buf: &mut [u8], off: usize, word: u32| {
      buf[off..off + 4].copy_from_slice(&word.to_le_bytes());
   };
   let bl = |from: u64, to: u64| -> u32 {
      let disp = ((to as i64 - from as i64) >> 2) as u32 & 0x03FF_FFFF;
      0x9400_0000 | disp
   };
   let b = |from: u64, to: u64| -> u32 {
      let disp = ((to as i64 - from as i64) >> 2) as u32 & 0x03FF_FFFF;
      0x1400_0000 | disp
   };

   // decoy_direct @ +0x000
   put(&mut text, 0x000, 0x390F_2001); // strb w1, [x0, #0x3c8]
   put(&mut text, 0x004, 0xD65F_03C0); // ret
   // helper @ +0x040 (len 0x90)
   put(&mut text, 0x040, 0x390F_2281); // strb w1, [x20, #0x3c8]
   put(&mut text, 0x044, 0xD65F_03C0);
   // delegated setter @ +0x100
   put(&mut text, 0x100, bl(base + 0x100, base + 0x040));
   put(&mut text, 0x104, bl(base + 0x104, base + 0x140));
   put(&mut text, 0x108, b(base + 0x108, base + 0x6C0));
   // page_changed @ +0x140 (len 0x420)
   put(&mut text, 0x140, 0xD65F_03C0);
   // select_fn @ +0x580 (len 0x100)
   put(&mut text, 0x580, 0xD65F_03C0);
   // caller @ +0x680
   put(&mut text, 0x680, bl(base + 0x680, base + 0x580));
   put(&mut text, 0x684, 0x7100_081F); // cmp w0, #2
   put(&mut text, 0x688, 0x5400_0041); // b.ne +8
   put(&mut text, 0x68C, bl(base + 0x68C, base + 0x100));
   put(&mut text, 0x690, 0xD65F_03C0);
   // notify @ +0x6c0
   put(&mut text, 0x6C0, 0xD65F_03C0);

   let img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         base,
      slide:           0,
      text:            Section {
         name:       ".text".to_owned(),
         va:         base,
         bytes:      &text,
         executable: true,
      },
      rodata:          Vec::new(),
      data:            Vec::new(),
      function_starts: vec![
         base,
         base + 0x040,
         base + 0x100,
         base + 0x140,
         base + 0x580,
         base + 0x680,
         base + 0x6C0,
      ],
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let (setter, page_changed, select, notify) = super::navigation::locate_page_setters(&img, 0x3C8);
   assert_eq!(setter, Some(0x100));
   assert_eq!(page_changed, Some(0x140));
   assert_eq!(select, Some(0x580));
   assert_eq!(notify, Some(0x6C0));
}
