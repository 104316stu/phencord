use super::{
   sidebar_collapse::{
      SidebarCollapseSigs,
      locate_sidebar_collapse,
   },
   sidebar_collapse_decode::parse_column,
};
use crate::{
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      Section,
   },
   locate::locate_all,
};

const SIDEBAR_TYPE: &[u8] = b"discord_desktop_workspace::ui::sidebar_resize::SidebarResize";
const ADJACENT_SUFFIX: &[u8] = b"discord_desktop_workspace::ui::title_bar_slot::TitleBarModel";

fn arm64_adrp_add(pc: u64, target: u64, rd: u32) -> [u32; 2] {
   let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
   [
      0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5) | rd,
      0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (rd << 5) | rd,
   ]
}

fn arm64_bl(pc: u64, target: u64) -> u32 {
   0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)
}

fn arm64_fmov_imm(rd: u32, imm8: u8) -> u32 {
   0x1E20_1000 | (u32::from(imm8) << 13) | rd
}

fn push_words(buf: &mut Vec<u8>, words: &[u32]) {
   for w in words {
      buf.extend_from_slice(&w.to_le_bytes());
   }
}

struct Arm64FixtureOpts {
   render_calls_width: bool,
   end_drag_calls:     usize,
   column_count:       usize,
   column_border_op:   Arm64BorderOp,
   extra_width_dup:    bool,
   short_end_drag:     bool,
   include_type_str:   bool,
   include_loc_path:   bool,
}

#[derive(Clone, Copy)]
enum Arm64BorderOp {
   /// `fmov s1, #-1.0; fadd s0, s0, s1`
   AddNegOne,
   /// `fmov s1, #-2.0; fadd s0, s0, s1`
   AddNegTwo,
   /// `adrp+ldr s1, [pos_const]; fsub s0, s0, s1`
   SubLiteral(f32),
   /// `fmov s1, #+1.0; fadd s0, s0, s1` (invalid negative border `-1.0`)
   AddPosOne,
   /// No border instruction at all after `fsub s0, s8, s0`.
   None,
}

impl Default for Arm64FixtureOpts {
   fn default() -> Self {
      Self {
         render_calls_width: true,
         end_drag_calls:     1,
         column_count:       1,
         column_border_op:   Arm64BorderOp::AddNegOne,
         extra_width_dup:    false,
         short_end_drag:     false,
         include_type_str:   true,
         include_loc_path:   true,
      }
   }
}

struct BuiltFixture {
   text:     Vec<u8>,
   rodata:   Vec<u8>,
   data:     Vec<u8>,
   starts:   Vec<u64>,
   width:    u64,
   end_drag: u64,
   rail:     u64,
}

