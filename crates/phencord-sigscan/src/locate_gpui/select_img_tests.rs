//! Synthetic unit tests for `locate_img_helpers` verifying `div_child_img`
//! rejects decoy style helpers and stops at the first verified
//! `0x320`/`"ImageElement"` helper.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::locate_img_helpers;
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
