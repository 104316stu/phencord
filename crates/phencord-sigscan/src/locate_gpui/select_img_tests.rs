//! Synthetic unit tests for `locate_img_helpers` verifying `div_child_img`
//! rejects decoy style helpers and stops at the first verified
//! `0x320`/`"ImageElement"` helper.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   locate_img_helpers,
   locate_select_helpers,
};
use crate::{
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      Section,
   },
   locate::find_code_refs,
};

const TEXT_VA: u64 = 0x10_0000;
const RODATA_VA: u64 = 0x20_0000;

fn words(ws: &[u32]) -> Vec<u8> {
   ws.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn arm64_adrp_add(rd: u32, pc: u64, target: u64) -> [u32; 2] {
   let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
   let adrp = 0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5) | rd;
   let add = 0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (rd << 5) | rd;
   [adrp, add]
}

fn arm64_bl(pc: u64, target: u64) -> u32 {
   let imm26 = (((target as i64 - pc as i64) >> 2) as u32) & 0x03FF_FFFF;
   0x9400_0000 | imm26
}

fn arm64_movz(rd: u32, imm16: u32) -> u32 {
   0x5280_0000 | ((imm16 & 0xFFFF) << 5) | rd
}

const NOP: u32 = 0xD503_201F;
const RET: u32 = 0xD65F_03C0;

struct ImgFixture {
   text:          Vec<u8>,
   rodata:        Vec<u8>,
   starts:        Vec<u64>,
   banner_va:     u64,
   img_from_url:  u64,
   img_into:      u64,
   real_child_va: u64,
   div_new_va:    u64,
}

fn build_fixture(include_real_before_decoy: bool, include_div_new_after_real: bool) -> ImgFixture {
   let mut rodata = Vec::new();
   let https_va = RODATA_VA + rodata.len() as u64;
   rodata.extend_from_slice(b"https://example.com/banner.png\0");
   let banner_va = RODATA_VA + rodata.len() as u64;
   rodata.extend_from_slice(b"custom-themes-banner-art\0");
   let img_elem_va = RODATA_VA + rodata.len() as u64;
   rodata.extend_from_slice(b"mana_gpui::media::layout_image::ImageElement\0");
   let decoy_str_va = RODATA_VA + rodata.len() as u64;
   rodata.extend_from_slice(b"style_helper_decoy\0");

   // Fixed function starts (each 0x100 bytes apart keeps encoding simple).
   let caller_va = TEXT_VA;
   let img_from_url_va = TEXT_VA + 0x100;
   let img_into_va = TEXT_VA + 0x200;
   let real_child_va = TEXT_VA + 0x300;
   let real_inner_va = TEXT_VA + 0x400;
   let decoy_child_va = TEXT_VA + 0x500;
   let decoy_inner_va = TEXT_VA + 0x600;
   let second_real_va = TEXT_VA + 0x700;
   let div_new_va = TEXT_VA + 0x800;

   let mut text = vec![0u8; 0x900];
   let put = |buf: &mut [u8], va: u64, insns: &[u32]| {
      let off = (va - TEXT_VA) as usize;
      let bytes = words(insns);
      buf[off..off + bytes.len()].copy_from_slice(&bytes);
   };

   // Fill every function slot with RET padding first.
   for base in (TEXT_VA..TEXT_VA + 0x900).step_by(0x100) {
      let insns = vec![NOP; 0x3F];
      put(&mut text, base, &insns);
      put(&mut text, base + 0xFC, &[RET]);
   }

   // Caller builds banner image: https:// -> img_from_url -> banner_art ->
   // img_into -> [real_child] -> [div_new] -> decoy_child -> second_real.
   let mut c = Vec::new();
   let mut pc = caller_va;
   c.extend_from_slice(&arm64_adrp_add(0, pc, https_va));
   pc += 8;
   c.push(arm64_bl(pc, img_from_url_va));
   pc += 4;
   c.extend_from_slice(&arm64_adrp_add(2, pc, banner_va));
   pc += 8;
   c.push(arm64_bl(pc, img_into_va));
   pc += 4;
   if include_real_before_decoy {
      c.push(arm64_bl(pc, real_child_va));
      pc += 4;
   }
   if include_div_new_after_real {
      c.push(arm64_bl(pc, div_new_va));
      pc += 4;
   }
   c.push(arm64_bl(pc, decoy_child_va));
   pc += 4;
   c.push(arm64_bl(pc, second_real_va));
   c.push(RET);
   put(&mut text, caller_va, &c);

   // Real `div_child_img` (0x28..=0x100): 2 calls, first callee copies 0x320
   // bytes and references `ImageElement`.
   let mut rc = vec![NOP; 12];
   rc[0] = arm64_bl(real_child_va, real_inner_va);
   rc[4] = arm64_bl(real_child_va + 16, div_new_va);
   rc.push(RET);
   put(&mut text, real_child_va, &rc);

   let mut ri = vec![arm64_movz(2, 0x320)];
   ri.extend_from_slice(&arm64_adrp_add(0, real_inner_va + 4, img_elem_va));
   ri.push(RET);
   put(&mut text, real_inner_va, &ri);

   // Decoy style helper (`0x9fe2940`-shaped): 3 calls, has `adrp+add`, NO
   // `0x320` copy and NO `"ImageElement"` marker.
   let mut dc = vec![NOP; 12];
   dc[0] = arm64_bl(decoy_child_va, decoy_inner_va);
   dc[4] = arm64_bl(decoy_child_va + 16, decoy_inner_va);
   dc[8] = arm64_bl(decoy_child_va + 32, decoy_inner_va);
   dc.push(RET);
   put(&mut text, decoy_child_va, &dc);

   let di_pair = arm64_adrp_add(0, decoy_inner_va, decoy_str_va);
   put(&mut text, decoy_inner_va, &[di_pair[0], di_pair[1], RET]);

   // Second real helper appearing after decoy (proves `break;` stops at first
   // verified helper).
   let mut sc = vec![NOP; 12];
   sc[0] = arm64_bl(second_real_va, real_inner_va);
   sc[4] = arm64_bl(second_real_va + 16, div_new_va);
   sc.push(RET);
   put(&mut text, second_real_va, &sc);

   let starts: Vec<u64> = (TEXT_VA..TEXT_VA + 0x900).step_by(0x100).collect();
   ImgFixture {
      text,
      rodata,
      starts,
      banner_va,
      img_from_url: img_from_url_va,
      img_into: img_into_va,
      real_child_va,
      div_new_va,
   }
}