fn build_arm64_fixture(opts: Arm64FixtureOpts) -> BuiltFixture {
   let base = 0x1_0000_0000u64;
   let text_va = base + 0x4000;
   let ro_va = base + 0x10_0000;
   let data_va = base + 0x20_0000;

   let mut rodata = Vec::new();
   // First copy of SidebarResize (decoy copy) followed immediately by another
   // type name without NUL.
   let type_va_1 = ro_va + rodata.len() as u64;
   if opts.include_type_str {
      rodata.extend_from_slice(SIDEBAR_TYPE);
      rodata.extend_from_slice(ADJACENT_SUFFIX);
   } else {
      rodata.extend_from_slice(b"discord_desktop_workspace::ui::other::OtherThing");
   }
   let type_va_2 = ro_va + rodata.len() as u64;
   if opts.include_type_str {
      rodata.extend_from_slice(SIDEBAR_TYPE);
      rodata.extend_from_slice(ADJACENT_SUFFIX);
   }
   let loc_path = if opts.include_loc_path {
      b"crates/discord-desktop-workspace/src/ui/sidebar_resize.rs".as_slice()
   } else {
      b"crates/discord-desktop-workspace/src/ui/other.rs".as_slice()
   };
   let loc_path_va = ro_va + rodata.len() as u64;
   rodata.extend_from_slice(loc_path);
   while !rodata.len().is_multiple_of(4) {
      rodata.push(0);
   }
   let border_lit_va = ro_va + rodata.len() as u64;
   if let Arm64BorderOp::SubLiteral(val) = opts.column_border_op {
      rodata.extend_from_slice(&val.to_le_bytes());
   } else {
      rodata.extend_from_slice(&1.0_f32.to_le_bytes());
   }

   // `core::panic::Location` slot: `{ ptr, len, line, col }`
   let mut data = Vec::new();
   let loc_slot_va = data_va;
   data.extend_from_slice(&loc_path_va.to_le_bytes());
   data.extend_from_slice(&(loc_path.len() as u64).to_le_bytes());
   data.extend_from_slice(&236u32.to_le_bytes());
   data.extend_from_slice(&6u32.to_le_bytes());

   let mut text = Vec::new();
   let mut starts = Vec::new();
   let emit_fn = |text: &mut Vec<u8>, starts: &mut Vec<u64>, words: &[u32]| -> u64 {
      let va = text_va + text.len() as u64;
      starts.push(va);
      push_words(text, words);
      va
   };

   // 1. `rail()` at a clean entry.
   let rail = emit_fn(&mut text, &mut starts, &[
      0x1E2E_1000, // fmov s0, #...
      0xD65F_03C0, // ret
      0xD503_201F,
      0xD503_201F,
   ]);
   let helper_a = emit_fn(&mut text, &mut starts, &[0xD65F_03C0; 4]);
   let helper_b = emit_fn(&mut text, &mut starts, &[0xD65F_03C0; 4]);

   // 2. Decoy 1-ref function (like `0x700b884` on st-mac): not called by
   //    Workspace::render or end_drag.
   let decoy_va = text_va + text.len() as u64;
   starts.push(decoy_va);
   let [d0, d1] = arm64_adrp_add(decoy_va, type_va_1, 2);
   push_words(&mut text, &[
      d0,
      d1,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD503_201F,
      0xD65F_03C0,
   ]);

   // 3. `width(workspace, app) -> f32` (1 ref to `type_va_2`, size >= 0x20).
   let width = text_va + text.len() as u64;
   starts.push(width);
   let [w0, w1] = arm64_adrp_add(width + 16, type_va_2, 2);
   push_words(&mut text, &[
      0xD100_C3FF, // sub sp, sp, #0x30
      0xA901_4FF4, // stp x20, x19, [sp, #0x10]
      0xA902_7BFD, // stp x29, x30, [sp, #0x20]
      0x9100_83FD, // add x29, sp, #0x20
      w0,
      w1,
      0xD503_201F,
      0xD503_201F,
      0xD65F_03C0,
   ]);

   // Optional duplicate `width` candidate.
   let width_dup = if opts.extra_width_dup {
      let va = text_va + text.len() as u64;
      starts.push(va);
      let [u0, u1] = arm64_adrp_add(va + 16, type_va_2, 2);
      push_words(&mut text, &[
         0xD100_C3FF,
         0xA901_4FF4,
         0xA902_7BFD,
         0x9100_83FD,
         u0,
         u1,
         0xD503_201F,
         0xD503_201F,
         0xD65F_03C0,
      ]);
      Some(va)
   } else {
      None
   };

   // 4. `publish` decoys:
   //    - a 2-call `publish` (`width` + `helper_a`, no float subtract/border)
   //    - a 3-call `publish` (`width` + `rail` + `helper_b` WITH float subtract
   //      and `-1.0` border)
   //    Neither may ever match `column`.
   let publish_two_va = text_va + text.len() as u64;
   starts.push(publish_two_va);
   push_words(&mut text, &[
      arm64_bl(publish_two_va, width),
      arm64_bl(publish_two_va + 4, helper_a),
      0xD65F_03C0,
   ]);
   let publish_three_va = text_va + text.len() as u64;
   starts.push(publish_three_va);
   push_words(&mut text, &[
      arm64_bl(publish_three_va, width),
      0x4EA0_1C08, // mov v8.16b, v0.16b
      arm64_bl(publish_three_va + 8, rail),
      0x1E20_3900,             // fsub s0, s8, s0
      arm64_fmov_imm(1, 0xF0), // fmov s1, #-1.0
      0x1E21_2800,             // fadd s0, s0, s1
      arm64_bl(publish_three_va + 24, helper_b),
      0xD65F_03C0,
   ]);

   // 5. `column` caller(s) of `width`.
   for _ in 0..opts.column_count {
      let col_va = text_va + text.len() as u64;
      starts.push(col_va);
      let mut words = vec![
         arm64_bl(col_va, width),
         0x4EA0_1C08, // mov v8.16b, v0.16b
         arm64_bl(col_va + 8, rail),
         0x1E20_3900, // fsub s0, s8, s0
      ];
      match opts.column_border_op {
         Arm64BorderOp::AddNegOne => {
            words.push(arm64_fmov_imm(1, 0xF0)); // fmov s1, #-1.0
            words.push(0x1E21_2800); // fadd s0, s0, s1
         },
         Arm64BorderOp::AddNegTwo => {
            words.push(arm64_fmov_imm(1, 0x80)); // fmov s1, #-2.0
            words.push(0x1E21_2800); // fadd s0, s0, s1
         },
         Arm64BorderOp::SubLiteral(_) => {
            let adrp_pc = col_va + (words.len() as u64) * 4;
            let pages = ((border_lit_va >> 12) as i64 - (adrp_pc >> 12) as i64) as u32;
            let adrp = 0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5) | 9;
            let imm12 = (((border_lit_va & 0xFFF) >> 2) as u32) & 0xFFF;
            let ldr_s1 = 0xBD40_0000 | (imm12 << 10) | (9 << 5) | 1;
            words.push(adrp);
            words.push(ldr_s1);
            words.push(0x1E21_3800); // fsub s0, s0, s1
         },
         Arm64BorderOp::AddPosOne => {
            words.push(arm64_fmov_imm(1, 0x70)); // fmov s1, #+1.0
            words.push(0x1E21_2800); // fadd s0, s0, s1
         },
         Arm64BorderOp::None => {},
      }
      words.push(0xD65F_03C0); // ret
      push_words(&mut text, &words);
   }

   // 6. `Workspace::render`: references `loc_slot_va` and calls `width` (and
   //    optionally `width_dup`), plus calls `decoy_va` to prove a decoy without
   //    `end_drag` is rejected.
   let render_va = text_va + text.len() as u64;
   starts.push(render_va);
   let [l0, l1] = arm64_adrp_add(render_va, loc_slot_va, 4);
   let mut render_words = vec![l0, l1];
   render_words.push(arm64_bl(
      render_va + (render_words.len() as u64) * 4,
      decoy_va,
   ));
   if opts.render_calls_width {
      render_words.push(arm64_bl(render_va + (render_words.len() as u64) * 4, width));
   }
   if let Some(dup) = width_dup {
      render_words.push(arm64_bl(render_va + (render_words.len() as u64) * 4, dup));
   }
   render_words.push(0xD65F_03C0);
   push_words(&mut text, &render_words);

   // 7. `end_drag` caller(s): reference `SidebarResize` twice and call `width`.
   let mut end_drag = 0u64;
   for i in 0..opts.end_drag_calls {
      let va = text_va + text.len() as u64;
      if i == 0 {
         end_drag = va;
      }
      starts.push(va);
      if opts.short_end_drag {
         // Strictly fewer than 32 bytes at the very end of `.text`.
         let [a0, a1] = arm64_adrp_add(va, type_va_2, 2);
         let [b0, b1] = arm64_adrp_add(va + 8, type_va_2, 3);
         push_words(&mut text, &[
            a0,
            a1,
            b0,
            b1,
            arm64_bl(va + 16, width),
            0xD65F_03C0,
         ]);
      } else {
         let [a0, a1] = arm64_adrp_add(va + 4, type_va_2, 2);
         let [b0, b1] = arm64_adrp_add(va + 16, type_va_2, 3);
         let mut words = vec![
            0xD101_83FF, // sub sp, sp, #0x60
            a0,
            a1,
            arm64_bl(va + 12, width),
            b0,
            b1,
            0xD503_201F,
            0xD503_201F,
         ];
         if let Some(dup) = width_dup {
            words.push(arm64_bl(va + (words.len() as u64) * 4, dup));
         }
         words.push(0xD65F_03C0);
         push_words(&mut text, &words);
      }
   }

   BuiltFixture {
      text,
      rodata,
      data,
      starts,
      width,
      end_drag,
      rail,
   }
}

