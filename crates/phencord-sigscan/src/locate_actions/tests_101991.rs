//! Cross-OS synthetic regression tests for Discord Phoenix `2.0.101991`
//! action locators (`read_lock`, `http_error_drop`, `mark_guilds_read`,
//! `mark_channel_read`, and `ChannelMap` `+0x50` sibling discovery).

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
use std::collections::HashSet;

use super::{
   ActionAnchors,
   ops_vtable::keeps_register_args,
   rest::looks_like_http_error_drop,
   store::looks_like_read_lock,
};
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   CodeRef,
   PointerMode,
   Section,
};

fn img_with<'a>(
   arch: Arch,
   format: BinaryFormat,
   base: u64,
   text: &'a [u8],
   rodata: &'a [u8],
   data: &'a [u8],
   starts: Vec<u64>,
) -> BinaryImage<'a> {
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
      rodata: vec![Section {
         name:       ".rodata".to_owned(),
         va:         base + 0x10_0000,
         bytes:      rodata,
         executable: false,
      }],
      data: vec![Section {
         name:       ".data".to_owned(),
         va:         base + 0x20_0000,
         bytes:      data,
         executable: false,
      }],
      function_starts: starts,
      pointer_mode: PointerMode::Direct,
      relocs: Vec::new(),
      build_id: None,
   }
}

#[test]
fn read_lock_rejects_nonzero_arg2_on_arm64_win64_and_sysv64() {
   let base = 0x1_0000_1000u64;
   // Arm64: add x8, x0, #0x10; mov w1, #0; mov w2, #(0|1); bl +8; ret
   let make_arm = |w2_val: u32| -> Vec<u8> {
      let mov_w2 = 0x5280_0002u32 | (w2_val << 5);
      [
         0x9100_4008u32,
         0x5280_0001,
         mov_w2,
         0x9400_0002,
         0xD65F_03C0,
      ]
      .iter()
      .flat_map(|w| w.to_le_bytes())
      .collect()
   };
   let arm_ok = make_arm(0);
   let arm_bad = make_arm(1);
   let ok_img = img_with(
      Arch::Arm64,
      BinaryFormat::MachO,
      base,
      &arm_ok,
      &[],
      &[],
      vec![base, base + arm_ok.len() as u64],
   );
   let bad_img = img_with(
      Arch::Arm64,
      BinaryFormat::MachO,
      base,
      &arm_bad,
      &[],
      &[],
      vec![base, base + arm_bad.len() as u64],
   );
   assert!(looks_like_read_lock(
      &ok_img,
      (base, base + arm_ok.len() as u64)
   ));
   assert!(!looks_like_read_lock(
      &bad_img,
      (base, base + arm_bad.len() as u64)
   ));

   // Win64 PE: lea rax, [rcx+0x10]; mov r8d, 0; mov r9d, (0|1); call +1; ret
   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   {
      let make_pe = |r9_val: u8| -> Vec<u8> {
         vec![
            0x48, 0x8D, 0x41, 0x10, // lea rax, [rcx+0x10]
            0x41, 0xB8, 0x00, 0x00, 0x00, 0x00, // mov r8d, 0
            0x41, 0xB9, r9_val, 0x00, 0x00, 0x00, // mov r9d, r9_val
            0xE8, 0x01, 0x00, 0x00, 0x00, // call +1
            0xC3, // ret
         ]
      };
      let pe_ok = make_pe(0);
      let pe_bad = make_pe(1);
      let pe_ok_img = img_with(Arch::X64, BinaryFormat::Pe, base, &pe_ok, &[], &[], vec![
         base,
         base + pe_ok.len() as u64,
      ]);
      let pe_bad_img = img_with(Arch::X64, BinaryFormat::Pe, base, &pe_bad, &[], &[], vec![
         base,
         base + pe_bad.len() as u64,
      ]);
      assert!(looks_like_read_lock(
         &pe_ok_img,
         (base, base + pe_ok.len() as u64)
      ));
      assert!(!looks_like_read_lock(
         &pe_bad_img,
         (base, base + pe_bad.len() as u64)
      ));

      // SysV64 ELF (sret in rdi): lea rax, [rdi+0x10]; xor edx, edx;
      // mov ecx, (0|1); call +1; ret
      let make_elf = |ecx_val: u8| -> Vec<u8> {
         vec![
            0x48, 0x8D, 0x47, 0x10, // lea rax, [rdi+0x10]
            0x31, 0xD2, // xor edx, edx
            0xB9, ecx_val, 0x00, 0x00, 0x00, // mov ecx, ecx_val
            0xE8, 0x01, 0x00, 0x00, 0x00, // call +1
            0xC3, // ret
         ]
      };
      let elf_ok = make_elf(0);
      let elf_bad = make_elf(1);
      let elf_bad_edx = vec![
         0x48, 0x8D, 0x47, 0x10, // lea rax, [rdi+0x10]
         0xBA, 0x01, 0x00, 0x00, 0x00, // mov edx, 1
         0x31, 0xC9, // xor ecx, ecx
         0xE8, 0x01, 0x00, 0x00, 0x00, // call +1
         0xC3, // ret
      ];
      let elf_ok_img = img_with(Arch::X64, BinaryFormat::Elf, base, &elf_ok, &[], &[], vec![
         base,
         base + elf_ok.len() as u64,
      ]);
      let elf_bad_img = img_with(
         Arch::X64,
         BinaryFormat::Elf,
         base,
         &elf_bad,
         &[],
         &[],
         vec![base, base + elf_bad.len() as u64],
      );
      let elf_bad_edx_img = img_with(
         Arch::X64,
         BinaryFormat::Elf,
         base,
         &elf_bad_edx,
         &[],
         &[],
         vec![base, base + elf_bad_edx.len() as u64],
      );
      assert!(looks_like_read_lock(
         &elf_ok_img,
         (base, base + elf_ok.len() as u64)
      ));
      assert!(!looks_like_read_lock(
         &elf_bad_img,
         (base, base + elf_bad.len() as u64)
      ));
      assert!(!looks_like_read_lock(
         &elf_bad_edx_img,
         (base, base + elf_bad_edx.len() as u64)
      ));
   }
}

#[test]
fn http_error_drop_accepts_0x29c_size_on_arm64_and_x64() {
   let base = 0x1_0000_1000u64;
   let mut arm = vec![0u8; 0x29C];
   arm[0..4].copy_from_slice(&0xD100_0800u32.to_le_bytes()); // sub x0, x0, #2
   arm[4..8].copy_from_slice(&0xF100_041Fu32.to_le_bytes()); // cmp x0, #1
   arm[8..12].copy_from_slice(&0xF100_0C1Fu32.to_le_bytes()); // cmp x0, #3
   arm[0x298..0x29C].copy_from_slice(&0xD65F_03C0u32.to_le_bytes()); // ret
   let arm_img = img_with(
      Arch::Arm64,
      BinaryFormat::MachO,
      base,
      &arm,
      &[],
      &[],
      vec![base, base + 0x29C],
   );
   assert!(looks_like_http_error_drop(&arm_img, base));

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   {
      let mut x64 = vec![0x90u8; 0x29C];
      x64[0..4].copy_from_slice(&[0x48, 0x83, 0xE8, 0x02]); // sub rax, 2
      x64[4..8].copy_from_slice(&[0x48, 0x83, 0xF8, 0x07]); // cmp rax, 7
      x64[0x29B] = 0xC3;
      let x64_img = img_with(Arch::X64, BinaryFormat::Pe, base, &x64, &[], &[], vec![
         base,
         base + 0x29C,
      ]);
      assert!(looks_like_http_error_drop(&x64_img, base));
   }
}