fn arm64_strb(rt: u32, rn: u32, off: u32) -> u32 {
   0x3900_0000 | (off << 10) | (rn << 5) | rt
}

fn arm64_ldrb(rt: u32, rn: u32, off: u32) -> u32 {
   0x3940_0000 | (off << 10) | (rn << 5) | rt
}

fn arm64_add_imm(rd: u32, rn: u32, imm12: u32) -> u32 {
   0x9100_0000 | ((imm12 & 0xFFF) << 10) | (rn << 5) | rd
}

fn arm64_str_x(rt: u32, rn: u32, off: u32) -> u32 {
   0xF900_0000 | ((off / 8) << 10) | (rn << 5) | rt
}

struct SelectArm64Fx {
   text:          Vec<u8>,
   rodata:        Vec<u8>,
   starts:        Vec<u64>,
   anchor_va:     u64,
   select_new_va: u64,
   real_opts_va:  u64,
   div_child_va:  u64,
   div_new_va:    u64,
}

fn build_relocated_select_arm64(
   with_decoy_before_selected: bool,
   selected_has_none_disc: bool,
   selected_store_off: u32,
) -> SelectArm64Fx {
   let mut rodata = Vec::new();
   let anchor_va = RODATA_VA;
   rodata.extend_from_slice(b"add-game-select\0");

   let far_sel_va = TEXT_VA;
   let decoy_opts_va = TEXT_VA + 0x100;
   let clone_va = TEXT_VA + 0x140;
   let caller_va = TEXT_VA + 0x1_0000;
   let decoy_byte_va = TEXT_VA + 0x1_0100;
   let placeholder_va = TEXT_VA + 0x1_0200;
   let on_change_va = TEXT_VA + 0x1_0300;
   let div_child_va = TEXT_VA + 0x1_0400;
   let div_new_va = TEXT_VA + 0x1_0500;
   let select_new_va = TEXT_VA + 0x1_0600;
   let real_opts_va = TEXT_VA + 0x1_0800;

   let mut text = vec![0u8; 0x1_0840];
   let put = |buf: &mut [u8], va: u64, insns: &[u32]| {
      let off = (va - TEXT_VA) as usize;
      let bytes = words(insns);
      buf[off..off + bytes.len()].copy_from_slice(&bytes);
   };
   let fill_nops = |buf: &mut [u8], start: u64, size: usize| {
      let n = size / 4;
      let mut insns = vec![NOP; n];
      insns[n - 1] = RET;
      put(buf, start, &insns);
   };

   for &(va, sz) in &[
      (far_sel_va, 0x100),
      (decoy_opts_va, 0x40),
      (clone_va, 0x300),
      (caller_va, 0x100),
      (decoy_byte_va, 0x100),
      (placeholder_va, 0x100),
      (on_change_va, 0x100),
      (div_child_va, 0x100),
      (div_new_va, 0x100),
      (select_new_va, 0x200),
      (real_opts_va, 0x40),
   ] {
      fill_nops(&mut text, va, sz);
   }

   // Relocated `Select::selected` far (`0x1_0600` delta > `0x400`) from
   // `Select::new`.
   let mut sel = Vec::new();
   if selected_has_none_disc {
      sel.push(arm64_movz(21, 0xFF));
   } else {
      sel.push(arm64_movz(21, 1));
   }
   sel.push(arm64_strb(21, 19, selected_store_off));
   sel.push(RET);
   put(&mut text, far_sel_va, &sel);

   // Slice-clone helper (>= 0x280 B, loads stride `0x138`).
   put(&mut text, clone_va, &[arm64_movz(2, 0x138), RET]);

   // Decoy `Select::options` immediately after relocated `far_sel_va` (proves
   // `search_anchor` falls back to `select_new_va`).
   put(&mut text, decoy_opts_va, &[
      arm64_add_imm(0, 19, 0x200),
      arm64_bl(decoy_opts_va + 4, clone_va),
      RET,
   ]);

   // Real `Select::options` immediately after `select_new_va`.
   put(&mut text, real_opts_va, &[
      arm64_add_imm(0, 19, 0x200),
      arm64_bl(real_opts_va + 4, clone_va),
      RET,
   ]);

   // `Select::new` (>= 0x100 B) writes empty Vec dangling ptr `8` at `[x19 +
   // 0x208]`.
   put(&mut text, select_new_va, &[
      arm64_movz(8, 8),
      arm64_str_x(8, 19, 0x208),
      RET,
   ]);

   // `Select::placeholder` loads byte at `[x0 + 0x2a8]`.
   put(&mut text, placeholder_va, &[arm64_ldrb(8, 0, 0x2A8), RET]);

   // Decoy byte setter between `placeholder` and `selected` (no `0xFF` disc).
   put(&mut text, decoy_byte_va, &[
      arm64_movz(21, 1),
      arm64_strb(21, 19, 0x240),
      RET,
   ]);

   // `Select::on_change` stores handler pointer at `[x19 + 0x3c8]` followed by
   // a vtable `adrp+add`.
   let mut oc = vec![arm64_str_x(8, 19, 0x3C8)];
   oc.extend_from_slice(&arm64_adrp_add(9, on_change_va + 4, anchor_va));
   oc.push(RET);
   put(&mut text, on_change_va, &oc);

   let mut c = Vec::new();
   let mut pc = caller_va;
   c.extend_from_slice(&arm64_adrp_add(0, pc, anchor_va));
   pc += 8;
   c.push(arm64_bl(pc, select_new_va));
   pc += 4;
   c.push(arm64_bl(pc, placeholder_va));
   pc += 4;
   if with_decoy_before_selected {
      c.push(arm64_bl(pc, decoy_byte_va));
      pc += 4;
   }
   c.push(arm64_bl(pc, far_sel_va));
   pc += 4;
   c.push(arm64_bl(pc, on_change_va));
   pc += 4;
   c.push(arm64_bl(pc, div_child_va));
   pc += 4;
   c.push(arm64_bl(pc, div_new_va));
   c.push(RET);
   put(&mut text, caller_va, &c);

   let starts = vec![
      far_sel_va,
      decoy_opts_va,
      clone_va,
      caller_va,
      decoy_byte_va,
      placeholder_va,
      on_change_va,
      div_child_va,
      div_new_va,
      select_new_va,
      real_opts_va,
   ];
   SelectArm64Fx {
      text,
      rodata,
      starts,
      anchor_va,
      select_new_va,
      real_opts_va,
      div_child_va,
      div_new_va,
   }
}