fn arm64_image(fx: &BuiltFixture) -> BinaryImage<'_> {
   let base = 0x1_0000_0000u64;
   BinaryImage {
      format:          BinaryFormat::MachO,
      arch:            Arch::Arm64,
      base_va:         base,
      slide:           0,
      text:            Section {
         name:       "__text".to_owned(),
         va:         base + 0x4000,
         bytes:      &fx.text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       "__const".to_owned(),
         va:         base + 0x10_0000,
         bytes:      &fx.rodata,
         executable: false,
      }],
      data:            vec![Section {
         name:       "__data_const".to_owned(),
         va:         base + 0x20_0000,
         bytes:      &fx.data,
         executable: false,
      }],
      function_starts: fx.starts.clone(),
      pointer_mode:    PointerMode::Direct,
      relocs:          Vec::new(),
      build_id:        None,
   }
}

#[test]
fn arm64_resolves_width_end_drag_rail_and_border_via_index() {
   let fx = build_arm64_fixture(Arm64FixtureOpts::default());
   let img = arm64_image(&fx);
   let want = SidebarCollapseSigs {
      width_rva:    img.va_to_rva(fx.width),
      end_drag_rva: img.va_to_rva(fx.end_drag),
      rail_rva:     img.va_to_rva(fx.rail),
      border:       1.0,
   };
   assert_eq!(locate_sidebar_collapse(&img), Ok(want.clone()));
   assert_eq!(locate_all(&img).sidebar_collapse, Ok(want));
}

