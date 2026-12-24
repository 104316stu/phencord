//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE and ELF64 RELA) tests for the
//! channel list locators in `locate_plugins::channel_list`,
//! `locate_plugins::channel_list_refresh` and `locate_plugins::channel_page`.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   channel_list::{
      ChannelListAnchors,
      populate_channel_list,
   },
   wave3::Wave3HookSigs,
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

const SELECTORS: &str = "crates/channels/src/sidebar_selectors.rs";
const SELECTORS_WIN: &str = "crates/channels/src\\sidebar_selectors.rs";
const MEMO: &str = "crates/state-core/src/guild_memo.rs";
const LIB: &str = "libdiscord/crates/channels/src/lib.rs";
const LIST_HUB: &str = "libdiscord/crates/api/src/list_hub.rs";
const GAME_ART: &str = "libdiscord/crates/client/src/ops/game_art.rs";
const WORKSPACE: &str = "discord-desktop-workspace/src/nav/workspace_new.rs";
/// What the permission answer reads of a channel.
const GUILD: Op = Op::Read(8, 0x00);
const ID: Op = Op::Read(8, 0x58);
const FLAGS: Op = Op::Read(1, 0x89);
const KIND: Op = Op::Read(2, 0xBC);
/// A kind of change next to the tag of one that carries no data.
const CHANGE_WITHOUT_DATA: [u64; 2] = [0x4C, 1 << 63 | 1];