#[test]
fn locate_select_helpers_finds_far_relocated_selected_and_anchors_options_near_new() {
   let fx = build_relocated_select_arm64(true, true, 0x290);
   let img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0,
      slide:           0,
      pointer_mode:    PointerMode::Direct,
      text:            Section {
         name:       "__text".to_owned(),
         va:         TEXT_VA,
         bytes:      &fx.text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       "__cstring".to_owned(),
         va:         RODATA_VA,
         bytes:      &fx.rodata,
         executable: false,
      }],
      data:            Vec::new(),
      function_starts: fx.starts,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let anchors = HashSet::from([fx.anchor_va]);
   let refs = find_code_refs(&img, &anchors);
   let (sel_new, sel_opts, takes_vec, vec_off, div_child, sel_off, ph_off, oc_off) =
      locate_select_helpers(&img, &anchors, fx.div_new_va, &refs);
   assert_eq!(sel_new, Some(fx.select_new_va));
   assert_eq!(sel_opts, Some(fx.real_opts_va));
   assert!(!takes_vec);
   assert_eq!(vec_off, Some(0x200));
   assert_eq!(div_child, Some(fx.div_child_va));
   assert_eq!(sel_off, Some(0x290));
   assert_eq!(ph_off, Some(0x2A8));
   assert_eq!(oc_off, Some(0x3C8));
}

