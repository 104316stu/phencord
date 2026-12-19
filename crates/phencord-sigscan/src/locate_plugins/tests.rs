#[test]
fn arm64_loading_quote_b_hi_to_b_al_preserves_target() {
   // Real instruction from macOS Discord Phoenix `LoadingView::render`: `b.hi
   // +0xeb4`
   let orig: u32 = 0x5400_75A8;
   assert_eq!(orig & 0xFF00_001F, 0x5400_0008);
   let patched = (orig & !0xF) | 0xE;
   assert_eq!(patched, 0x5400_75AE); // `b.al +0xeb4`
   // Branch offset imm19 (bits 5..24) must remain unchanged.
   assert_eq!(patched & 0x00FF_FFE0, orig & 0x00FF_FFE0);
}

#[test]
fn x64_loading_quote_ja_to_nop_jmp_preserves_rel32() {
   // Real instruction from Windows Discord Phoenix `LoadingView::render`: `ja
   // +0x1f80`
   let orig = [0x0Fu8, 0x87, 0x80, 0x1F, 0x00, 0x00];
   let mut patched = orig;
   patched[0] = 0x90; // `nop`
   patched[1] = 0xE9; // `jmp rel32`
   assert_eq!(patched, [0x90, 0xE9, 0x80, 0x1F, 0x00, 0x00]);
   assert_eq!(&patched[2..6], &orig[2..6]);
}

#[test]
fn typing_dots_call_skip_patches_zero_return_register() {
   // ARM64 `mov w0, #0`
   assert_eq!(0x5280_0000u32.to_le_bytes(), [0x00, 0x00, 0x80, 0x52]);
   // x86_64 `xor eax, eax; nop; nop; nop` (exact 5-byte replacement for `call
   // rel32`)
   let x64_patch = [0x31u8, 0xC0, 0x90, 0x90, 0x90];
   assert_eq!(x64_patch.len(), 5);
}

#[test]
fn find_location_slots_by_suffix_resolves_elf64_rela_relocs() {
   use crate::image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      RelativeReloc,
      Section,
   };

   let base = 0x0u64;
   let path_str = b"crates/voice/src/user_volume.rs";
   let mut rel_ro = [0u8; 24];
   // Raw pointer bytes are zero in offline ELF64 RELA; pointer comes from
   // `relocs`.
   rel_ro[8..16].copy_from_slice(&(path_str.len() as u64).to_le_bytes());
   rel_ro[16..20].copy_from_slice(&42u32.to_le_bytes()); // line
   rel_ro[20..24].copy_from_slice(&7u32.to_le_bytes()); // col

   let img = BinaryImage {
      format:          BinaryFormat::Elf,
      arch:            Arch::X64,
      base_va:         base,
      slide:           0,
      text:            Section {
         name:       ".text".to_owned(),
         va:         0x1000,
         bytes:      &[0xC3],
         executable: true,
      },
      rodata:          vec![Section {
         name:       ".rodata".to_owned(),
         va:         0x2000,
         bytes:      path_str,
         executable: false,
      }],
      data:            vec![Section {
         name:       ".data.rel.ro".to_owned(),
         va:         0x3000,
         bytes:      &rel_ro,
         executable: false,
      }],
      function_starts: vec![0x1000],
      pointer_mode:    PointerMode::Direct,
      relocs:          vec![RelativeReloc {
         va:        0x3000,
         target_va: 0x2000,
      }],
   };

   let slots = super::find_location_slots_by_suffix(&img, b"user_volume.rs");
   assert!(
      slots.contains(&0x3000),
      "expected ELF64 RELA Location slot 0x3000"
   );
   assert!(super::find_location_slots_by_suffix(&img, b"other.rs").is_empty());
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn gateway_dispatch_x64_rejects_oversized_apply_batch_candidates() {
   use crate::image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      Section,
   };

   fn make_img(text: &[u8]) -> BinaryImage<'_> {
      BinaryImage {
         format:          BinaryFormat::Elf,
         arch:            Arch::X64,
         base_va:         0,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         0x1000,
            bytes:      text,
            executable: true,
         },
         rodata:          vec![],
         data:            vec![],
         function_starts: vec![0x1000],
         pointer_mode:    PointerMode::Direct,
         relocs:          vec![],
      }
   }

   // Compact `gateway_dispatch`: `push rbp; sub rsp, 0x80; mov byte ptr [rdi],
   // 0x2a; ret`.
   let mut normal = vec![0x90u8; 0x100];
   normal[..11].copy_from_slice(&[
      0x55, 0x48, 0x81, 0xEC, 0x80, 0x00, 0x00, 0x00, 0xC6, 0x07, 0x2A,
   ]);
   normal[0xFF] = 0xC3;
   assert_eq!(
      super::audio_voice::locate_gateway_dispatch(&make_img(&normal), &[0x1008]),
      Some(0x1000),
      "normal-sized x86_64 candidate with '*' store must still match"
   );

   // Oversized `apply_batch`-sized candidate (> 0x2000 bytes) with small stack
   // frame and inlined `0x2a`.
   let mut huge = vec![0x90u8; 0x2100];
   huge[..11].copy_from_slice(&[
      0x55, 0x48, 0x81, 0xEC, 0x80, 0x00, 0x00, 0x00, 0xC6, 0x07, 0x2A,
   ]);
   huge[0x20FF] = 0xC3;
   assert_eq!(
      super::audio_voice::locate_gateway_dispatch(&make_img(&huge), &[0x1008]),
      None,
      "x86_64 candidate larger than 0x2000 bytes must be rejected"
   );

   // Compact candidate with `apply_batch`-scale stack frame (`sub rsp, 0x1000`)
   // and inlined `0x2a`.
   let mut large_stack = vec![0x90u8; 0x100];
   large_stack[..11].copy_from_slice(&[
      0x55, 0x48, 0x81, 0xEC, 0x00, 0x10, 0x00, 0x00, 0xC6, 0x07, 0x2A,
   ]);
   large_stack[0xFF] = 0xC3;
   assert_eq!(
      super::audio_voice::locate_gateway_dispatch(&make_img(&large_stack), &[0x1008]),
      None,
      "x86_64 candidate with `sub rsp, 0x1000` prologue must be rejected"
   );
}