#[test]
fn channel_map_plus_0x50_finds_sibling_getters_and_rejects_contains_key_arm64() {
   let base = 0x1_0000_0000u64;
   let text_va = base + 0x1000;
   let ro_va = base + 0x10_0000;
   let data_va = base + 0x20_0000;

   let path = b"crates/state-core/src/channel_map.rs";
   let mut rodata = path.to_vec();
   while !rodata.len().is_multiple_of(8) {
      rodata.push(0);
   }
   let mut data = Vec::new();
   let loc_insert = data_va;
   data.extend_from_slice(&ro_va.to_le_bytes());
   data.extend_from_slice(&(path.len() as u64).to_le_bytes());
   data.extend_from_slice(&483u32.to_le_bytes());
   data.extend_from_slice(&1u32.to_le_bytes());

   let mut text = Vec::new();
   let mut starts = Vec::new();
   let mut add_fn = |words: &[u32], len_bytes: usize| -> u64 {
      let va = text_va + text.len() as u64;
      starts.push(va);
      for &w in words {
         text.extend_from_slice(&w.to_le_bytes());
      }
      while (text_va + text.len() as u64 - va) < (len_bytes - 4) as u64 {
         text.extend_from_slice(&0xD503_201Fu32.to_le_bytes());
      }
      text.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());
      va
   };

   // Decoy: `contains_key` at +0x50 with stride 0x90 using `umaddl` +
   // `cset w0, eq` so only `has_cset_w0` rejects it.
   let _decoy_contains = add_fn(
      &[
         0xF940_2808, // ldr x8, [x0, #0x50]
         0x5280_120C, // mov w12, #0x90
         0x9BAC_2D08, // umaddl x8, w8, w12, x11
         0x1A9F_17E0, // cset w0, eq
      ],
      0x150,
   );
   // Real user_get (+0x50, stride 0x90, madd + csel x0, x8, xzr, ne).
   let user_get = add_fn(
      &[
         0xF940_2808, // ldr x8, [x0, #0x50]
         0x5280_120C, // mov w12, #0x90
         0x9B0C_2D08, // madd x8, x8, x12, x11
         0x9A9F_1100, // csel x0, x8, xzr, ne
      ],
      0x138,
   );
   // `insert` references `channel_map.rs`.
   let user_insert = add_fn(&[0xF940_1814], 0x100);
   // Real channel_get (+0x50, stride 0xc0, madd + csel x0, x8, xzr, ne).
   let chan_get = add_fn(
      &[
         0xF940_2808, // ldr x8, [x0, #0x50]
         0x5280_180C, // mov w12, #0xc0
         0x9B0C_2D08, // madd x8, x8, x12, x11
         0x9A9F_1100, // csel x0, x8, xzr, ne
      ],
      0x144,
   );
   starts.push(text_va + text.len() as u64);

   let img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         base,
      slide:           0,
      text:            Section {
         name:       "__text".to_owned(),
         va:         text_va,
         bytes:      &text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       "__const".to_owned(),
         va:         ro_va,
         bytes:      &rodata,
         executable: false,
      }],
      data:            vec![Section {
         name:       "__data".to_owned(),
         va:         data_va,
         bytes:      &data,
         executable: false,
      }],
      function_starts: starts,
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let anchors = ActionAnchors::collect(&img);
   let refs = vec![CodeRef {
      insn_va:   user_insert,
      target_va: loc_insert,
   }];
   let sigs = anchors
      .locate_all_actions(&img, &refs, None, None, None, None, None, None)
      .expect("sibling channel_map getters resolve");
   assert_eq!(sigs.store.user_get_rva, Some(img.va_to_rva(user_get)));
   assert_eq!(sigs.store.channel_get_rva, Some(img.va_to_rva(chan_get)));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn channel_map_plus_0x50_rejects_contains_key_x64_and_mark_guilds_read_fallback_works() {
   let base = 0x1_4000_0000u64;
   let text_va = base + 0x1000;
   let ro_va = base + 0x10_0000;
   let data_va = base + 0x20_0000;

   let mut rodata = Vec::new();
   let add_ro = |buf: &mut Vec<u8>, s: &[u8]| -> u64 {
      let va = ro_va + buf.len() as u64;
      buf.extend_from_slice(s);
      while !buf.len().is_multiple_of(8) {
         buf.push(0);
      }
      va
   };
   let s_cm_path = add_ro(&mut rodata, b"crates\\state-core\\src\\channel_map.rs");
   let s_rs_path = add_ro(&mut rodata, b"crates\\client\\src\\ops\\read_states.rs");
   let s_mgr = add_ro(&mut rodata, b"mark-guild-read");

   let mut data = Vec::new();
   let mut add_loc = |ptr: u64, len: usize| -> u64 {
      let va = data_va + data.len() as u64;
      data.extend_from_slice(&ptr.to_le_bytes());
      data.extend_from_slice(&(len as u64).to_le_bytes());
      data.extend_from_slice(&100u32.to_le_bytes());
      data.extend_from_slice(&1u32.to_le_bytes());
      va
   };
   let loc_insert = add_loc(s_cm_path, 36);
   let loc_rs = add_loc(s_rs_path, 36);

   let mut text = Vec::new();
   let mut starts = Vec::new();
   fn add_x64(
      text: &mut Vec<u8>,
      starts: &mut Vec<u64>,
      text_va: u64,
      head: &[u8],
      len: usize,
   ) -> u64 {
      let va = text_va + text.len() as u64;
      starts.push(va);
      text.extend_from_slice(head);
      while (text_va + text.len() as u64 - va) < (len - 1) as u64 {
         text.push(0x90);
      }
      text.push(0xC3);
      va
   }

   // Decoy contains_key (+0x50, stride 0x90, setz al).
   let _decoy = add_x64(
      &mut text,
      &mut starts,
      text_va,
      &[
         0x48, 0x83, 0x79, 0x50, 0x00, 0x48, 0x8D, 0x0C, 0xC9, 0x48, 0xC1, 0xE1, 0x04, 0x0F, 0x94,
         0xC0,
      ],
      0x140,
   );
   // Real user_get (+0x50, stride 0x90, no setcc al).
   let user_get = add_x64(
      &mut text,
      &mut starts,
      text_va,
      &[
         0x48, 0x83, 0x79, 0x50, 0x00, 0x48, 0x8D, 0x0C, 0xC9, 0x48, 0xC1, 0xE1, 0x04,
      ],
      0x138,
   );
   let insert_fn = add_x64(
      &mut text,
      &mut starts,
      text_va,
      &[0x48, 0x8B, 0x71, 0x10],
      0x100,
   );
   // Guild poll referenced by `"mark-guild-read"` and `read_states.rs`.
   let guild_poll = add_x64(&mut text, &mut starts, text_va, &[], 0x80);
   let drop_fn = add_x64(&mut text, &mut starts, text_va, &[], 0x20);
   // Future vtable (`fut_size = 0x118`, align = 8, poll = guild_poll).
   let vt_va = data_va + data.len() as u64;
   for w in [drop_fn, 0x118u64, 8u64, guild_poll] {
      data.extend_from_slice(&w.to_le_bytes());
   }
   // Box helper (`< 0xe0` B) referencing `vt_va` via RIP-relative `lea rax,
   // [rip+disp]`.
   let box_pc = text_va + text.len() as u64;
   let disp = (vt_va as i64 - (box_pc + 7) as i64) as i32;
   let mut lea_vt = vec![0x48, 0x8D, 0x05];
   lea_vt.extend_from_slice(&disp.to_le_bytes());
   let box_fn = add_x64(&mut text, &mut starts, text_va, &lea_vt, 0x80);
   // Spawn calls box_fn.
   let spawn_pc = text_va + text.len() as u64;
   let mut call_box = vec![0xE8];
   call_box.extend_from_slice(&((box_fn as i64 - (spawn_pc + 5) as i64) as i32).to_le_bytes());
   let spawn_fn = add_x64(&mut text, &mut starts, text_va, &call_box, 0x100);
   let detach_fn = add_x64(&mut text, &mut starts, text_va, &[], 0x60);
   // Caller invokes spawn_fn then detach_fn, saving all 4 register args plus
   // reading 5th and 6th stack args (`[rbp+0x60]` before call, `[rbp+0x68]`
   // after first call, as on real Win64 Discord).
   let caller_pc = text_va + text.len() as u64;
   // mov r12, r9; mov rbx, r8; mov r14, rdx; mov rsi, rcx; mov rdi, [rbp+0x60]
   let mut caller_code = vec![
      0x4D, 0x89, 0xCC, 0x4C, 0x89, 0xC3, 0x49, 0x89, 0xD6, 0x48, 0x89, 0xCE, 0x48, 0x8B, 0x7D,
      0x60,
   ];
   let next = caller_pc + caller_code.len() as u64 + 5;
   caller_code.push(0xE8);
   caller_code.extend_from_slice(&((spawn_fn as i64 - next as i64) as i32).to_le_bytes());
   // mov r12, [rbp+0x68]
   caller_code.extend_from_slice(&[0x4C, 0x8B, 0x65, 0x68]);
   let next = caller_pc + caller_code.len() as u64 + 5;
   caller_code.push(0xE8);
   caller_code.extend_from_slice(&((detach_fn as i64 - next as i64) as i32).to_le_bytes());
   let caller_fn = add_x64(&mut text, &mut starts, text_va, &caller_code, 0x80);
   starts.push(text_va + text.len() as u64);

   let img = BinaryImage {
      format:          BinaryFormat::Pe,
      arch:            Arch::X64,
      base_va:         base,
      slide:           0,
      text:            Section {
         name:       ".text".to_owned(),
         va:         text_va,
         bytes:      &text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       ".rdata".to_owned(),
         va:         ro_va,
         bytes:      &rodata,
         executable: false,
      }],
      data:            vec![Section {
         name:       ".data".to_owned(),
         va:         data_va,
         bytes:      &data,
         executable: false,
      }],
      function_starts: starts,
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let anchors = ActionAnchors::collect(&img);
   let mut targets = HashSet::new();
   anchors.extend_targets(&mut targets);
   assert!(targets.contains(&s_mgr));
   let refs = vec![
      CodeRef {
         insn_va:   insert_fn,
         target_va: loc_insert,
      },
      CodeRef {
         insn_va:   guild_poll,
         target_va: s_mgr,
      },
      CodeRef {
         insn_va:   guild_poll + 4,
         target_va: loc_rs,
      },
   ];
   let sigs = anchors
      .locate_all_actions(&img, &refs, None, None, None, None, None, None)
      .expect("PE x64 actions scan succeeds");
   assert_eq!(sigs.store.user_get_rva, Some(img.va_to_rva(user_get)));
   // `2.0.101991`'s `0x118` B `mark_guilds_read` future shifts layout, so the
   // function that fills it is called instead.
   assert_eq!(
      sigs.ops.mark_guilds_read_fn_rva,
      Some(img.va_to_rva(caller_fn))
   );
   // A second function names the vtable too, as on macOS, and leads nowhere.
   let mut text_mac = text.clone();
   let mut starts_mac = img.function_starts.clone();
   let other_pc = text_va + text_mac.len() as u64;
   let mut lea_vt = vec![0x48, 0x8D, 0x05];
   lea_vt.extend_from_slice(&((vt_va as i64 - (other_pc + 7) as i64) as i32).to_le_bytes());
   starts_mac.pop();
   add_x64(&mut text_mac, &mut starts_mac, text_va, &lea_vt, 0x200);
   starts_mac.push(text_va + text_mac.len() as u64);
   // One that does not keep its arguments takes others.
   let mut text_other = text.clone();
   text_other[(caller_fn - text_va) as usize..][..12].fill(0x90);
   // Missing 6th stack arg (`[rbp+0x68]` NOPed out) -> rejected.
   let mut text_five_args = text.clone();
   text_five_args[(caller_fn - text_va) as usize + 21..][..4].fill(0x90);
   let found_in = |bytes, function_starts| {
      let img = BinaryImage {
         text: Section {
            name: ".text".to_owned(),
            va: text_va,
            bytes,
            executable: true,
         },
         rodata: vec![Section {
            name:       ".rdata".to_owned(),
            va:         ro_va,
            bytes:      &rodata,
            executable: false,
         }],
         data: vec![Section {
            name:       ".data".to_owned(),
            va:         data_va,
            bytes:      &data,
            executable: false,
         }],
         function_starts,
         relocs: Vec::new(),
         build_id: None,
         ..img
      };
      let sigs = anchors
         .locate_all_actions(&img, &refs, None, None, None, None, None, None)
         .expect("PE x64 actions scan succeeds");
      sigs.ops.mark_guilds_read_fn_rva
   };
   assert_eq!(
      found_in(&text_mac, starts_mac),
      Some(img.va_to_rva(caller_fn))
   );
   assert_eq!(found_in(&text_other, img.function_starts.clone()), None);
   assert_eq!(found_in(&text_five_args, img.function_starts.clone()), None);
   assert_eq!(sigs.ops.mark_guilds_read_fut_size, None);
   assert_eq!(sigs.ops.mark_guilds_read_spawn_rva, None);
   assert_eq!(sigs.ops.mark_guilds_read_detach_rva, None);
   assert_eq!(sigs.ops.mark_channel_read_fut_size, None);

   // The `2.0.101686` `0x48` B future size must still resolve through the
   // `"mark-guild-read"` fallback.
   let mut data_101686 = data.clone();
   let fut_off = (vt_va - data_va) as usize + 8;
   data_101686[fut_off..fut_off + 8].copy_from_slice(&0x48u64.to_le_bytes());
   let img_101686 = BinaryImage {
      text: Section {
         name:       ".text".to_owned(),
         va:         text_va,
         bytes:      &text,
         executable: true,
      },
      rodata: vec![Section {
         name:       ".rdata".to_owned(),
         va:         ro_va,
         bytes:      &rodata,
         executable: false,
      }],
      data: vec![Section {
         name:       ".data".to_owned(),
         va:         data_va,
         bytes:      &data_101686,
         executable: false,
      }],
      ..img
   };
   let sigs_101686 = anchors
      .locate_all_actions(&img_101686, &refs, None, None, None, None, None, None)
      .expect("PE x64 0x48 mark_guilds_read fallback resolves");
   assert_eq!(sigs_101686.ops.mark_guilds_read_fut_size, Some(0x48));
   assert_eq!(sigs_101686.ops.mark_guilds_read_fn_rva, None);
   assert_eq!(
      sigs_101686.ops.mark_guilds_read_spawn_rva,
      Some(img_101686.va_to_rva(spawn_fn))
   );
   assert_eq!(
      sigs_101686.ops.mark_guilds_read_detach_rva,
      Some(img_101686.va_to_rva(detach_fn))
   );
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn win_pe_x64_resolves_channel_map_idx_wrappers_and_rejects_raw_idx_helpers() {
   let base = 0x1_4000_0000u64;
   let text_va = base + 0x1000;
   let ro_va = base + 0x10_0000;
   let data_va = base + 0x20_0000;

   let path = b"crates\\state-core\\src\\channel_map.rs";
   let mut rodata = path.to_vec();
   while !rodata.len().is_multiple_of(8) {
      rodata.push(0);
   }
   let mut data = Vec::new();
   let loc_insert = data_va;
   data.extend_from_slice(&ro_va.to_le_bytes());
   data.extend_from_slice(&(path.len() as u64).to_le_bytes());
   data.extend_from_slice(&483u32.to_le_bytes());
   data.extend_from_slice(&1u32.to_le_bytes());

   let mut text = Vec::new();
   let mut starts = Vec::new();
   let add_fn = |text: &mut Vec<u8>, starts: &mut Vec<u64>, head: &[u8], len: usize| -> u64 {
      let va = text_va + text.len() as u64;
      starts.push(va);
      text.extend_from_slice(head);
      while (text_va + text.len() as u64 - va) < (len - 1) as u64 {
         text.push(0x90);
      }
      text.push(0xC3);
      va
   };
   let emit_call = |buf: &mut Vec<u8>, pc: u64, dst: u64| {
      buf.push(0xE8);
      buf.extend_from_slice(&((dst as i64 - (pc + 5) as i64) as i32).to_le_bytes());
   };

   // Direct index-lookup helpers called by `cm_ref_funcs`: return `(al: bool,
   // edx: idx)` with `[rcx+0x50]` check and `sete al` (`0F 94 C0`). Must NEVER
   // be returned directly as `user_get_rva` / `channel_get_rva`.
   let idx_user = add_fn(
      &mut text,
      &mut starts,
      &[0x48, 0x83, 0x79, 0x50, 0x00, 0x0F, 0x94, 0xC0],
      0x130,
   );
   let idx_chan = add_fn(
      &mut text,
      &mut starts,
      &[0x48, 0x83, 0x79, 0x50, 0x00, 0x0F, 0x94, 0xC0],
      0x130,
   );
   // Decoy `0x33` B wrapper with `setcc al` (contains_key) -> must reject.
   let wrap_bool_pc = text_va + text.len() as u64;
   let mut wrap_bool_code = vec![0x48, 0x8B, 0x59, 0x38];
   emit_call(&mut wrap_bool_code, wrap_bool_pc + 4, idx_user);
   wrap_bool_code.extend_from_slice(&[
      0x48, 0x8D, 0x0C, 0x52, 0x48, 0xC1, 0xE1, 0x04, 0x0F, 0x94, 0xC0,
   ]);
   let _wrap_bool = add_fn(&mut text, &mut starts, &wrap_bool_code, 0x33);

   // Real `0x33` B `user_get` wrapper inside `±0x800` of `cm_ref_funcs`:
   // saves `self`, calls `idx_user`, multiplies `edx` by `0x90`, loads
   // `[rbx+0x38]`.
   let uwrap_pc = text_va + text.len() as u64;
   let mut uwrap_code = vec![0x48, 0x89, 0xCB]; // mov rbx, rcx
   emit_call(&mut uwrap_code, uwrap_pc + 3, idx_user);
   uwrap_code.extend_from_slice(&[
      0x48, 0x8D, 0x0C, 0xD2, // lea rcx, [rdx+rdx*8]
      0x48, 0xC1, 0xE1, 0x04, // shl rcx, 4
      0x48, 0x03, 0x4B, 0x28, // add rcx, [rbx+0x28]
      0x45, 0x31, 0xC0, // xor r8d, r8d
      0x48, 0x3B, 0x53, 0x30, // cmp rdx, [rbx+0x30]
      0x49, 0x0F, 0x43, 0xC8, // cmovae rcx, r8
      0xA8, 0x01, // test al, 1
      0x49, 0x0F, 0x44, 0xC8, // cmove rcx, r8
      0x48, 0x89, 0xC8, // mov rax, rcx
   ]);
   let user_wrap = add_fn(&mut text, &mut starts, &uwrap_code, 0x33);

   // Decoy `0x33` B index-only wrapper (no stride) -> must reject.
   let idx_only_pc = text_va + text.len() as u64;
   let mut idx_only_code = vec![0x48, 0x8B, 0x41, 0x38];
   emit_call(&mut idx_only_code, idx_only_pc + 4, idx_chan);
   let _idx_only_wrap = add_fn(&mut text, &mut starts, &idx_only_code, 0x33);

   // `cm_ref_funcs` calling `idx_user` and `idx_chan`.
   let cm_pc = text_va + text.len() as u64;
   let mut cm_code = Vec::new();
   emit_call(&mut cm_code, cm_pc, idx_user);
   emit_call(&mut cm_code, cm_pc + 5, idx_chan);
   let cm_ref = add_fn(&mut text, &mut starts, &cm_code, 0x100);

   // Pad > 0x800 bytes so `chan_wrap` sits outside the `±0x800` sibling window,
   // verifying direct-caller discovery + `imul rcx, rdx, 0xC0`.
   let _pad = add_fn(&mut text, &mut starts, &[], 0x900);
   let cwrap_pc = text_va + text.len() as u64;
   let mut cwrap_code = vec![0x48, 0x89, 0xCB];
   emit_call(&mut cwrap_code, cwrap_pc + 3, idx_chan);
   cwrap_code.extend_from_slice(&[
      0x48, 0x69, 0xCA, 0xC0, 0x00, 0x00, 0x00, // imul rcx, rdx, 0xc0
      0x48, 0x03, 0x4B, 0x28, // add rcx, [rbx+0x28]
      0x45, 0x31, 0xC0, // xor r8d, r8d
      0x48, 0x3B, 0x53, 0x30, // cmp rdx, [rbx+0x30]
      0x49, 0x0F, 0x43, 0xC8, // cmovae rcx, r8
      0xA8, 0x01, // test al, 1
      0x49, 0x0F, 0x44, 0xC8, // cmove rcx, r8
      0x48, 0x89, 0xC8, // mov rax, rcx
   ]);
   let chan_wrap = add_fn(&mut text, &mut starts, &cwrap_code, 0x33);

   // 3 callers each for `user_wrap` (0x4100 + 0x10) and `chan_wrap` (0x4140 +
   // 0x10) to confirm `users_off` / `channels_off` resolve via
   // `lock_adjusted_off_from_callers`.
   for (wrap_va, raw_off) in [(user_wrap, 0x4110u32), (chan_wrap, 0x4150u32)] {
      for _ in 0..3 {
         let pc = text_va + text.len() as u64;
         let mut code = vec![0x48, 0x8D, 0x8F]; // lea rcx, [rdi + disp32]
         code.extend_from_slice(&raw_off.to_le_bytes());
         emit_call(&mut code, pc + 7, wrap_va);
         add_fn(&mut text, &mut starts, &code, 0x20);
      }
   }
   starts.push(text_va + text.len() as u64);

   let img = img_with(
      Arch::X64,
      BinaryFormat::Pe,
      base,
      &text,
      &rodata,
      &data,
      starts,
   );
   let img = BinaryImage {
      text: Section {
         name:       ".text".to_owned(),
         va:         text_va,
         bytes:      &text,
         executable: true,
      },
      rodata: vec![Section {
         name:       ".rdata".to_owned(),
         va:         ro_va,
         bytes:      &rodata,
         executable: false,
      }],
      data: vec![Section {
         name:       ".data".to_owned(),
         va:         data_va,
         bytes:      &data,
         executable: false,
      }],
      ..img
   };
   let anchors = ActionAnchors::collect(&img);
   let refs = vec![CodeRef {
      insn_va:   cm_ref,
      target_va: loc_insert,
   }];
   let sigs = anchors
      .locate_all_actions(&img, &refs, None, None, None, None, None, None)
      .expect("PE x64 wrapper scan succeeds");
   assert_eq!(sigs.store.user_get_rva, Some(img.va_to_rva(user_wrap)));
   assert_eq!(sigs.store.channel_get_rva, Some(img.va_to_rva(chan_wrap)));
   assert_eq!(sigs.store.users_off, Some(0x4100));
   assert_eq!(sigs.store.channels_off, Some(0x4140));
   assert_ne!(sigs.store.user_get_rva, Some(img.va_to_rva(idx_user)));
   assert_ne!(sigs.store.channel_get_rva, Some(img.va_to_rva(idx_chan)));

   // Without a wrapper, an index-only helper must stay `None` (never returned).
   let mut no_wrap_text = text.clone();
   // Break `user_wrap`'s stride instruction by overwriting `shl rcx, 4` with
   // NOPs.
   let uwrap_off = (user_wrap - text_va) as usize;
   no_wrap_text[uwrap_off + 12..uwrap_off + 16].fill(0x90);
   let img_no_wrap = BinaryImage {
      text: Section {
         name:       ".text".to_owned(),
         va:         text_va,
         bytes:      &no_wrap_text,
         executable: true,
      },
      rodata: vec![Section {
         name:       ".rdata".to_owned(),
         va:         ro_va,
         bytes:      &rodata,
         executable: false,
      }],
      data: vec![Section {
         name:       ".data".to_owned(),
         va:         data_va,
         bytes:      &data,
         executable: false,
      }],
      ..img
   };
   let sigs_nw = anchors
      .locate_all_actions(&img_no_wrap, &refs, None, None, None, None, None, None)
      .expect("scan succeeds for channel wrapper alone");
   assert_eq!(sigs_nw.store.user_get_rva, None);
   assert_eq!(sigs_nw.store.users_off, None);
   assert_eq!(
      sigs_nw.store.channel_get_rva,
      Some(img_no_wrap.va_to_rva(chan_wrap))
   );
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
mod pe_x64_101991_push_and_offsets {
   use super::*;

   fn emit_call(buf: &mut Vec<u8>, base_pc: u64, dst: u64) {
      let cur = base_pc + buf.len() as u64;
      buf.push(0xE8);
      buf.extend_from_slice(&((dst as i64 - (cur + 5) as i64) as i32).to_le_bytes());
   }

   fn add_fn(
      text: &mut Vec<u8>,
      starts: &mut Vec<u64>,
      text_va: u64,
      head: &[u8],
      len: usize,
   ) -> u64 {
      let va = text_va + text.len() as u64;
      starts.push(va);
      text.extend_from_slice(head);
      assert!(
         head.len() < len,
         "head ({}) exceeds requested function size ({len})",
         head.len()
      );
      while (text_va + text.len() as u64 - va) < (len - 1) as u64 {
         text.push(0x90);
      }
      text.push(0xC3);
      va
   }

   /// Exact 0x33-byte Windows `2.0.101991` `ChannelMap::get` wrapper sequence.
   fn real_101991_wrapper(pc: u64, idx_va: u64, is_channel: bool) -> Vec<u8> {
      let mut code = vec![
         0x56, // push rsi
         0x48, 0x83, 0xEC, 0x20, // sub rsp, 0x20
         0x48, 0x89, 0xCE, // mov rsi, rcx
      ];
      emit_call(&mut code, pc, idx_va);
      let (sib, shl) = if is_channel {
         (0x52u8, 0x06u8) // [rdx + 2*rdx]; shl 6 => 0xC0
      } else {
         (0xD2u8, 0x04u8) // [rdx + 8*rdx]; shl 4 => 0x90
      };
      code.extend_from_slice(&[
         0x48, 0x8D, 0x0C, sib, // lea rcx, [rdx + {2,8}*rdx]
         0x48, 0xC1, 0xE1, shl, // shl rcx, {6,4}
         0x48, 0x03, 0x4E, 0x28, // add rcx, [rsi + 0x28]
         0x45, 0x31, 0xC0, // xor r8d, r8d
         0x48, 0x3B, 0x56, 0x30, // cmp rdx, [rsi + 0x30]
         0x49, 0x0F, 0x43, 0xC8, // cmovae rcx, r8
         0xA8, 0x01, // test al, 0x1
         0x49, 0x0F, 0x44, 0xC8, // cmove rcx, r8
         0x48, 0x89, 0xC8, // mov rax, rcx
         0x48, 0x83, 0xC4, 0x20, // add rsp, 0x20
         0x5E, // pop rsi
         0xC3, // ret
      ]);
      assert_eq!(code.len(), 0x33);
      code
   }

   fn run_push_decoy_scenario(with_cap_msg: bool, with_shr_32: bool) {
      let base = 0x1_4000_0000u64;
      let text_va = base + 0x1000;
      let ro_va = base + 0x10_0000;
      let data_va = base + 0x20_0000;

      let path = b"crates\\state-core\\src\\channel_map.rs";
      let cap_msg = b"fewer than 2^32 records";
      let mut rodata = Vec::new();
      let s_path = ro_va;
      rodata.extend_from_slice(path);
      while !rodata.len().is_multiple_of(8) {
         rodata.push(0);
      }
      let s_cap = ro_va + rodata.len() as u64;
      rodata.extend_from_slice(cap_msg);
      while !rodata.len().is_multiple_of(8) {
         rodata.push(0);
      }

      let mut data = Vec::new();
      let loc_slot = data_va;
      data.extend_from_slice(&s_path.to_le_bytes());
      data.extend_from_slice(&(path.len() as u64).to_le_bytes());
      data.extend_from_slice(&483u32.to_le_bytes());
      data.extend_from_slice(&35u32.to_le_bytes());

      let mut text = Vec::new();
      let mut starts = Vec::new();
      let mut refs = Vec::new();

      // Normal returning helpers called by `ChannelMap::push`.
      let vec_grow = add_fn(&mut text, &mut starts, text_va, &[], 0x20);
      let hm_insert = add_fn(&mut text, &mut starts, text_va, &[], 0x20);
      let memcpy_fn = add_fn(&mut text, &mut starts, text_va, &[], 0x20);

      // `idx_get` helpers (`cmp qword ptr [rcx+0x50], 0` + `sete al`).
      let idx_user = add_fn(
         &mut text,
         &mut starts,
         text_va,
         &[0x48, 0x83, 0x79, 0x50, 0x00, 0x0F, 0x94, 0xC0],
         0x130,
      );
      let idx_chan = add_fn(
         &mut text,
         &mut starts,
         text_va,
         &[0x48, 0x83, 0x79, 0x50, 0x00, 0x0F, 0x94, 0xC0],
         0x130,
      );

      // `ChannelMap::push<User>` (0x106 B) and `push<Channel>` (0x106 B)
      // decoys.
      let make_push = |text: &mut Vec<u8>,
                       starts: &mut Vec<u64>,
                       refs: &mut Vec<CodeRef>,
                       is_channel: bool|
       -> u64 {
         let pc = text_va + text.len() as u64;
         let mut code = vec![
            0x48, 0x83, 0x79, 0x30, 0x00, // cmp qword ptr [rcx + 0x30], 0
            0x48, 0x8B, 0x41, 0x30, // mov rax, [rcx + 0x30]
         ];
         if with_shr_32 {
            code.extend_from_slice(&[0x48, 0xC1, 0xE8, 0x20]); // shr rax, 0x20
         }
         let (sib, shl) = if is_channel {
            (0x76u8, 0x06u8) // [r14 + 2*r14]; shl 6 => 0xC0
         } else {
            (0xF6u8, 0x04u8) // [r14 + 8*r14]; shl 4 => 0x90
         };
         code.extend_from_slice(&[
            0x4B, 0x8D, 0x0C, sib, // lea rcx, [r14 + {2,8}*r14]
            0x48, 0xC1, 0xE1, shl, // shl rcx, {6,4}
         ]);
         for helper in [vec_grow, hm_insert, memcpy_fn] {
            emit_call(&mut code, pc, helper);
         }
         let va = add_fn(text, starts, text_va, &code, 0x106);
         refs.push(CodeRef {
            insn_va:   va,
            target_va: loc_slot,
         });
         if with_cap_msg {
            refs.push(CodeRef {
               insn_va:   va + 9,
               target_va: s_cap,
            });
         }
         va
      };
      let push_user = make_push(&mut text, &mut starts, &mut refs, false);
      let push_chan = make_push(&mut text, &mut starts, &mut refs, true);

      // `ChannelMap::insert<User>` (0x150 B) and `insert<Channel>` (0x153 B).
      let ins_u_pc = text_va + text.len() as u64;
      let mut ins_u_code = Vec::new();
      emit_call(&mut ins_u_code, ins_u_pc, idx_user);
      let ins_user = add_fn(&mut text, &mut starts, text_va, &ins_u_code, 0x150);
      refs.push(CodeRef {
         insn_va:   ins_user,
         target_va: loc_slot,
      });

      let ins_c_pc = text_va + text.len() as u64;
      let mut ins_c_code = Vec::new();
      emit_call(&mut ins_c_code, ins_c_pc, idx_chan);
      let ins_chan = add_fn(&mut text, &mut starts, text_va, &ins_c_code, 0x153);
      refs.push(CodeRef {
         insn_va:   ins_chan,
         target_va: loc_slot,
      });

      // Tiny `contains_key<User>` (0x15 B) decoy.
      let _contains_key = add_fn(&mut text, &mut starts, text_va, &[0x0F, 0x94, 0xC0], 0x15);

      // Real 0x33-byte wrappers matching Win 2.0.101991 verbatim.
      let uwrap_pc = text_va + text.len() as u64;
      let uwrap_code = real_101991_wrapper(uwrap_pc, idx_user, false);
      let user_wrap = {
         starts.push(uwrap_pc);
         text.extend_from_slice(&uwrap_code);
         uwrap_pc
      };
      let cwrap_pc = text_va + text.len() as u64;
      let cwrap_code = real_101991_wrapper(cwrap_pc, idx_chan, true);
      let chan_wrap = {
         starts.push(cwrap_pc);
         text.extend_from_slice(&cwrap_code);
         cwrap_pc
      };

      // Unanimous direct `&State` callers of `idx_user` (`0x3a90` via lea) and
      // `idx_chan` (`0x3af0` via add).
      for _ in 0..4 {
         let pc = text_va + text.len() as u64;
         let mut code = vec![0x48, 0x8D, 0x8B]; // lea rcx, [rbx + 0x3a90]
         code.extend_from_slice(&0x3A90u32.to_le_bytes());
         emit_call(&mut code, pc, idx_user);
         add_fn(&mut text, &mut starts, text_va, &code, 0x20);
      }
      for _ in 0..4 {
         let pc = text_va + text.len() as u64;
         let mut code = vec![0x48, 0x81, 0xC1]; // add rcx, 0x3af0
         code.extend_from_slice(&0x3AF0u32.to_le_bytes());
         emit_call(&mut code, pc, idx_chan);
         add_fn(&mut text, &mut starts, text_va, &code, 0x20);
      }
      // Mixed direct + CacheLock callers on wrappers (must NOT win over
      // `idx_get`).
      for (wrap_va, offs) in [
         (user_wrap, [
            0x3A90u32, 0x3A90, 0x3A90, 0x3A90, 0x3A90, 0x3AA0, 0x3AA0, 0x3AA0,
         ]),
         (chan_wrap, [
            0x3AF0u32, 0x3AF0, 0x3AF0, 0x3AF0, 0x3AF0, 0x3B00, 0x3B00, 0x3B00,
         ]),
      ] {
         for off in offs {
            let pc = text_va + text.len() as u64;
            let mut code = vec![0x48, 0x8D, 0x8F];
            code.extend_from_slice(&off.to_le_bytes());
            emit_call(&mut code, pc, wrap_va);
            add_fn(&mut text, &mut starts, text_va, &code, 0x20);
         }
      }
      starts.push(text_va + text.len() as u64);

      let img = BinaryImage {
         format:          BinaryFormat::Pe,
         arch:            Arch::X64,
         base_va:         base,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         text_va,
            bytes:      &text,
            executable: true,
         },
         rodata:          vec![Section {
            name:       ".rdata".to_owned(),
            va:         ro_va,
            bytes:      &rodata,
            executable: false,
         }],
         data:            vec![Section {
            name:       ".data".to_owned(),
            va:         data_va,
            bytes:      &data,
            executable: false,
         }],
         function_starts: starts,
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      let anchors = ActionAnchors::collect(&img);
      let sigs = anchors
         .locate_all_actions(&img, &refs, None, None, None, None, None, None)
         .expect("scan succeeds for real 2.0.101991 wrappers");
      assert_eq!(sigs.store.user_get_rva, Some(img.va_to_rva(user_wrap)));
      assert_eq!(sigs.store.channel_get_rva, Some(img.va_to_rva(chan_wrap)));
      assert_ne!(sigs.store.user_get_rva, Some(img.va_to_rva(push_user)));
      assert_ne!(sigs.store.channel_get_rva, Some(img.va_to_rva(push_chan)));
      assert_eq!(sigs.store.users_off, Some(0x3A90));
      assert_eq!(sigs.store.channels_off, Some(0x3AF0));
   }

   #[test]
   fn rejects_channel_map_push_decoys_and_matches_exact_101991_wrappers() {
      run_push_decoy_scenario(true, true);
      run_push_decoy_scenario(false, true);
      run_push_decoy_scenario(true, false);
   }

   #[test]
   fn win_101686_getters_with_two_normal_calls_still_resolve() {
      let base = 0x1_4000_0000u64;
      let text_va = base + 0x1000;
      let ro_va = base + 0x10_0000;
      let data_va = base + 0x20_0000;

      let path = b"crates\\state-core\\src\\channel_map.rs";
      let mut rodata = path.to_vec();
      while !rodata.len().is_multiple_of(8) {
         rodata.push(0);
      }
      let mut data = Vec::new();
      let loc_get = data_va;
      data.extend_from_slice(&ro_va.to_le_bytes());
      data.extend_from_slice(&(path.len() as u64).to_le_bytes());
      data.extend_from_slice(&247u32.to_le_bytes());
      data.extend_from_slice(&25u32.to_le_bytes());

      let mut text = Vec::new();
      let mut starts = Vec::new();
      let hasher = add_fn(&mut text, &mut starts, text_va, &[], 0x20);
      let key_eq = add_fn(&mut text, &mut starts, text_va, &[], 0x20);

      let make_getter = |text: &mut Vec<u8>, starts: &mut Vec<u64>, is_channel: bool| -> u64 {
         let pc = text_va + text.len() as u64;
         let (sib, shl) = if is_channel {
            (0x49u8, 0x06u8) // [rcx + 2*rcx]; shl 6 => 0xC0
         } else {
            (0xC9u8, 0x04u8) // [rcx + 8*rcx]; shl 4 => 0x90
         };
         let mut code = vec![
            0x48, 0x83, 0x79, 0x30, 0x00, // cmp qword ptr [rcx + 0x30], 0
            0x48, 0x8D, 0x0C, sib, // lea rcx, [rcx + {2,8}*rcx]
            0x48, 0xC1, 0xE1, shl, // shl rcx, {6,4}
         ];
         emit_call(&mut code, pc, hasher);
         emit_call(&mut code, pc, key_eq);
         add_fn(text, starts, text_va, &code, 0x120)
      };
      let user_get = make_getter(&mut text, &mut starts, false);
      let chan_get = make_getter(&mut text, &mut starts, true);
      starts.push(text_va + text.len() as u64);

      let img = BinaryImage {
         format:          BinaryFormat::Pe,
         arch:            Arch::X64,
         base_va:         base,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         text_va,
            bytes:      &text,
            executable: true,
         },
         rodata:          vec![Section {
            name:       ".rdata".to_owned(),
            va:         ro_va,
            bytes:      &rodata,
            executable: false,
         }],
         data:            vec![Section {
            name:       ".data".to_owned(),
            va:         data_va,
            bytes:      &data,
            executable: false,
         }],
         function_starts: starts,
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      let anchors = ActionAnchors::collect(&img);
      let refs = vec![
         CodeRef {
            insn_va:   user_get,
            target_va: loc_get,
         },
         CodeRef {
            insn_va:   chan_get,
            target_va: loc_get,
         },
      ];
      let sigs = anchors
         .locate_all_actions(&img, &refs, None, None, None, None, None, None)
         .expect("Win 101686 getters with 2 normal calls resolve");
      assert_eq!(sigs.store.user_get_rva, Some(img.va_to_rva(user_get)));
      assert_eq!(sigs.store.channel_get_rva, Some(img.va_to_rva(chan_get)));
   }

   #[test]
   fn lock_adjusted_off_handles_mixed_direct_and_cache_lock_and_pure_cache_lock() {
      let base = 0x1_4000_0000u64;
      let text_va = base + 0x1000;
      let ro_va = base + 0x10_0000;
      let data_va = base + 0x20_0000;

      let path = b"crates\\state-core\\src\\channel_map.rs";
      let mut rodata = path.to_vec();
      while !rodata.len().is_multiple_of(8) {
         rodata.push(0);
      }
      let mut data = Vec::new();
      let loc_get = data_va;
      data.extend_from_slice(&ro_va.to_le_bytes());
      data.extend_from_slice(&(path.len() as u64).to_le_bytes());
      data.extend_from_slice(&247u32.to_le_bytes());
      data.extend_from_slice(&25u32.to_le_bytes());

      let mut text = Vec::new();
      let mut starts = Vec::new();
      let mut refs = Vec::new();

      // Direct pass-1 getters so `user_idx_va` / `chan_idx_va` are `None`,
      // exercising `lock_adjusted_off_from_callers` directly.
      let user_get = add_fn(
         &mut text,
         &mut starts,
         text_va,
         &[
            0x48, 0x83, 0x79, 0x30, 0x00, 0x48, 0x8D, 0x0C, 0xC9, 0x48, 0xC1, 0xE1, 0x04,
         ],
         0x120,
      );
      let chan_get = add_fn(
         &mut text,
         &mut starts,
         text_va,
         &[
            0x48, 0x83, 0x79, 0x30, 0x00, 0x48, 0x8D, 0x0C, 0x49, 0x48, 0xC1, 0xE1, 0x06,
         ],
         0x120,
      );
      refs.push(CodeRef {
         insn_va:   user_get,
         target_va: loc_get,
      });
      refs.push(CodeRef {
         insn_va:   chan_get,
         target_va: loc_get,
      });

      // Mixed direct `&State` (0x3a90 x 5) + `&CacheLock<State>` (0x3aa0 x 3)
      // must return 0x3a90 (NOT 0x3a80).
      for off in [
         0x3A90u32, 0x3A90, 0x3A90, 0x3A90, 0x3A90, 0x3AA0, 0x3AA0, 0x3AA0,
      ] {
         let pc = text_va + text.len() as u64;
         let mut code = vec![0x48, 0x8D, 0x8F];
         code.extend_from_slice(&off.to_le_bytes());
         emit_call(&mut code, pc, user_get);
         add_fn(&mut text, &mut starts, text_va, &code, 0x20);
      }
      // Pure `&CacheLock<State>` (0x4100 x 4) must still return 0x40f0.
      // Prefix with a 10-byte `movabs rax, ...` whose tail bytes `48 B8` at
      // offset 8..10 swallow the real `lea rcx, [rdi + 0x4100]` at 10..17 when
      // decoded from `site - 32` (= 5), proving function-aligned decoding.
      for _ in 0..4 {
         let pc = text_va + text.len() as u64;
         let mut code = vec![
            0x48, 0xB8, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x48, 0xB8, // 0..10
            0x48, 0x8D, 0x8F, 0x00, 0x41, 0x00, 0x00, // 10..17: lea rcx, [rdi + 0x4100]
            0x48, 0xBA, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, // 17..27: movabs rdx, 0
            0x49, 0xB8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, // 27..37: movabs r8, 0
         ];
         emit_call(&mut code, pc, chan_get);
         add_fn(&mut text, &mut starts, text_va, &code, 0x40);
      }
      starts.push(text_va + text.len() as u64);

      let img = BinaryImage {
         format:          BinaryFormat::Pe,
         arch:            Arch::X64,
         base_va:         base,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         text_va,
            bytes:      &text,
            executable: true,
         },
         rodata:          vec![Section {
            name:       ".rdata".to_owned(),
            va:         ro_va,
            bytes:      &rodata,
            executable: false,
         }],
         data:            vec![Section {
            name:       ".data".to_owned(),
            va:         data_va,
            bytes:      &data,
            executable: false,
         }],
         function_starts: starts,
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      let anchors = ActionAnchors::collect(&img);
      let sigs = anchors
         .locate_all_actions(&img, &refs, None, None, None, None, None, None)
         .expect("scan succeeds for direct pass-1 getters");
      assert_eq!(sigs.store.users_off, Some(0x3A90));
      assert_eq!(sigs.store.channels_off, Some(0x40F0));
   }
}

#[test]
fn keeps_register_args_requires_unclobbered_six_args_across_abis() {
   let base = 0x1_0000_1000u64;
   let check = |arch: Arch, format: BinaryFormat, code: &[u8]| -> bool {
      let img = img_with(arch, format, base, code, &[], &[], vec![
         base,
         base + code.len() as u64,
      ]);
      keeps_register_args(&img, (base, base + code.len() as u64))
   };
   let words = |ws: &[u32]| -> Vec<u8> { ws.iter().flat_map(|w| w.to_le_bytes()).collect() };

   // ARM64: all 6 register args `x0..=x5` saved before `bl`.
   let arm_ok = words(&[
      0xAA05_03F3, // mov x19, x5
      0xAA04_03F7, // mov x23, x4
      0xAA03_03F8, // mov x24, x3
      0xAA02_03F4, // mov x20, x2
      0xAA01_03F5, // mov x21, x1
      0xAA00_03F6, // mov x22, x0
      0x9400_0002, // bl +8
      0xD65F_03C0, // ret
   ]);
   assert!(check(Arch::Arm64, BinaryFormat::MachO, &arm_ok));

   // ARM64: only 4 register args (`x0..=x3`), missing `x4`/`x5`.
   let arm_four = words(&[
      0xAA03_03F8,
      0xAA02_03F4,
      0xAA01_03F5,
      0xAA00_03F6,
      0x9400_0002,
      0xD65F_03C0,
   ]);
   assert!(!check(Arch::Arm64, BinaryFormat::MachO, &arm_four));

   // ARM64: `x3` overwritten by `mov w3, #8` before `mov x24, x3`.
   let arm_clobbered = words(&[
      0xAA05_03F3,
      0xAA04_03F7,
      0x5280_0103, // mov w3, #8 (clobbers x3)
      0xAA03_03F8, // mov x24, x3 (too late)
      0xAA02_03F4,
      0xAA01_03F5,
      0xAA00_03F6,
      0x9400_0002,
      0xD65F_03C0,
   ]);
   assert!(!check(Arch::Arm64, BinaryFormat::MachO, &arm_clobbered));

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   {
      // Win64 PE: `r9` overwritten by `xor r9d, r9d` before `mov r12, r9`.
      let pe_clobbered = vec![
         0x45, 0x31, 0xC9, // xor r9d, r9d
         0x4D, 0x89, 0xCC, // mov r12, r9
         0x4C, 0x89, 0xC3, // mov rbx, r8
         0x49, 0x89, 0xD6, // mov r14, rdx
         0x48, 0x89, 0xCE, // mov rsi, rcx
         0x48, 0x8B, 0x7D, 0x60, // mov rdi, [rbp+0x60]
         0x4C, 0x8B, 0x65, 0x68, // mov r12, [rbp+0x68]
         0xC3,
      ];
      assert!(!check(Arch::X64, BinaryFormat::Pe, &pe_clobbered));

      // Win64 PE: `[rbp+0x68]` written locally before reading -> not a caller
      // arg.
      let pe_local_spill = vec![
         0x4D, 0x89, 0xCC, // mov r12, r9
         0x4C, 0x89, 0xC3, // mov rbx, r8
         0x49, 0x89, 0xD6, // mov r14, rdx
         0x48, 0x89, 0xCE, // mov rsi, rcx
         0x48, 0x89, 0x45, 0x68, // mov [rbp+0x68], rax
         0x48, 0x8B, 0x7D, 0x60, // mov rdi, [rbp+0x60]
         0x4C, 0x8B, 0x65, 0x68, // mov r12, [rbp+0x68]
         0xC3,
      ];
      assert!(!check(Arch::X64, BinaryFormat::Pe, &pe_local_spill));

      // SysV x64: needs `r8` and `r9` in addition to `rdi, rsi, rdx, rcx`.
      let sysv_six = vec![
         0x49, 0x89, 0xFF, // mov r15, rdi
         0x49, 0x89, 0xF6, // mov r14, rsi
         0x49, 0x89, 0xD5, // mov r13, rdx
         0x49, 0x89, 0xCC, // mov r12, rcx
         0x4C, 0x89, 0xC3, // mov rbx, r8
         0x4C, 0x89, 0xCD, // mov rbp, r9
         0xC3,
      ];
      assert!(check(Arch::X64, BinaryFormat::MachO, &sysv_six));
      let sysv_four = &sysv_six[..12];
      let mut sysv_four = sysv_four.to_vec();
      sysv_four.push(0xC3);
      assert!(!check(Arch::X64, BinaryFormat::MachO, &sysv_four));

      // SysV x64: spilling `rdx` and `r9` directly to `[rbp-0x30]`/`[rbp-0x38]`
      // (as on Intel Mac `mark_guilds_read_fn`) must be accepted.
      let sysv_spilled = vec![
         0x4C, 0x89, 0x4D, 0xC8, // mov [rbp-0x38], r9
         0x4D, 0x89, 0xC5, // mov r13, r8
         0x48, 0x89, 0xCB, // mov rbx, rcx
         0x48, 0x89, 0x55, 0xD0, // mov [rbp-0x30], rdx
         0x49, 0x89, 0xF7, // mov r15, rsi
         0x49, 0x89, 0xFC, // mov r12, rdi
         0xC3,
      ];
      assert!(check(Arch::X64, BinaryFormat::MachO, &sysv_spilled));

      // SysV x64: storing `r9` through a non-frame register `r10` is NOT a
      // stack spill -> rejected.
      let sysv_non_frame = vec![
         0x4D, 0x89, 0x4A, 0x10, // mov [r10+0x10], r9
         0x4D, 0x89, 0xC5, // mov r13, r8
         0x48, 0x89, 0xCB, // mov rbx, rcx
         0x48, 0x89, 0x55, 0xD0, // mov [rbp-0x30], rdx
         0x49, 0x89, 0xF7, // mov r15, rsi
         0x49, 0x89, 0xFC, // mov r12, rdi
         0xC3,
      ];
      assert!(!check(Arch::X64, BinaryFormat::MachO, &sysv_non_frame));

      // Win64 PE: spilling `r9` to `[rsp+0x20]` shadow space is accepted.
      let pe_spilled = vec![
         0x4C, 0x89, 0x4C, 0x24, 0x20, // mov [rsp+0x20], r9
         0x4C, 0x89, 0xC3, // mov rbx, r8
         0x49, 0x89, 0xD6, // mov r14, rdx
         0x48, 0x89, 0xCE, // mov rsi, rcx
         0x48, 0x8B, 0x7D, 0x60, // mov rdi, [rbp+0x60]
         0x4C, 0x8B, 0x65, 0x68, // mov r12, [rbp+0x68]
         0xC3,
      ];
      assert!(check(Arch::X64, BinaryFormat::Pe, &pe_spilled));
   }

   // ARM64: spilling `x4` and `x5` via `stp x4, x5, [sp, #0x10]` (`rt2 = x5`)
   // and via an outlined leaf prologue stub must be accepted.
   let arm_stp = words(&[
      0xA901_17E4, // stp x4, x5, [sp, #0x10]
      0xAA03_03F8,
      0xAA02_03F4,
      0xAA01_03F5,
      0xAA00_03F6,
      0x9400_0002,
      0xD65F_03C0,
   ]);
   assert!(check(Arch::Arm64, BinaryFormat::MachO, &arm_stp));

   let arm_outlined = words(&[
      0x9400_0002, // bl stub (+8)
      0xD65F_03C0, // ret
      0xA901_17E4, // stub: stp x4, x5, [sp, #0x10]
      0xA902_0FE2, // stp x2, x3, [sp, #0x20]
      0xA903_07E0, // stp x0, x1, [sp, #0x30]
      0xD65F_03C0, // ret
   ]);
   let img_out = img_with(
      Arch::Arm64,
      BinaryFormat::MachO,
      base,
      &arm_outlined,
      &[],
      &[],
      vec![base, base + 8, base + arm_outlined.len() as u64],
   );
   assert!(keeps_register_args(&img_out, (base, base + 8)));
}