#[test]
fn locate_select_helpers_rejects_far_decoy_without_none_discriminant_or_above_placeholder() {
   for (has_disc, store_off) in [(false, 0x290), (true, 0x2B0)] {
      let fx = build_relocated_select_arm64(false, has_disc, store_off);
      let img = BinaryImage {
         format:          BinaryFormat::MachO,
         arch:            Arch::Arm64,
         base_va:         0,
         slide:           0,
         pointer_mode:    PointerMode::Direct,
         text:            Section {
            name:       "__text".to_owned(),
            va:         TEXT_VA,
            bytes:      &fx.text,
            executable: true,
         },
         rodata:          vec![Section {
            name:       "__cstring".to_owned(),
            va:         RODATA_VA,
            bytes:      &fx.rodata,
            executable: false,
         }],
         data:            Vec::new(),
         function_starts: fx.starts,
         relocs:          Vec::new(),
         build_id:        None,
      };
      let anchors = HashSet::from([fx.anchor_va]);
      let refs = find_code_refs(&img, &anchors);
      let (_, sel_opts, _, _, _, sel_off, ph_off, _) =
         locate_select_helpers(&img, &anchors, fx.div_new_va, &refs);
      assert_eq!(
         sel_off, None,
         "has_disc={has_disc} store_off={store_off:#x}"
      );
      assert_eq!(ph_off, Some(0x2A8));
      assert_eq!(sel_opts, Some(fx.real_opts_va));
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn locate_select_helpers_finds_far_relocated_selected_on_x64() {
   let rel32 = |pc: u64, len: u64, target: u64| -> [u8; 4] {
      ((target as i64 - (pc + len) as i64) as i32).to_le_bytes()
   };
   let mut rodata = Vec::new();
   let anchor_va = RODATA_VA;
   rodata.extend_from_slice(b"add-game-select\0");

   let far_sel_va = TEXT_VA;
   let decoy_opts_va = TEXT_VA + 0x100;
   let clone_va = TEXT_VA + 0x140;
   let caller_va = TEXT_VA + 0x1_0000;
   let decoy_byte_va = TEXT_VA + 0x1_0100;
   let placeholder_va = TEXT_VA + 0x1_0200;
   let on_change_va = TEXT_VA + 0x1_0300;
   let div_child_va = TEXT_VA + 0x1_0400;
   let div_new_va = TEXT_VA + 0x1_0500;
   let select_new_va = TEXT_VA + 0x1_0600;
   let real_opts_va = TEXT_VA + 0x1_0800;

   let mut text = vec![0x90u8; 0x1_0840];
   let put = |buf: &mut [u8], va: u64, bytes: &[u8]| {
      let off = (va - TEXT_VA) as usize;
      buf[off..off + bytes.len()].copy_from_slice(bytes);
   };
   let emit_opts = |buf: &mut [u8], va: u64| {
      // lea rdi, [rbx + 0x200]; call clone_va; ret
      let mut b = vec![0x48, 0x8D, 0xBB, 0x00, 0x02, 0x00, 0x00, 0xE8];
      b.extend_from_slice(&rel32(va + 7, 5, clone_va));
      b.push(0xC3);
      put(buf, va, &b);
   };

   // `Select::selected`: `mov byte ptr [rbx + 0x290], 0xff; ret`
   put(&mut text, far_sel_va, &[
      0xC6, 0x83, 0x90, 0x02, 0x00, 0x00, 0xFF, 0xC3,
   ]);
   // Clone helper (`mov r8d, 0x138; ret`, >= 0x280 B slot)
   put(&mut text, clone_va, &[
      0x41, 0xB8, 0x38, 0x01, 0x00, 0x00, 0xC3,
   ]);
   emit_opts(&mut text, decoy_opts_va);
   emit_opts(&mut text, real_opts_va);
   // `Select::new`: `mov eax, 8; mov [rbx + 0x208], rax; ret`
   put(&mut text, select_new_va, &[
      0xB8, 0x08, 0x00, 0x00, 0x00, 0x48, 0x89, 0x83, 0x08, 0x02, 0x00, 0x00, 0xC3,
   ]);
   // `Select::placeholder`: `movzx eax, byte ptr [rdi + 0x2a8]; ret`
   put(&mut text, placeholder_va, &[
      0x0F, 0xB6, 0x87, 0xA8, 0x02, 0x00, 0x00, 0xC3,
   ]);
   // Decoy byte setter: `mov byte ptr [rbx + 0x240], 1; ret` (no `0xFF`)
   put(&mut text, decoy_byte_va, &[
      0xC6, 0x83, 0x40, 0x02, 0x00, 0x00, 0x01, 0xC3,
   ]);
   // `Select::on_change`: `mov [rbx + 0x3c8], rax; lea r9, [rip + vtable]; ret`
   let mut oc = vec![0x48, 0x89, 0x83, 0xC8, 0x03, 0x00, 0x00, 0x4C, 0x8D, 0x0D];
   oc.extend_from_slice(&rel32(on_change_va + 7, 7, anchor_va));
   oc.push(0xC3);
   put(&mut text, on_change_va, &oc);
   put(&mut text, div_child_va, &[0xC3]);
   put(&mut text, div_new_va, &[0xC3]);

   let mut c = vec![0x48, 0x8D, 0x3D];
   c.extend_from_slice(&rel32(caller_va, 7, anchor_va));
   for dst in [
      select_new_va,
      placeholder_va,
      decoy_byte_va,
      far_sel_va,
      on_change_va,
      div_child_va,
      div_new_va,
   ] {
      let pc = caller_va + c.len() as u64;
      c.push(0xE8);
      c.extend_from_slice(&rel32(pc, 5, dst));
   }
   c.push(0xC3);
   put(&mut text, caller_va, &c);

   let starts = vec![
      far_sel_va,
      decoy_opts_va,
      clone_va,
      caller_va,
      decoy_byte_va,
      placeholder_va,
      on_change_va,
      div_child_va,
      div_new_va,
      select_new_va,
      real_opts_va,
   ];
   let img = BinaryImage {
      format:          BinaryFormat::Elf,
      arch:            Arch::X64,
      base_va:         0,
      slide:           0,
      pointer_mode:    PointerMode::Direct,
      text:            Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      &text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       ".rodata".to_owned(),
         va:         RODATA_VA,
         bytes:      &rodata,
         executable: false,
      }],
      data:            Vec::new(),
      function_starts: starts,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let anchors = HashSet::from([anchor_va]);
   let refs = find_code_refs(&img, &anchors);
   let (sel_new, sel_opts, _, vec_off, div_child, sel_off, ph_off, oc_off) =
      locate_select_helpers(&img, &anchors, div_new_va, &refs);
   assert_eq!(sel_new, Some(select_new_va));
   assert_eq!(sel_opts, Some(real_opts_va));
   assert_eq!(vec_off, Some(0x200));
   assert_eq!(div_child, Some(div_child_va));
   assert_eq!(sel_off, Some(0x290));
   assert_eq!(ph_off, Some(0x2A8));
   assert_eq!(oc_off, Some(0x3C8));
}

#[test]
fn locate_img_helpers_breaks_at_first_image_element_and_rejects_decoy() {
   // Even without `div_new_va` separating real from decoy + second_real,
   // `locate_img_helpers` must stop at `real_child_va` and never overwrite it
   // with `decoy_child_va` or `second_real_va`.
   let fx = build_fixture(true, false);
   let img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0,
      slide:           0,
      pointer_mode:    PointerMode::Direct,
      text:            Section {
         name:       "__text".to_owned(),
         va:         TEXT_VA,
         bytes:      &fx.text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       "__cstring".to_owned(),
         va:         RODATA_VA,
         bytes:      &fx.rodata,
         executable: false,
      }],
      data:            Vec::new(),
      function_starts: fx.starts,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let banners = HashSet::from([fx.banner_va]);
   let refs = find_code_refs(&img, &banners);
   assert_eq!(
      locate_img_helpers(&img, &banners, fx.div_new_va, &refs),
      (
         Some(fx.img_from_url),
         Some(fx.img_into),
         Some(fx.real_child_va)
      )
   );
}

