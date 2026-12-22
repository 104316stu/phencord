//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE, and x86-64 ELF64 RELA) tests
//! for `locate_plugins::wave3`, covering happy paths, layout shifts, descriptor
//! slots, decoy rejection, and serde backward compatibility.

use std::collections::HashSet;

use super::wave3::{
   Wave3Anchors,
   Wave3HookSigs,
   locate_wave3,
};
use crate::{
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      RelativeReloc,
      Section,
   },
   locate::find_code_refs,
};

const TEXT_VA: u64 = 0x10_0000;
const RODATA_VA: u64 = 0x20_0000;
const DATA_VA: u64 = 0x30_0000;

const GIF_FRONT_STR: &str =
   "discord_desktop_expressions::chat::gif_picker::GifPicker::fetch_front_page::{{closure}}";
const GIF_FAV_STR: &str =
   "discord_desktop_expressions::chat::gif_picker::GifPicker::load_favorites::{{closure}}";
const RIOT_STR: &str = "https://account.riotgames.com/#connected-accounts";

#[derive(Clone, Copy)]
enum Op {
   Call(&'static str),
   Text(&'static str),
   DescSlot(&'static str),
   Vtable(&'static str),
   Pad(usize),
}

struct FutVtable {
   name:    &'static str,
   drop_fn: &'static str,
   size:    u64,
   align:   u64,
   poll_fn: &'static str,
}

type Program = Vec<(&'static str, Vec<Op>)>;

fn targets() -> Vec<(BinaryFormat, Arch)> {
   if cfg!(any(target_arch = "x86_64", feature = "all-targets")) {
      vec![
         (BinaryFormat::MachO, Arch::Arm64),
         (BinaryFormat::Pe, Arch::X64),
         (BinaryFormat::Elf, Arch::X64),
      ]
   } else {
      vec![(BinaryFormat::MachO, Arch::Arm64)]
   }
}

fn encode(arch: Arch, op: Op, pc: u64, target: u64) -> Vec<u8> {
   let words = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
   let rel32 = |len: u64| ((target as i64 - (pc + len) as i64) as i32).to_le_bytes();
   match (arch, op) {
      (Arch::Arm64, Op::Call(_)) => {
         words(&[0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::Text(_) | Op::DescSlot(_) | Op::Vtable(_)) => {
         let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
         words(&[
            0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10),
         ])
      },
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(5)].concat(),
      (Arch::X64, Op::Text(_) | Op::DescSlot(_) | Op::Vtable(_)) => {
         [&[0x48, 0x8D, 0x15][..], &rel32(7)].concat()
      },
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
   }
}

fn ret(arch: Arch) -> &'static [u8] {
   match arch {
      Arch::Arm64 => &[0xC0, 0x03, 0x5F, 0xD6],
      Arch::X64 => &[0xC3],
   }
}

fn scan_fixture(
   format: BinaryFormat,
   arch: Arch,
   program: &Program,
   vtables: &[FutVtable],
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>) {
   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in program {
      starts.push(va);
      va += ops
         .iter()
         .map(|op| encode(arch, *op, va, va).len() as u64)
         .sum::<u64>();
      va += ret(arch).len() as u64;
   }
   let names: Vec<&'static str> = program.iter().map(|(n, _)| *n).collect();
   let fn_va = |name: &str| -> u64 {
      let idx = names.iter().position(|n| *n == name).unwrap();
      starts[idx]
   };

   let mut rodata = Vec::new();
   let mut str_vas: Vec<(&'static str, u64)> = Vec::new();
   let mut intern = |s: &'static str| -> u64 {
      if let Some((_, existing)) = str_vas.iter().find(|(k, _)| *k == s) {
         return *existing;
      }
      let tva = RODATA_VA + rodata.len() as u64;
      rodata.extend_from_slice(s.as_bytes());
      rodata.push(0);
      str_vas.push((s, tva));
      tva
   };

   let mut data = Vec::new();
   let mut relocs = Vec::new();
   let mut slot_vas: Vec<(&'static str, u64)> = Vec::new();
   let mut vt_vas: Vec<(&'static str, u64)> = Vec::new();

   for (_, ops) in program {
      for op in ops {
         match *op {
            Op::Text(s) => {
               intern(s);
            },
            Op::DescSlot(s) => {
               let target = intern(s);
               if !slot_vas.iter().any(|(k, _)| *k == s) {
                  let slot_va = DATA_VA + data.len() as u64;
                  if format == BinaryFormat::Elf {
                     data.extend_from_slice(&0u64.to_le_bytes());
                     relocs.push(RelativeReloc {
                        va:        slot_va,
                        target_va: target,
                     });
                  } else {
                     data.extend_from_slice(&target.to_le_bytes());
                  }
                  data.extend_from_slice(&(s.len() as u64).to_le_bytes());
                  slot_vas.push((s, slot_va));
               }
            },
            _ => {},
         }
      }
   }

   for vt in vtables {
      let vva = DATA_VA + data.len() as u64;
      let drop_va = fn_va(vt.drop_fn);
      let poll_va = fn_va(vt.poll_fn);
      if format == BinaryFormat::Elf {
         data.extend_from_slice(&0u64.to_le_bytes());
         relocs.push(RelativeReloc {
            va:        vva,
            target_va: drop_va,
         });
         data.extend_from_slice(&vt.size.to_le_bytes());
         data.extend_from_slice(&vt.align.to_le_bytes());
         data.extend_from_slice(&0u64.to_le_bytes());
         relocs.push(RelativeReloc {
            va:        vva + 24,
            target_va: poll_va,
         });
      } else {
         for w in [drop_va, vt.size, vt.align, poll_va] {
            data.extend_from_slice(&w.to_le_bytes());
         }
      }
      vt_vas.push((vt.name, vva));
   }

   let mut text = Vec::new();
   for (idx, (_, ops)) in program.iter().enumerate() {
      let mut pc = starts[idx];
      for op in ops {
         let target = match *op {
            Op::Call(n) => fn_va(n),
            Op::Text(s) => str_vas.iter().find(|(k, _)| *k == s).unwrap().1,
            Op::DescSlot(s) => slot_vas.iter().find(|(k, _)| *k == s).unwrap().1,
            Op::Vtable(n) => vt_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            Op::Pad(_) => pc,
         };
         let bytes = encode(arch, *op, pc, target);
         pc += bytes.len() as u64;
         text.extend_from_slice(&bytes);
      }
      text.extend_from_slice(ret(arch));
   }

   relocs.sort_by_key(|r| r.va);
   let img = BinaryImage {
      format,
      arch,
      base_va: 0,
      slide: 0,
      pointer_mode: PointerMode::Direct,
      text: Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      &text,
         executable: true,
      },
      rodata: vec![Section {
         name:       ".rodata".to_owned(),
         va:         RODATA_VA,
         bytes:      &rodata,
         executable: false,
      }],
      data: vec![Section {
         name:       ".data".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      function_starts: starts.clone(),
      relocs,
      build_id: None,
   };

   let anchors = Wave3Anchors::collect(&img);
   let mut target_vas = HashSet::new();
   anchors.extend_targets(&mut target_vas);
   let refs = find_code_refs(&img, &target_vas);
   let sigs = locate_wave3(&img, &anchors, &refs);
   let lookup = move |name: &str| {
      let idx = names.iter().position(|n| *n == name)?;
      Some(starts[idx])
   };
   (sigs, lookup)
}

fn full_program(pad: usize) -> (Program, Vec<FutVtable>) {
   let program = vec![
      ("drop_front", vec![Op::Pad(0x80)]),
      ("drop_fav", vec![Op::Pad(0x80)]),
      ("poll_front", vec![Op::Pad(0x200)]),
      ("poll_fav", vec![Op::Pad(0x200)]),
      ("suspicious_decoy", vec![
         Op::Pad(0x180),
         Op::Text("/downloads/"),
         Op::Text("/releases/download"),
      ]),
      ("suspicious_download", vec![
         Op::Pad(0x200 + pad),
         Op::Text("/downloads/"),
         Op::Text("/releases/download"),
         Op::Text("archive/refs/"),
         Op::Text("/user-attachments"),
      ]),
      ("link_decoy", vec![
         Op::Pad(0x300),
         Op::Text("/quest-preview"),
         Op::DescSlot(RIOT_STR),
      ]),
      ("link_open_checked", vec![
         Op::Pad(0x300 + pad),
         Op::Text("/quest-preview"),
         Op::DescSlot(RIOT_STR),
         Op::Call("suspicious_download"),
      ]),
      ("gif_front_wrap", vec![
         Op::Pad(0x60 + pad),
         Op::Vtable("vt_front"),
         Op::Text(GIF_FRONT_STR),
      ]),
      ("gif_fav_wrap", vec![
         Op::Pad(0x60 + pad),
         Op::Vtable("vt_fav"),
         Op::Text(GIF_FAV_STR),
      ]),
      ("gif_front_launcher", vec![
         Op::Pad(0x100 + pad),
         Op::Call("gif_front_wrap"),
      ]),
      ("gif_fav_launcher", vec![
         Op::Pad(0x100 + pad),
         Op::Call("gif_fav_wrap"),
      ]),
      ("gif_fav_dispatch", vec![
         Op::Pad(0x120 + pad),
         Op::Call("gif_fav_launcher"),
      ]),
      ("gif_picker_new_decoy", vec![
         Op::Pad(0x200),
         Op::Call("gif_front_launcher"),
      ]),
      ("gif_picker_new", vec![
         Op::Pad(0x200 + pad),
         Op::Call("gif_front_launcher"),
         Op::Call("gif_fav_dispatch"),
      ]),
   ];
   let vtables = vec![
      FutVtable {
         name:    "vt_front",
         drop_fn: "drop_front",
         size:    0x370,
         align:   8,
         poll_fn: "poll_front",
      },
      FutVtable {
         name:    "vt_fav",
         drop_fn: "drop_fav",
         size:    0x3A0,
         align:   8,
         poll_fn: "poll_fav",
      },
   ];
   (program, vtables)
}

#[test]
fn resolves_wave3_targets_across_formats_and_layout_shifts() {
   for (format, arch) in targets() {
      for pad in [0usize, 64] {
         let (program, vtables) = full_program(pad);
         let (sigs, at) = scan_fixture(format, arch, &program, &vtables);
         assert_eq!(
            sigs.suspicious_download_rva,
            at("suspicious_download"),
            "{format:?}/{arch:?} pad={pad}"
         );
         assert_eq!(
            sigs.link_open_checked_rva,
            at("link_open_checked"),
            "{format:?}/{arch:?} pad={pad}"
         );
         assert_eq!(
            sigs.gif_picker_front_page_rva,
            at("gif_front_launcher"),
            "{format:?}/{arch:?} pad={pad}"
         );
         assert_eq!(
            sigs.gif_picker_front_page_poll_rva,
            at("poll_front"),
            "{format:?}/{arch:?} pad={pad}"
         );
         assert_eq!(
            sigs.gif_picker_load_favorites_rva,
            at("gif_fav_launcher"),
            "{format:?}/{arch:?} pad={pad}"
         );
         assert_eq!(
            sigs.gif_picker_load_favorites_poll_rva,
            at("poll_fav"),
            "{format:?}/{arch:?} pad={pad}"
         );
         assert_eq!(
            sigs.gif_picker_new_rva,
            at("gif_picker_new"),
            "{format:?}/{arch:?} pad={pad}"
         );
         assert!(sigs.has_always_trust());
         assert!(sigs.has_better_gif_picker());
         assert_eq!(sigs.resolved_count(), 7);
         assert_eq!(sigs.chat_start_edit_rva, None);
         assert_eq!(sigs.chat_set_reply_rva, None);
         assert_eq!(sigs.emoji_autocomplete_rva, None);
         assert_eq!(sigs.animate_gifs_rva, None);
         assert_eq!(sigs.animate_emojis_rva, None);
         assert_eq!(sigs.animate_stickers_rva, None);
         assert_eq!(sigs.forum_default_sort_rva, None);
         assert_eq!(sigs.pending_count_rva, None);
         assert_eq!(sigs.guild_muted_badge_rva, None);
         assert_eq!(sigs.guild_activity_badge_rva, None);
      }
   }
}

#[test]
fn rejects_ambiguous_suspicious_download_and_link_candidates() {
   for (format, arch) in targets() {
      let (mut program, vtables) = full_program(0);
      program.push(("suspicious_dup", vec![
         Op::Pad(0x200),
         Op::Text("/downloads/"),
         Op::Text("/releases/download"),
         Op::Text("archive/refs/"),
         Op::Text("/user-attachments"),
      ]));
      program.push(("link_dup", vec![
         Op::Pad(0x300),
         Op::Text("/quest-preview"),
         Op::DescSlot(RIOT_STR),
      ]));
      let (sigs, _) = scan_fixture(format, arch, &program, &vtables);
      assert_eq!(sigs.suspicious_download_rva, None, "{format:?}/{arch:?}");
      assert_eq!(sigs.link_open_checked_rva, None, "{format:?}/{arch:?}");
      assert!(!sigs.has_always_trust());
   }
}

#[test]
fn rejects_insufficient_suspicious_hits_and_ambiguous_gif_callers() {
   for (format, arch) in targets() {
      let (mut program, mut vtables) = full_program(0);
      // Drop 2 of 4 literals so suspicious_download has only 2/4 (< 3).
      if let Some((_, ops)) = program
         .iter_mut()
         .find(|(n, _)| *n == "suspicious_download")
      {
         ops.retain(|op| !matches!(op, Op::Text("archive/refs/" | "/user-attachments")));
      }
      // Second caller of gif_front_wrap makes front_page launcher ambiguous.
      program.push(("gif_front_launcher_2", vec![
         Op::Pad(0x100),
         Op::Call("gif_front_wrap"),
      ]));
      // Break vt_fav align so poll fails closed while launcher still resolves.
      vtables[1].align = 16;

      let (sigs, at) = scan_fixture(format, arch, &program, &vtables);
      assert_eq!(sigs.suspicious_download_rva, None, "{format:?}/{arch:?}");
      assert_eq!(sigs.gif_picker_front_page_rva, None, "{format:?}/{arch:?}");
      assert_eq!(
         sigs.gif_picker_front_page_poll_rva,
         at("poll_front"),
         "{format:?}/{arch:?}"
      );
      assert_eq!(
         sigs.gif_picker_load_favorites_rva,
         at("gif_fav_launcher"),
         "{format:?}/{arch:?}"
      );
      assert_eq!(
         sigs.gif_picker_load_favorites_poll_rva, None,
         "{format:?}/{arch:?}"
      );
      assert!(!sigs.has_better_gif_picker());
   }
}

#[test]
fn rejects_missing_suspicious_call_and_duplicate_gif_wrapper() {
   for (format, arch) in targets() {
      let (mut program, vtables) = full_program(0);
      if let Some((_, ops)) = program.iter_mut().find(|(n, _)| *n == "link_open_checked") {
         ops.retain(|op| !matches!(op, Op::Call("suspicious_download")));
      }
      program.push(("gif_fav_wrap_dup", vec![
         Op::Pad(0x60),
         Op::Vtable("vt_fav"),
         Op::Text(GIF_FAV_STR),
      ]));
      let (sigs, at) = scan_fixture(format, arch, &program, &vtables);
      assert_eq!(sigs.suspicious_download_rva, at("suspicious_download"));
      assert_eq!(sigs.link_open_checked_rva, None, "{format:?}/{arch:?}");
      assert_eq!(
         sigs.gif_picker_load_favorites_rva, None,
         "{format:?}/{arch:?}"
      );
      assert_eq!(
         sigs.gif_picker_load_favorites_poll_rva, None,
         "{format:?}/{arch:?}"
      );
   }
}

#[test]
fn wave3_sigs_default_starts_empty() {
   let parsed = Wave3HookSigs::default();
   assert_eq!(parsed.resolved_count(), 0);
   assert!(!parsed.has_always_trust());
   assert!(!parsed.has_better_gif_picker());
   assert_eq!(parsed.gif_picker_new_rva, None);
}

#[test]
fn resolves_direct_gif_picker_new_and_rejects_ambiguous_or_incomplete() {
   for (format, arch) in targets() {
      // 1. Direct intersection (`fetch_front_page` + `load_favorites`).
      let (mut direct_prog, vtables) = full_program(0);
      direct_prog.retain(|(n, _)| *n != "gif_fav_dispatch" && *n != "gif_picker_new");
      direct_prog.push(("gif_picker_new_direct", vec![
         Op::Pad(0x200),
         Op::Call("gif_front_launcher"),
         Op::Call("gif_fav_launcher"),
      ]));
      let (sigs, at) = scan_fixture(format, arch, &direct_prog, &vtables);
      assert_eq!(
         sigs.gif_picker_new_rva,
         at("gif_picker_new_direct"),
         "{format:?}/{arch:?}"
      );
      assert!(sigs.has_better_gif_picker(), "{format:?}/{arch:?}");

      // 2. Ambiguous indirect callers fail closed to `None`.
      let (mut dup_prog, vtables) = full_program(0);
      dup_prog.push(("gif_picker_new_dup", vec![
         Op::Pad(0x200),
         Op::Call("gif_front_launcher"),
         Op::Call("gif_fav_dispatch"),
      ]));
      let (sigs_dup, _) = scan_fixture(format, arch, &dup_prog, &vtables);
      assert_eq!(sigs_dup.gif_picker_new_rva, None, "{format:?}/{arch:?}");
      assert!(!sigs_dup.has_better_gif_picker(), "{format:?}/{arch:?}");

      // 3. Missing `gif_fav_dispatch` call fails closed even when front caller
      //    exists.
      let (mut missing_prog, vtables) = full_program(0);
      if let Some((_, ops)) = missing_prog
         .iter_mut()
         .find(|(n, _)| *n == "gif_picker_new")
      {
         ops.retain(|op| !matches!(op, Op::Call("gif_fav_dispatch")));
      }
      let (sigs_missing, _) = scan_fixture(format, arch, &missing_prog, &vtables);
      assert_eq!(sigs_missing.gif_picker_new_rva, None, "{format:?}/{arch:?}");
      assert!(!sigs_missing.has_better_gif_picker(), "{format:?}/{arch:?}");
   }
}

#[test]
fn decode_gif_picker_layout_matches_101686_and_101991_on_arm64_and_x64() {
   let base = 0x1_0000_1000u64;
   for (struct_len, search_word) in [(0x4F0u32, 0x301u32), (0x4C8u32, 0x401u32)] {
      let ctx_off = struct_len - 0x18;
      let view_off = struct_len - 0x09;
      let flag_off = struct_len - 0x08;

      let mut arm = Vec::new();
      let bl = |from: u64, to: u64| -> u32 {
         0x9400_0000 | (((to as i64 - from as i64) >> 2) as u32 & 0x03FF_FFFF)
      };
      let new_va = base;
      let sub_va = base + 0x40;
      let memcpy_va = base + 0x80;
      arm.extend_from_slice(&bl(new_va, sub_va).to_le_bytes());
      // Decoy smaller field `memcpy`s (`0x340`, `0x350`), matching real Phoenix
      // builds.
      arm.extend_from_slice(&(0x5280_0002u32 | (0x340u32 << 5)).to_le_bytes());
      arm.extend_from_slice(&bl(new_va + 8, memcpy_va).to_le_bytes());
      arm.extend_from_slice(&(0x5280_0002u32 | (0x350u32 << 5)).to_le_bytes());
      arm.extend_from_slice(&bl(new_va + 16, memcpy_va).to_le_bytes());
      arm.extend_from_slice(&(0x5280_0002u32 | (struct_len << 5)).to_le_bytes());
      arm.extend_from_slice(&bl(new_va + 24, memcpy_va).to_le_bytes());
      arm.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());
      while arm.len() < 0x40 {
         arm.extend_from_slice(&0xD503_201Fu32.to_le_bytes());
      }
      arm.extend_from_slice(&(0xF940_0268u32 | ((ctx_off / 8) << 10)).to_le_bytes());
      arm.extend_from_slice(&(0x3940_0269u32 | (view_off << 10)).to_le_bytes());
      arm.extend_from_slice(&(0x9100_0268u32 | (view_off << 10)).to_le_bytes());
      arm.extend_from_slice(&(0x5280_0009u32 | (search_word << 5)).to_le_bytes());
      arm.extend_from_slice(&0x7900_0109u32.to_le_bytes());
      arm.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());
      while arm.len() < 0x80 {
         arm.extend_from_slice(&0xD503_201Fu32.to_le_bytes());
      }
      arm.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());

      let arm_img = BinaryImage {
         format:          BinaryFormat::MachO,
         arch:            Arch::Arm64,
         base_va:         base,
         slide:           0,
         text:            Section {
            name:       "__text".to_owned(),
            va:         base,
            bytes:      &arm,
            executable: true,
         },
         rodata:          Vec::new(),
         data:            Vec::new(),
         function_starts: vec![new_va, sub_va, memcpy_va, base + arm.len() as u64],
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      let got_arm = super::wave3::decode_gif_picker_layout(&arm_img, new_va).expect("arm64 layout");
      assert_eq!(got_arm.struct_len, struct_len as usize);
      assert_eq!(got_arm.ctx_off, ctx_off as usize);
      assert_eq!(got_arm.view_off, view_off as usize);
      assert_eq!(got_arm.flag_off, flag_off as usize);

      #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
      {
         let mut x = vec![0x90u8; 0x90];
         x[0] = 0xE8;
         x[1..5].copy_from_slice(&(0x40i32 - 5).to_le_bytes());
         // Decoy smaller field `memcpy` (`0x340`) matching real Phoenix builds.
         x[5..7].copy_from_slice(&[0x41, 0xB8]);
         x[7..11].copy_from_slice(&0x340u32.to_le_bytes());
         x[11] = 0xE8;
         x[12..16].copy_from_slice(&(0x80i32 - 16).to_le_bytes());
         x[16..18].copy_from_slice(&[0x41, 0xB8]);
         x[18..22].copy_from_slice(&struct_len.to_le_bytes());
         x[22] = 0xE8;
         x[23..27].copy_from_slice(&(0x80i32 - 27).to_le_bytes());
         x[27] = 0xC3;
         let mut p = 0x40;
         x[p..p + 3].copy_from_slice(&[0x48, 0x8B, 0x87]);
         x[p + 3..p + 7].copy_from_slice(&ctx_off.to_le_bytes());
         p += 7;
         x[p..p + 3].copy_from_slice(&[0x0F, 0xB6, 0x8F]);
         x[p + 3..p + 7].copy_from_slice(&view_off.to_le_bytes());
         p += 7;
         x[p..p + 3].copy_from_slice(&[0x66, 0xC7, 0x87]);
         x[p + 3..p + 7].copy_from_slice(&view_off.to_le_bytes());
         x[p + 7..p + 9].copy_from_slice(&(search_word as u16).to_le_bytes());
         x[p + 9] = 0xC3;
         x[0x80] = 0xC3;

         let x_img = BinaryImage {
            format:          BinaryFormat::Pe,
            arch:            Arch::X64,
            base_va:         base,
            slide:           0,
            text:            Section {
               name:       ".text".to_owned(),
               va:         base,
               bytes:      &x,
               executable: true,
            },
            rodata:          Vec::new(),
            data:            Vec::new(),
            function_starts: vec![base, base + 0x40, base + 0x80, base + x.len() as u64],
            pointer_mode:    PointerMode::Direct,
            relocs:          Vec::new(),
            build_id:        None,
         };
         let got_x = super::wave3::decode_gif_picker_layout(&x_img, base).expect("x64 layout");
         assert_eq!(got_x.struct_len, struct_len as usize);
         assert_eq!(got_x.ctx_off, ctx_off as usize);
         assert_eq!(got_x.view_off, view_off as usize);
         assert_eq!(got_x.flag_off, flag_off as usize);
      }
   }
}