#[derive(Clone, Copy, PartialEq)]
enum Op {
   Call(&'static str),
   /// A call through a pointer slot, as Linux builds do between crates.
   GotCall(&'static str),
   TailJump(&'static str),
   /// Use of a `core::panic::Location` of this source file.
   Loc(&'static str),
   Imm(u32),
   /// A field of so many bytes off the second argument.
   Read(u8, u32),
   /// The same off anything else.
   ReadOther(u8, u32),
   /// Keeps the third argument and hands the second one on as the first.
   UpdateArgs,
   /// Keeps the first (0) or the second (1) argument in another register.
   Keep(u8),
   /// Reads what the third argument points to.
   FollowThird,
   /// The end of a slice of ids given by the last two arguments.
   SliceEnd,
   /// The tag of [`CHANGE_WITHOUT_DATA`] in a register.
   NoDataTag,
   /// Both words of it loaded at once, as macOS builds do.
   LoadNoData,
   Pad(usize),
}

type Prog = Vec<(&'static str, Vec<Op>)>;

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

fn words(ws: &[u32]) -> Vec<u8> {
   ws.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn rel32(pc: u64, len: u64, target: u64) -> [u8; 4] {
   ((target as i64 - (pc + len) as i64) as i32).to_le_bytes()
}

fn encode(format: BinaryFormat, arch: Arch, op: Op, pc: u64, target: u64) -> Vec<u8> {
   let branch = |op: u32| op | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF);
   let adrp = |reg: u32| {
      let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
      0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5) | reg
   };
   let page_offset = (target & 0xFFF) as u32;
   match (arch, op) {
      (Arch::Arm64, Op::Call(_) | Op::GotCall(_)) => words(&[branch(0x9400_0000)]),
      (Arch::Arm64, Op::TailJump(_)) => words(&[branch(0x1400_0000)]),
      (Arch::Arm64, Op::Loc(_)) => {
         words(&[adrp(9), 0x9100_0000 | (page_offset << 10) | (9 << 5) | 9])
      },
      // movz w8, #lo; movk w8, #hi, lsl #16
      (Arch::Arm64, Op::Imm(v)) => {
         words(&[
            0x5280_0008 | ((v & 0xFFFF) << 5),
            0x72A0_0008 | ((v >> 16) << 5),
         ])
      },
      // ldr(b|h) (w|x)19, [x1 | x21, #off]
      (Arch::Arm64, Op::Read(width, off) | Op::ReadOther(width, off)) => {
         let base = if matches!(op, Op::Read(..)) { 1 } else { 21 };
         let scale = width.trailing_zeros();
         words(&[0x3940_0013 | (scale << 30) | ((off >> scale) << 10) | (base << 5)])
      },
      // mov x20, x2; mov x0, x1
      (Arch::Arm64, Op::UpdateArgs) => words(&[0xAA02_03F4, 0xAA01_03E0]),
      // mov x19, x0 | mov x20, x1
      (Arch::Arm64, Op::Keep(n)) => words(&[0xAA00_03F3 | (u32::from(n) << 16) | u32::from(n)]),
      // ldr x21, [x2]
      (Arch::Arm64, Op::FollowThird) => words(&[0xF940_0055]),
      // add x1, x1, x2, lsl #3
      (Arch::Arm64, Op::SliceEnd) => words(&[0x8B02_0C21]),
      // mov x8, #0x8000000000000001
      (Arch::Arm64, Op::NoDataTag) => words(&[0xB241_07E8]),
      // adrp x8, page; ldr q0, [x8, #off]
      (Arch::Arm64, Op::LoadNoData) => words(&[adrp(8), 0x3DC0_0100 | ((page_offset / 16) << 10)]),
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::GotCall(_)) => [&[0xFF, 0x15][..], &rel32(pc, 6, target)].concat(),
      (Arch::X64, Op::TailJump(_)) => [&[0xE9][..], &rel32(pc, 5, target)].concat(),
      (Arch::X64, Op::Loc(_)) => [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, target)].concat(),
      (Arch::X64, Op::Imm(v)) => [&[0xB8][..], &v.to_le_bytes()].concat(),
      // mov(zx) (e|r)bx, [rdx | rsi | rdi + off]
      (Arch::X64, Op::Read(width, off) | Op::ReadOther(width, off)) => {
         let load: &[u8] = match width {
            1 => &[0x0F, 0xB6],
            2 => &[0x0F, 0xB7],
            4 => &[0x8B],
            _ => &[0x48, 0x8B],
         };
         let base = match op {
            Op::ReadOther(..) => 0x9F,
            _ if format == BinaryFormat::Pe => 0x9A,
            _ => 0x9E,
         };
         [load, &[base], &off.to_le_bytes()].concat()
      },
      // mov ebx, r8d; mov rcx, rdx | mov ebp, edx; mov rdi, rsi
      (Arch::X64, Op::UpdateArgs) if format == BinaryFormat::Pe => {
         vec![0x44, 0x89, 0xC3, 0x48, 0x89, 0xD1]
      },
      (Arch::X64, Op::UpdateArgs) => vec![0x89, 0xD5, 0x48, 0x89, 0xF7],
      // mov rbx, rcx | mov rsi, rdx, then mov r15, rdi | mov rbx, rsi
      (Arch::X64, Op::Keep(n)) if format == BinaryFormat::Pe => {
         vec![0x48, 0x89, [0xCB, 0xD6][usize::from(n)]]
      },
      (Arch::X64, Op::Keep(0)) => vec![0x49, 0x89, 0xFF],
      (Arch::X64, Op::Keep(_)) => vec![0x48, 0x89, 0xF3],
      // mov rdi, [r8] | mov r14, [rdx]
      (Arch::X64, Op::FollowThird) if format == BinaryFormat::Pe => vec![0x49, 0x8B, 0x38],
      (Arch::X64, Op::FollowThird) => vec![0x4C, 0x8B, 0x32],
      // lea r8, [rdx + r8 * 8] | lea rdx, [rsi + rdx * 8]
      (Arch::X64, Op::SliceEnd) if format == BinaryFormat::Pe => vec![0x4E, 0x8D, 0x04, 0xC2],
      (Arch::X64, Op::SliceEnd) => vec![0x48, 0x8D, 0x14, 0xD6],
      // mov rax, 0x8000000000000001
      (Arch::X64, Op::NoDataTag | Op::LoadNoData) => {
         [&[0x48, 0xB8][..], &CHANGE_WITHOUT_DATA[1].to_le_bytes()].concat()
      },
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
   }
}

fn ret(arch: Arch) -> Vec<u8> {
   match arch {
      Arch::Arm64 => words(&[0xD65F_03C0]),
      Arch::X64 => vec![0xC3],
   }
}

/// Lays the program out as an image and runs the locator on it. Pointer slots
/// are used only by the ELF fixture, everywhere else such a call is direct.
fn scan(format: BinaryFormat, arch: Arch, program: &Prog) -> (Wave3HookSigs, Names) {
   let elf = format == BinaryFormat::Elf;
   let fix = |op: Op| {
      match op {
         Op::GotCall(n) if !elf => Op::Call(n),
         other => other,
      }
   };
   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in program {
      starts.push(va);
      let body: usize = ops
         .iter()
         .map(|op| encode(format, arch, fix(*op), va, va).len())
         .sum();
      va += (body + ret(arch).len()) as u64;
   }
   let names = Names(
      program
         .iter()
         .map(|(n, _)| *n)
         .zip(starts.iter().copied())
         .collect(),
   );

   let (mut rodata, mut data, mut relocs) = (Vec::new(), Vec::new(), Vec::new());
   let mut slots: Vec<(Op, u64)> = Vec::new();
   for op in program.iter().flat_map(|(_, ops)| ops).map(|op| fix(*op)) {
      if slots.iter().any(|(k, _)| *k == op) {
         continue;
      }
      if op == Op::LoadNoData {
         rodata.resize(rodata.len().next_multiple_of(16), 0);
         slots.push((op, RODATA_VA + rodata.len() as u64));
         rodata.extend(CHANGE_WITHOUT_DATA.iter().flat_map(|v| v.to_le_bytes()));
         continue;
      }
      let slot = DATA_VA + data.len() as u64;
      let target_va = match op {
         Op::Loc(path) => {
            let at = RODATA_VA + rodata.len() as u64;
            rodata.extend_from_slice(path.as_bytes());
            at
         },
         Op::GotCall(name) => names.at(name).unwrap(),
         _ => continue,
      };
      // A Linux image keeps its pointers in relocations, the bytes are zero.
      data.extend_from_slice(&if elf { 0 } else { target_va }.to_le_bytes());
      if elf {
         relocs.push(RelativeReloc {
            va: slot,
            target_va,
         });
      }
      if let Op::Loc(path) = op {
         data.extend_from_slice(&(path.len() as u64).to_le_bytes());
         data.extend_from_slice(&401u32.to_le_bytes());
         data.extend_from_slice(&63u32.to_le_bytes());
      }
      slots.push((op, slot));
   }

   let mut text = Vec::new();
   for ((_, ops), start) in program.iter().zip(&starts) {
      let mut pc = *start;
      for op in ops.iter().map(|op| fix(*op)) {
         let target = match op {
            Op::Call(n) | Op::TailJump(n) => names.at(n).unwrap(),
            Op::Loc(_) | Op::GotCall(_) | Op::LoadNoData => {
               slots.iter().find(|(k, _)| *k == op).unwrap().1
            },
            _ => pc,
         };
         let bytes = encode(format, arch, op, pc, target);
         pc += bytes.len() as u64;
         text.extend_from_slice(&bytes);
      }
      text.extend_from_slice(&ret(arch));
   }

   let section = |name: &str, va, bytes, executable| {
      Section {
         name: name.to_owned(),
         va,
         bytes,
         executable,
      }
   };
   let img = BinaryImage {
      format,
      arch,
      base_va: 0,
      slide: 0,
      pointer_mode: PointerMode::Direct,
      text: section(".text", TEXT_VA, &text, true),
      rodata: vec![section(".rodata", RODATA_VA, &rodata, false)],
      data: vec![section(".data", DATA_VA, &data, false)],
      function_starts: starts,
      relocs,
      build_id: None,
   };
   let anchors = ChannelListAnchors::collect(&img);
   let mut wanted = HashSet::new();
   anchors.extend_targets(&mut wanted);
   let refs = find_code_refs(&img, &wanted);
   let mut sigs = Wave3HookSigs::default();
   populate_channel_list(&img, &anchors, &refs, &mut sigs);
   (sigs, names)
}

struct Names(Vec<(&'static str, u64)>);

impl Names {
   fn at(&self, name: &str) -> Option<u64> {
      self.0.iter().find(|(n, _)| *n == name).map(|&(_, va)| va)
   }
}

/// The shape of `2.0.102043`, with the functions of the same files that must
/// not be taken for the wanted ones.
fn channel_list(selectors: &'static str) -> Prog {
   vec![
      ("access", vec![
         GUILD,
         FLAGS,
         KIND,
         ID,
         Op::Imm(0x4_000A),
         Op::Imm(0x31_8E40),
         Op::Pad(0x100),
         Op::Call("cache_allowed"),
         Op::Imm(0x1_0400),
      ]),
      // Another function with the answer for private channels inlined.
      ("access_of_other_user", vec![
         GUILD,
         FLAGS,
         KIND,
         ID,
         Op::Imm(0x4_000A),
         Op::Imm(0x31_8E40),
         Op::Pad(0x100),
      ]),
      ("collect", vec![Op::Pad(0x40), Op::GotCall("access")]),
      ("visible", vec![Op::Pad(0x10), Op::Call("collect")]),
      ("listing", vec![
         Op::Call("access_of_other_user"),
         Op::GotCall("visible"),
      ]),
      ("rows", vec![
         Op::Loc(LIB),
         Op::Pad(0x80),
         Op::Call("listing"),
      ]),
      ("model", vec![Op::Pad(0x20), Op::Call("rows")]),
      ("closure", vec![Op::Call("model")]),
      ("compute", vec![Op::Pad(0x10), Op::Call("closure")]),
      ("cache_allowed", vec![Op::Pad(0x10)]),
      // The cache looks into its entries with another function of `lib.rs`.
      ("entry_check", vec![Op::Loc(LIB), Op::Pad(0x20)]),
      ("cache", vec![
         Op::Loc(selectors),
         Op::Loc(MEMO),
         Op::Call("entry_check"),
         Op::Call("compute"),
      ]),
      ("memo", vec![
         Op::GotCall("cache_allowed"),
         Op::GotCall("cache"),
         Op::Call("compute"),
      ]),
      // Same files, other jobs.
      ("view_model", vec![
         Op::Loc(selectors),
         Op::Pad(0x20),
         Op::Call("memo"),
      ]),
      ("unread_cache", vec![Op::Loc(MEMO), Op::Pad(0x20)]),
      ("browse_rows", vec![Op::Loc(LIB), Op::Call("listing")]),
      // From the cached rows up to the worker with the lists on screen.
      ("view_closure", vec![Op::TailJump("view_model")]),
      ("list_build", vec![Op::Pad(0x10), Op::Call("view_closure")]),
      ("list_rebuild", vec![Op::Call("list_build")]),
      ("list_update_view", vec![
         Op::Pad(0x20),
         Op::GotCall("list_rebuild"),
      ]),
      ("list_update", vec![
         Op::UpdateArgs,
         Op::GotCall("cache_allowed"),
         Op::Loc(LIST_HUB),
         Op::GotCall("list_update_view"),
      ]),
      ("list_register", vec![
         Op::UpdateArgs,
         Op::Loc(LIST_HUB),
         Op::Pad(0x500),
         Op::Call("list_build"),
      ]),
      ("list_select", vec![Op::Call("list_update_view")]),
      ("list_select_channel", vec![
         Op::Loc(LIST_HUB),
         Op::Call("list_select"),
      ]),
      ("members_update", vec![
         Op::UpdateArgs,
         Op::GotCall("cache_allowed"),
         Op::Loc(LIST_HUB),
      ]),
      ("send_change", vec![Op::Pad(0x20)]),
      ("announce_games", vec![
         Op::SliceEnd,
         Op::LoadNoData,
         Op::Call("send_change"),
      ]),
      // Takes ids as well, but says nothing about them.
      ("want_games", vec![Op::SliceEnd, Op::Call("send_change")]),
      ("reset_games", vec![Op::NoDataTag, Op::Call("send_change")]),
      ("leaves_channel", vec![
         Op::Keep(0),
         Op::Keep(1),
         Op::FollowThird,
         Op::GotCall("cache_allowed"),
         Op::Loc(WORKSPACE),
         KIND,
         Op::Imm(13),
         Op::Imm(2),
         Op::Pad(0x100),
      ]),
      // Also about the open channel, but not about leaving it.
      ("page_title", vec![
         Op::Keep(0),
         Op::Keep(1),
         Op::FollowThird,
         Op::Loc(WORKSPACE),
         KIND,
         Op::Imm(19),
         Op::Imm(2),
         Op::Pad(0x100),
      ]),
      ("game_art_a", GAME_ART_BODY.to_vec()),
      ("game_art_b", GAME_ART_BODY.to_vec()),
      ("game_art_c", GAME_ART_BODY.to_vec()),
   ]
}

const GAME_ART_BODY: [Op; 4] = [
   Op::Loc(GAME_ART),
   Op::Call("want_games"),
   Op::GotCall("announce_games"),
   Op::Call("reset_games"),
];

fn body<'a>(program: &'a mut Prog, name: &str) -> &'a mut Vec<Op> {
   &mut program.iter_mut().find(|(n, _)| *n == name).unwrap().1
}

fn assert_nothing_found(program: &Prog, what: &str) {
   for (format, arch) in targets() {
      let (sigs, _) = scan(format, arch, program);
      assert_eq!(
         sigs,
         Wave3HookSigs::default(),
         "{what} on {format:?}/{arch:?}"
      );
   }
}

#[test]
fn finds_the_channel_list_in_every_image_format() {
   for (format, arch) in targets() {
      for selectors in [SELECTORS, SELECTORS_WIN] {
         let (sigs, names) = scan(format, arch, &channel_list(selectors));
         let ctx = format!("{format:?}/{arch:?} {selectors}");
         assert_eq!(sigs.channel_list_memo_rva, names.at("memo"), "{ctx}");
         assert_eq!(sigs.channel_list_rows_rva, names.at("rows"), "{ctx}");
         assert_eq!(sigs.channel_access_rva, names.at("access"), "{ctx}");
         assert_eq!(
            sigs.channel_list_update_rva,
            names.at("list_update"),
            "{ctx}"
         );
         assert_eq!(sigs.announce_games_rva, names.at("announce_games"), "{ctx}");
         assert_eq!(sigs.leaves_channel_rva, names.at("leaves_channel"), "{ctx}");
         assert_eq!(sigs.resolved_count(), 6, "{ctx}");
      }
   }
}

#[test]
fn follows_small_jumps_between_the_functions() {
   let mut program = channel_list(SELECTORS);
   program.push(("cache_jump", vec![Op::TailJump("cache")]));
   program.push(("rows_jump", vec![Op::TailJump("rows")]));
   *body(&mut program, "memo") = vec![Op::Call("cache_jump"), Op::Call("compute")];
   *body(&mut program, "model") = vec![Op::Pad(0x20), Op::Call("rows_jump")];
   for (format, arch) in targets() {
      let (sigs, names) = scan(format, arch, &program);
      assert_eq!(sigs.channel_list_memo_rva, names.at("memo"));
      assert_eq!(sigs.channel_list_rows_rva, names.at("rows"));
      assert_eq!(sigs.channel_access_rva, names.at("access"));
   }
}

#[test]
fn takes_nothing_when_the_cache_is_not_certain() {
   let mut program = channel_list(SELECTORS);
   program.push(("second_cache", vec![Op::Loc(SELECTORS), Op::Loc(MEMO)]));
   assert_nothing_found(&program, "two caches");

   let mut program = channel_list(SELECTORS);
   program.push(("second_reader", vec![Op::Pad(0x10), Op::Call("cache")]));
   assert_nothing_found(&program, "two readers of the cache");

   let mut program = channel_list(SELECTORS);
   body(&mut program, "memo").push(Op::Pad(0x180));
   assert_nothing_found(&program, "a reader that is no small wrapper");
}

#[test]
fn takes_nothing_when_the_wrapper_is_part_of_its_caller() {
   let mut program = channel_list(SELECTORS);
   let wrapper = body(&mut program, "memo").clone();
   program.retain(|(name, _)| *name != "memo");
   let caller = body(&mut program, "view_model");
   caller.retain(|op| *op != Op::Call("memo"));
   caller.extend(wrapper);
   // As small as it was without the wrapper.
   caller.push(Op::Pad(0x1A0));
   assert_nothing_found(&program, "a caller with the wrapper inside");
}

#[test]
fn passes_over_a_function_with_the_permission_answer_inside() {
   let mut program = channel_list(SELECTORS);
   let near = body(&mut program, "access_of_other_user");
   for op in near.iter_mut() {
      if let Op::Read(width, off) = *op {
         *op = Op::ReadOther(width, off);
      }
   }
   near.push(Op::Imm(0x1_0400));
   for (format, arch) in targets() {
      let (sigs, names) = scan(format, arch, &program);
      assert_eq!(
         sigs.channel_access_rva,
         names.at("access"),
         "{format:?}/{arch:?}"
      );
   }
}

#[test]
fn takes_nothing_when_the_row_builder_is_not_certain() {
   let mut program = channel_list(SELECTORS);
   body(&mut program, "model").push(Op::Call("browse_rows"));
   assert_nothing_found(&program, "two row builders next to each other");

   let mut program = channel_list(SELECTORS);
   body(&mut program, "rows").retain(|op| *op != Op::Loc(LIB));
   assert_nothing_found(&program, "no row builder");
}

#[test]
fn takes_nothing_when_the_permission_answer_is_not_certain() {
   for missing in [0x4_000A, 0x31_8E40, 0x1_0400] {
      let mut program = channel_list(SELECTORS);
      body(&mut program, "access").retain(|op| *op != Op::Imm(missing));
      assert_nothing_found(&program, "a permission answer without its constants");
   }

   for field in [GUILD, ID, FLAGS, KIND] {
      let Op::Read(width, off) = field else {
         unreachable!()
      };
      let mut late = channel_list(SELECTORS);
      body(&mut late, "access").retain(|op| *op != field);
      body(&mut late, "access").push(field);
      assert_nothing_found(&late, "a field read after another function was asked");

      for elsewhere in [Op::Read(width, off + 8), Op::ReadOther(width, off)] {
         let mut program = channel_list(SELECTORS);
         for op in body(&mut program, "access") {
            if *op == field {
               *op = elsewhere;
            }
         }
         assert_nothing_found(&program, "a channel record laid out differently");
      }
   }

   let mut program = channel_list(SELECTORS);
   body(&mut program, "access").push(Op::Pad(0x800));
   assert_nothing_found(&program, "a long function that contains the answer");
   let mut program = channel_list(SELECTORS);
   body(&mut program, "access").retain(|op| *op != Op::Pad(0x100));
   assert_nothing_found(&program, "a function too short for the answer");

   let mut program = channel_list(SELECTORS);
   let twin = body(&mut program, "access").clone();
   program.push(("access_twin", twin));
   body(&mut program, "collect").push(Op::Call("access_twin"));
   assert_nothing_found(&program, "two permission answers");
}

/// Everything is found in `program` except for `missing`.
fn assert_only_missing(program: &Prog, missing: &str, what: &str) {
   for (format, arch) in targets() {
      let (sigs, _) = scan(format, arch, program);
      let not_found: Vec<&str> = [
         ("memo", sigs.channel_list_memo_rva),
         ("rows", sigs.channel_list_rows_rva),
         ("access", sigs.channel_access_rva),
         ("list_update", sigs.channel_list_update_rva),
         ("announce_games", sigs.announce_games_rva),
         ("leaves_channel", sigs.leaves_channel_rva),
      ]
      .into_iter()
      .filter_map(|(name, rva)| rva.is_none().then_some(name))
      .collect();
      assert_eq!(not_found, [missing], "{what} on {format:?}/{arch:?}");
   }
}

#[test]
fn list_update_is_taken_only_when_it_is_certain() {
   let assert_missing = |program: &Prog, what| assert_only_missing(program, "list_update", what);

   let mut program = channel_list(SELECTORS);
   body(&mut program, "list_update").retain(|op| *op != Op::UpdateArgs);
   assert_missing(&program, "an update with other arguments");

   let mut program = channel_list(SELECTORS);
   body(&mut program, "list_update").push(Op::Pad(0x200));
   assert_missing(&program, "an update that is no small function");

   let mut program = channel_list(SELECTORS);
   body(&mut program, "list_update").retain(|op| *op != Op::Loc(LIST_HUB));
   assert_missing(&program, "an update from another file");

   let mut program = channel_list(SELECTORS);
   let twin = body(&mut program, "list_update").clone();
   program.push(("list_update_twin", twin));
   assert_missing(&program, "two updates of this list");

   let mut program = channel_list(SELECTORS);
   *body(&mut program, "list_update_view") = vec![Op::Pad(0x20)];
   assert_missing(&program, "updates of other lists only");
}

#[test]
fn announcement_is_taken_only_when_it_is_certain() {
   let assert_missing = |program: &Prog, what| assert_only_missing(program, "announce_games", what);

   for gone in [Op::SliceEnd, Op::LoadNoData] {
      let mut program = channel_list(SELECTORS);
      body(&mut program, "announce_games").retain(|op| *op != gone);
      assert_missing(&program, "an announcement of another shape");
   }

   let mut program = channel_list(SELECTORS);
   body(&mut program, "announce_games").push(Op::Pad(0x100));
   assert_missing(&program, "an announcement that is no small function");

   let mut program = channel_list(SELECTORS);
   body(&mut program, "game_art_c").retain(|op| *op != Op::GotCall("announce_games"));
   assert_missing(&program, "too few functions announce games");

   let mut program = channel_list(SELECTORS);
   for op in body(&mut program, "want_games") {
      if *op == Op::SliceEnd {
         *op = Op::NoDataTag;
      }
   }
   body(&mut program, "want_games").push(Op::SliceEnd);
   assert_missing(&program, "two announcements");
}

#[test]
fn announcement_may_make_its_tag_in_a_register() {
   let mut program = channel_list(SELECTORS);
   for op in body(&mut program, "announce_games") {
      if *op == Op::LoadNoData {
         *op = Op::NoDataTag;
      }
   }
   for (format, arch) in targets() {
      let (sigs, names) = scan(format, arch, &program);
      assert_eq!(sigs.announce_games_rva, names.at("announce_games"));
   }
}

#[test]
fn leaving_a_channel_is_taken_only_when_it_is_certain() {
   let assert_missing = |program: &Prog, what| assert_only_missing(program, "leaves_channel", what);

   for gone in [
      Op::Keep(0),
      Op::Keep(1),
      Op::FollowThird,
      Op::Loc(WORKSPACE),
      KIND,
      Op::Imm(13),
      Op::Imm(2),
      Op::Pad(0x100),
   ] {
      let mut program = channel_list(SELECTORS);
      body(&mut program, "leaves_channel").retain(|op| *op != gone);
      assert_missing(&program, "a question of another shape");
   }

   let mut program = channel_list(SELECTORS);
   body(&mut program, "leaves_channel").rotate_left(3);
   assert_missing(&program, "arguments that are no arguments");

   let mut program = channel_list(SELECTORS);
   body(&mut program, "leaves_channel").push(Op::Pad(0x400));
   assert_missing(&program, "a long function that asks this as well");

   let mut program = channel_list(SELECTORS);
   let twin = body(&mut program, "leaves_channel").clone();
   program.push(("leaves_channel_twin", twin));
   assert_missing(&program, "two such questions");
}