#[test]
fn locate_img_helpers_skips_decoy_without_image_element_marker() {
   // When only `decoy_child_va` precedes `second_real_va`, the decoy must be
   // skipped and `second_real_va` selected.
   let fx = build_fixture(false, false);
   let second_real = TEXT_VA + 0x700;
   let img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0,
      slide:           0,
      pointer_mode:    PointerMode::Direct,
      text:            Section {
         name:       "__text".to_owned(),
         va:         TEXT_VA,
         bytes:      &fx.text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       "__cstring".to_owned(),
         va:         RODATA_VA,
         bytes:      &fx.rodata,
         executable: false,
      }],
      data:            Vec::new(),
      function_starts: fx.starts,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let banners = HashSet::from([fx.banner_va]);
   let refs = find_code_refs(&img, &banners);
   assert_eq!(
      locate_img_helpers(&img, &banners, fx.div_new_va, &refs),
      (Some(fx.img_from_url), Some(fx.img_into), Some(second_real))
   );
}

#[test]
fn locate_img_helpers_accepts_inlined_0x320_in_div_child_img() {
   let mut fx = build_fixture(true, false);
   let real_child_va = TEXT_VA + 0x300;
   let real_inner_va = TEXT_VA + 0x400;
   let decoy_inner_va = TEXT_VA + 0x600;
   let put = |buf: &mut [u8], va: u64, insns: &[u32]| {
      let off = (va - TEXT_VA) as usize;
      let bytes = words(insns);
      buf[off..off + bytes.len()].copy_from_slice(&bytes);
   };
   // Place `movz x2, #0x320` inside `div_child_img` (`csteps`) while
   // `first_callee` (`real_inner_va`) only has an `adrp+add` (no `0x320` and
   // no `"ImageElement"` marker), simulating inlined `AnyElement::new`.
   let mut rc = vec![NOP; 12];
   rc[0] = arm64_bl(real_child_va, decoy_inner_va);
   rc[2] = arm64_movz(2, 0x320);
   rc[4] = arm64_bl(real_child_va + 16, fx.div_new_va);
   rc.push(RET);
   put(&mut fx.text, real_child_va, &rc);
   put(&mut fx.text, real_inner_va, &[RET]);

   let img = BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         0,
      slide:           0,
      pointer_mode:    PointerMode::Direct,
      text:            Section {
         name:       "__text".to_owned(),
         va:         TEXT_VA,
         bytes:      &fx.text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       "__cstring".to_owned(),
         va:         RODATA_VA,
         bytes:      &fx.rodata,
         executable: false,
      }],
      data:            Vec::new(),
      function_starts: fx.starts,
      relocs:          Vec::new(),
      build_id:        None,
   };
   let banners = HashSet::from([fx.banner_va]);
   let refs = find_code_refs(&img, &banners);
   assert_eq!(
      locate_img_helpers(&img, &banners, fx.div_new_va, &refs),
      (
         Some(fx.img_from_url),
         Some(fx.img_into),
         Some(fx.real_child_va)
      )
   );
}