#[test]
fn arm64_reads_actual_border_constant_from_column() {
   for (op, expected) in [
      (Arm64BorderOp::AddNegTwo, 2.0),
      (Arm64BorderOp::SubLiteral(3.5), 3.5),
   ] {
      let fx = build_arm64_fixture(Arm64FixtureOpts {
         column_border_op: op,
         ..Arm64FixtureOpts::default()
      });
      let img = arm64_image(&fx);
      let sigs = locate_sidebar_collapse(&img).expect("border variant should resolve");
      assert_eq!(sigs.border, expected);
   }
}

#[test]
fn arm64_rejects_missing_inlined_ambiguous_or_malformed_sites() {
   let cases: &[(&str, Arm64FixtureOpts, &str)] = &[
      (
         "missing type string",
         Arm64FixtureOpts {
            include_type_str: false,
            ..Arm64FixtureOpts::default()
         },
         "SidebarResize",
      ),
      (
         "missing panic location",
         Arm64FixtureOpts {
            include_loc_path: false,
            ..Arm64FixtureOpts::default()
         },
         "sidebar_resize.rs",
      ),
      (
         "inlined width (render does not call width)",
         Arm64FixtureOpts {
            render_calls_width: false,
            ..Arm64FixtureOpts::default()
         },
         "Workspace::render",
      ),
      (
         "missing end_drag",
         Arm64FixtureOpts {
            end_drag_calls: 0,
            ..Arm64FixtureOpts::default()
         },
         "end_drag",
      ),
      (
         "duplicate end_drag",
         Arm64FixtureOpts {
            end_drag_calls: 2,
            ..Arm64FixtureOpts::default()
         },
         "end_drag matched 2",
      ),
      (
         "duplicate width candidate",
         Arm64FixtureOpts {
            extra_width_dup: true,
            ..Arm64FixtureOpts::default()
         },
         "width matched 2",
      ),
      (
         "missing column (only publish calls width)",
         Arm64FixtureOpts {
            column_count: 0,
            ..Arm64FixtureOpts::default()
         },
         "column caller of width not found",
      ),
      (
         "duplicate column",
         Arm64FixtureOpts {
            column_count: 2,
            ..Arm64FixtureOpts::default()
         },
         "column caller of width matched 2",
      ),
      (
         "column without border constant",
         Arm64FixtureOpts {
            column_border_op: Arm64BorderOp::None,
            ..Arm64FixtureOpts::default()
         },
         "column caller of width not found",
      ),
      (
         "column with negative border",
         Arm64FixtureOpts {
            column_border_op: Arm64BorderOp::AddPosOne,
            ..Arm64FixtureOpts::default()
         },
         "column caller of width not found",
      ),
      (
         "end_drag lacks 32-byte probe room",
         Arm64FixtureOpts {
            short_end_drag: true,
            ..Arm64FixtureOpts::default()
         },
         "probe room",
      ),
   ];

   for (label, opts, needle) in cases {
      let fx = build_arm64_fixture(Arm64FixtureOpts {
         render_calls_width: opts.render_calls_width,
         end_drag_calls:     opts.end_drag_calls,
         column_count:       opts.column_count,
         column_border_op:   opts.column_border_op,
         extra_width_dup:    opts.extra_width_dup,
         short_end_drag:     opts.short_end_drag,
         include_type_str:   opts.include_type_str,
         include_loc_path:   opts.include_loc_path,
      });
      let img = arm64_image(&fx);
      let err = locate_sidebar_collapse(&img).expect_err(&format!("{label}: expected Err, got Ok"));
      assert!(err.contains(needle), "{label}: '{err}' missing '{needle}'");
   }
}

