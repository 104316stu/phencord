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

   // Ambiguous: both functions reference both anchors -> section_rva fails closed.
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