/// `width`, `rail` and `column` alone, with one number for the code to load.
fn only_column(code: Vec<u8>, base: u64, text: u64, number: f32) -> (BuiltFixture, u64) {
   let (width, rail, column) = (base + text, base + text + 16, base + text + 32);
   let fx = BuiltFixture {
      text: code,
      rodata: number.to_le_bytes().to_vec(),
      data: Vec::new(),
      starts: vec![width, rail, column],
      width,
      end_drag: 0,
      rail,
   };
   (fx, column)
}

#[test]
fn arm64_column_takes_nothing_but_the_rail_and_a_number_off_the_width() {
   let base = 0x1_0000_0000u64;
   let (width, rail, column) = (base + 0x4000, base + 0x4010, base + 0x4020);
   let parse = |into_rail: u64, words: &[u32]| {
      let mut code = Vec::new();
      push_words(&mut code, &[0xD65F_03C0; 8]);
      push_words(&mut code, &[
         arm64_bl(column, width),
         0x4EA0_1C08, // mov v8.16b, v0.16b
         arm64_bl(column + 8, rail + into_rail),
         0x1E20_3900, // fsub s0, s8, s0
      ]);
      push_words(&mut code, words);
      push_words(&mut code, &[0xD65F_03C0]);
      let (fx, at) = only_column(code, base, 0x4000, 1.0);
      parse_column(&arm64_image(&fx), at, width)
   };
   let minus_one = arm64_fmov_imm(1, 0xF0); // fmov s1, #-1.0
   let add = 0x1E21_2800; // fadd s0, s0, s1
   let [page, _] = arm64_adrp_add(column + 16, base + 0x10_0000, 9);
   let load = 0xBD40_0121; // ldr s1, [x9]
   let subtract = 0x1E21_3800; // fsub s0, s0, s1
   assert_eq!(parse(0, &[minus_one, add]), Some((rail, 1.0)));
   assert_eq!(parse(0, &[page, load, subtract]), Some((rail, 1.0)));

   assert_eq!(parse(4, &[minus_one, add]), None, "not a whole function");
   for (label, words) in [
      ("fsub s0, s0, s2", [0x1E22_3800, minus_one, add]),
      ("fmul s1, s1, s2", [minus_one, 0x1E22_0821, add]),
      ("braaz x16", [0xD61F_0A1F, minus_one, add]),
   ] {
      assert_eq!(parse(0, &words), None, "{label}");
   }
   for (label, word) in [
      ("ldr x9, [x9]", 0xF940_0129),
      ("ldp x8, x9, [x0]", 0xA940_2408),
   ] {
      assert_eq!(parse(0, &[page, word, load, subtract]), None, "{label}");
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
mod x64_tests {
   use super::*;

   fn emit_lea_rip(buf: &mut Vec<u8>, base_va: u64, rex_modrm: [u8; 3], target: u64) {
      let next_rip = base_va + buf.len() as u64 + 7;
      let disp = (target as i64 - next_rip as i64) as i32;
      buf.extend_from_slice(&rex_modrm);
      buf.extend_from_slice(&disp.to_le_bytes());
   }

   fn emit_call_rel32(buf: &mut Vec<u8>, base_va: u64, target: u64) {
      let next_rip = base_va + buf.len() as u64 + 5;
      let disp = (target as i64 - next_rip as i64) as i32;
      buf.push(0xE8);
      buf.extend_from_slice(&disp.to_le_bytes());
   }

   #[derive(Clone, Copy)]
   enum X64BorderOp {
      AddNeg(f32),
      SubPos(f32),
      None,
   }

   fn build_x64_pe(
      render_calls_width: bool,
      has_column: bool,
      border_op: X64BorderOp,
   ) -> BuiltFixture {
      let base = 0x1_4000_0000u64;
      let text_va = base + 0x1000;
      let ro_va = base + 0x10_0000;
      let data_va = base + 0x20_0000;

      let mut rodata = Vec::new();
      let type_va = ro_va;
      rodata.extend_from_slice(SIDEBAR_TYPE);
      rodata.extend_from_slice(ADJACENT_SUFFIX);
      // Windows path with backslashes (matching real Win64 PE Discord).
      let loc_path = b"external/discord-desktop-workspace/src\\ui\\sidebar_resize.rs";
      let loc_path_va = ro_va + rodata.len() as u64;
      rodata.extend_from_slice(loc_path);
      while !rodata.len().is_multiple_of(4) {
         rodata.push(0);
      }
      let const_va = ro_va + rodata.len() as u64;
      let const_bits = match border_op {
         X64BorderOp::AddNeg(b) => (-b).to_bits(),
         X64BorderOp::SubPos(b) => b.to_bits(),
         X64BorderOp::None => 0.0_f32.to_bits(),
      };
      rodata.extend_from_slice(&const_bits.to_le_bytes());

      let mut data = Vec::new();
      let loc_slot_va = data_va;
      data.extend_from_slice(&loc_path_va.to_le_bytes());
      data.extend_from_slice(&(loc_path.len() as u64).to_le_bytes());
      data.extend_from_slice(&236u32.to_le_bytes());
      data.extend_from_slice(&6u32.to_le_bytes());

      let mut text = Vec::new();
      let mut starts = Vec::new();

      // 1. `rail()`
      let rail = text_va + text.len() as u64;
      starts.push(rail);
      text.extend_from_slice(&[0x48, 0x83, 0xEC, 0x28, 0x48, 0x83, 0xC4, 0x28, 0xC3]);

      // Helper targets for `publish`
      let helper_a = text_va + text.len() as u64;
      starts.push(helper_a);
      text.push(0xC3);
      let helper_b = text_va + text.len() as u64;
      starts.push(helper_b);
      text.push(0xC3);

      // 2. `width` (1 ref to `type_va`, size >= 0x20)
      let width = text_va + text.len() as u64;
      starts.push(width);
      text.extend_from_slice(&[0x56, 0x57, 0x48, 0x83, 0xEC, 0x48]);
      emit_lea_rip(&mut text, text_va, [0x4C, 0x8D, 0x05], type_va); // lea r8, [rip+type_va]
      text.resize(text.len() + 20, 0x90);
      text.push(0xC3);

      // 3. `publish` decoy (3 calls, no float subtract/add)
      let publish_va = text_va + text.len() as u64;
      starts.push(publish_va);
      emit_call_rel32(&mut text, text_va, width);
      emit_call_rel32(&mut text, text_va, helper_a);
      emit_call_rel32(&mut text, text_va, helper_b);
      text.push(0xC3);

      // 4. `column`: `call width; movaps xmm6, xmm0; call rail; subss xmm6,
      //    xmm0; addss/subss xmm6, [rip+const_va]; movaps xmm0, xmm6; ret`
      if has_column {
         let col_va = text_va + text.len() as u64;
         starts.push(col_va);
         emit_call_rel32(&mut text, text_va, width);
         text.extend_from_slice(&[0x0F, 0x28, 0xF0]); // movaps xmm6, xmm0
         emit_call_rel32(&mut text, text_va, rail);
         text.extend_from_slice(&[0xF3, 0x0F, 0x5C, 0xF0]); // subss xmm6, xmm0
         match border_op {
            X64BorderOp::AddNeg(_) => {
               // F3 0F 58 35 disp32 : addss xmm6, [rip+disp32]
               let next_rip = text_va + text.len() as u64 + 8;
               let disp = (const_va as i64 - next_rip as i64) as i32;
               text.extend_from_slice(&[0xF3, 0x0F, 0x58, 0x35]);
               text.extend_from_slice(&disp.to_le_bytes());
            },
            X64BorderOp::SubPos(_) => {
               // F3 0F 5C 35 disp32 : subss xmm6, [rip+disp32]
               let next_rip = text_va + text.len() as u64 + 8;
               let disp = (const_va as i64 - next_rip as i64) as i32;
               text.extend_from_slice(&[0xF3, 0x0F, 0x5C, 0x35]);
               text.extend_from_slice(&disp.to_le_bytes());
            },
            X64BorderOp::None => {},
         }
         text.extend_from_slice(&[0x0F, 0x28, 0xC6, 0xC3]); // movaps xmm0, xmm6; ret
      }

      // 5. `Workspace::render`
      let render_va = text_va + text.len() as u64;
      starts.push(render_va);
      emit_lea_rip(&mut text, text_va, [0x48, 0x8D, 0x05], loc_slot_va); // lea rax, [rip+loc]
      if render_calls_width {
         emit_call_rel32(&mut text, text_va, width);
      }
      text.push(0xC3);

      // 6. `end_drag` (2 refs to `type_va`, calls `width`, >= 32 bytes)
      let end_drag = text_va + text.len() as u64;
      starts.push(end_drag);
      text.extend_from_slice(&[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x68]);
      emit_lea_rip(&mut text, text_va, [0x4C, 0x8D, 0x05], type_va);
      emit_call_rel32(&mut text, text_va, width);
      emit_lea_rip(&mut text, text_va, [0x4C, 0x8D, 0x0D], type_va);
      text.resize(text.len() + 16, 0x90);
      text.push(0xC3);

      BuiltFixture {
         text,
         rodata,
         data,
         starts,
         width,
         end_drag,
         rail,
      }
   }

   fn x64_pe_image(fx: &BuiltFixture) -> BinaryImage<'_> {
      let base = 0x1_4000_0000u64;
      BinaryImage {
         format:          BinaryFormat::Pe,
         arch:            Arch::X64,
         base_va:         base,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         base + 0x1000,
            bytes:      &fx.text,
            executable: true,
         },
         rodata:          vec![Section {
            name:       ".rdata".to_owned(),
            va:         base + 0x10_0000,
            bytes:      &fx.rodata,
            executable: false,
         }],
         data:            vec![Section {
            name:       ".rdata".to_owned(),
            va:         base + 0x20_0000,
            bytes:      &fx.data,
            executable: false,
         }],
         function_starts: fx.starts.clone(),
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      }
   }

   #[test]
   fn x64_pe_resolves_width_end_drag_rail_and_border() {
      let fx = build_x64_pe(true, true, X64BorderOp::AddNeg(1.0));
      let img = x64_pe_image(&fx);
      let want = SidebarCollapseSigs {
         width_rva:    img.va_to_rva(fx.width),
         end_drag_rva: img.va_to_rva(fx.end_drag),
         rail_rva:     img.va_to_rva(fx.rail),
         border:       1.0,
      };
      assert_eq!(locate_sidebar_collapse(&img), Ok(want.clone()));
      assert_eq!(locate_all(&img).sidebar_collapse, Ok(want));

      let fx2 = build_x64_pe(true, true, X64BorderOp::SubPos(2.5));
      let img2 = x64_pe_image(&fx2);
      assert_eq!(locate_sidebar_collapse(&img2).unwrap().border, 2.5);
   }

   #[test]
   fn x64_column_takes_nothing_but_the_rail_and_a_number_off_the_width() {
      const LOAD: &[u8] = &[0xF3, 0x0F, 0x10, 0x0D]; // movss xmm1, [rip+number]
      const ADD: &[u8] = &[0xF3, 0x0F, 0x58, 0x35]; // addss xmm6, [rip+number]
      const SUBTRACT: &[u8] = &[0xF3, 0x0F, 0x5C, 0x35]; // subss xmm6, [rip+number]
      let base = 0x1_4000_0000u64;
      let (width, rail) = (base + 0x1000, base + 0x1010);
      let parse = |into_rail: u64, number: f32, parts: &[&[u8]]| {
         let mut code = vec![0xC3; 32];
         emit_call_rel32(&mut code, width, width);
         code.extend_from_slice(&[0x0F, 0x28, 0xF0]); // movaps xmm6, xmm0
         emit_call_rel32(&mut code, width, rail + into_rail);
         for part in parts {
            code.extend_from_slice(part);
            if [LOAD, ADD, SUBTRACT].contains(part) {
               let next = width + code.len() as u64 + 4;
               code.extend_from_slice(&((base + 0x10_0000 - next) as u32).to_le_bytes());
            }
         }
         code.extend_from_slice(&[0x0F, 0x28, 0xC6, 0xC3]); // movaps xmm0, xmm6; ret
         let (fx, at) = only_column(code, base, 0x1000, number);
         parse_column(&x64_pe_image(&fx), at, width)
      };
      let minus_rail: &[u8] = &[0xF3, 0x0F, 0x5C, 0xF0]; // subss xmm6, xmm0
      assert_eq!(parse(0, -1.0, &[minus_rail, ADD]), Some((rail, 1.0)));
      assert_eq!(parse(0, 1.0, &[minus_rail, SUBTRACT]), Some((rail, 1.0)));

      assert_eq!(
         parse(4, -1.0, &[minus_rail, ADD]),
         None,
         "not a whole function"
      );
      let other: &[u8] = &[0xF3, 0x0F, 0x5C, 0xF3]; // subss xmm6, xmm3
      assert_eq!(parse(0, -1.0, &[minus_rail, other, ADD]), None);
      let from_number: &[u8] = &[0xF3, 0x0F, 0x5C, 0xC8]; // subss xmm1, xmm0
      assert_eq!(parse(0, 1.0, &[LOAD, from_number, SUBTRACT]), None);
      let changed: &[u8] = &[0xF3, 0x0F, 0x59, 0xC8]; // mulss xmm1, xmm0
      let add_it: &[u8] = &[0xF3, 0x0F, 0x58, 0xF1]; // addss xmm6, xmm1
      assert_eq!(
         parse(0, -1.0, &[minus_rail, LOAD, add_it]),
         Some((rail, 1.0))
      );
      assert_eq!(parse(0, -1.0, &[minus_rail, LOAD, changed, add_it]), None);
   }

   #[test]
   fn x64_rejects_inlined_width_and_publish_only_or_borderless_column() {
      let inlined = build_x64_pe(false, true, X64BorderOp::AddNeg(1.0));
      assert!(
         locate_sidebar_collapse(&x64_pe_image(&inlined))
            .unwrap_err()
            .contains("Workspace::render")
      );

      let no_col = build_x64_pe(true, false, X64BorderOp::AddNeg(1.0));
      assert!(
         locate_sidebar_collapse(&x64_pe_image(&no_col))
            .unwrap_err()
            .contains("column")
      );

      let no_border = build_x64_pe(true, true, X64BorderOp::None);
      assert!(
         locate_sidebar_collapse(&x64_pe_image(&no_border))
            .unwrap_err()
            .contains("column")
      );
   }
}
