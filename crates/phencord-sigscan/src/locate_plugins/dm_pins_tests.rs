//! Synthetic Windows `x86_64` tests for `locate_plugins::dm_pins`.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   dm_pins::{
      DmPinAnchors,
      populate_dm_pins,
   },
   wave3::Wave3HookSigs,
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
const DATA_VA: u64 = 0x30_0000;

const MODEL: &str = "discord_desktop_shared::selectors::Model<libdiscord::selector_router::Of<libdiscord_channels::selectors::DmListOrder>>";
const DM_MENU: &str = "desktop/discord-desktop-profile-view/src\\dm_user_menu.rs";
const GROUP_MENU: &str = "desktop/discord-desktop-friends/src\\nav\\menus\\group_dm.rs";
const OTHER_GROUP: &str = "desktop/discord-desktop-friends/src\\nav\\group_dm.rs";

#[derive(Clone, Debug, PartialEq)]
enum Op {
   Bytes(&'static [u8]),
   Call(&'static str),
   /// `lea r8, [rip + text]`
   Text(&'static str),
   /// `lea r8, [rip + location]`
   Loc(&'static str),
   Pad(usize),
}
use Op::*;

type Prog = Vec<(&'static str, Vec<Op>)>;

const RET: Op = Bytes(&[0xC3]);
/// `mov rax, [rsi + 0x268]`
const READ_MODEL: Op = Bytes(&[0x48, 0x8B, 0x86, 0x68, 0x02, 0, 0]);
/// `mov rcx, [rax + 0x10]`
const READ_LIST: Op = Bytes(&[0x48, 0x8B, 0x48, 0x10]);
/// `mov rax, [rcx + 0x18]`
const READ_PTR: Op = Bytes(&[0x48, 0x8B, 0x41, 0x18]);
/// `mov rdx, [rcx + 0x20]`
const READ_LEN: Op = Bytes(&[0x48, 0x8B, 0x51, 0x20]);
/// `mov rbx, [r8]`
const KEEP_USER: Op = Bytes(&[0x49, 0x8B, 0x18]);
/// `mov rdi, [r8 + 8]`
const KEEP_CHANNEL: Op = Bytes(&[0x49, 0x8B, 0x78, 0x08]);
/// `mov rdx, rdi`
const PASS_CHANNEL: Op = Bytes(&[0x48, 0x89, 0xFA]);
/// `mov rdx, rbx`
const PASS_USER: Op = Bytes(&[0x48, 0x89, 0xDA]);
const NOP: Op = Bytes(&[0x90]);
/// `mov byte ptr [rbp + 0x110], 3`
const STORE_TAG: Op = Bytes(&[0xC6, 0x85, 0x10, 0x01, 0, 0, 0x03]);
/// `mov byte ptr [rbp + 0x111], al`
const STORE_ANSWER: Op = Bytes(&[0x88, 0x85, 0x11, 0x01, 0, 0]);
/// `mov r13, rcx; mov rdi, rdx; mov rbx, r8`
const KEEP_ARGS: Op = Bytes(&[0x49, 0x89, 0xCD, 0x48, 0x89, 0xD7, 0x4C, 0x89, 0xC3]);
/// `mov r8, rdi`
const PASS_CHANNEL_THIRD: Op = Bytes(&[0x49, 0x89, 0xF8]);
/// `shr eax, 11; and eax, 1`
const PINNED_BIT: Op = Bytes(&[0xC1, 0xE8, 0x0B, 0x83, 0xE0, 0x01]);
/// `mov r11, gs:[10h]`
const STACK_LIMIT: Op = Bytes(&[0x65, 0x4C, 0x8B, 0x1C, 0x25, 0x10, 0, 0, 0]);

fn program() -> Prog {
   vec![
      ("flags", vec![Pad(0x80), RET]),
      ("is_pinned", vec![Call("flags"), PINNED_BIT, RET]),
      ("is_muted", vec![Call("flags"), RET]),
      ("probe", vec![STACK_LIMIT, RET]),
      ("list_ids", vec![
         Call("flags"),
         READ_MODEL,
         READ_LIST,
         READ_PTR,
         READ_LEN,
         RET,
         Text(MODEL),
         Call("flags"),
      ]),
      ("update_model", vec![
         Text(MODEL),
         READ_MODEL,
         READ_LIST,
         RET,
      ]),
      ("rows", vec![
         KEEP_USER,
         KEEP_CHANNEL,
         Loc(DM_MENU),
         Call("flags"),
         PASS_USER,
         Call("is_muted"),
         PASS_CHANNEL,
         Call("is_pinned"),
         NOP,
         STORE_TAG,
         STORE_ANSWER,
         RET,
      ]),
      ("pin_item", vec![Call("is_pinned"), RET]),
      ("group_menu", vec![
         Call("probe"),
         KEEP_ARGS,
         Loc(GROUP_MENU),
         Call("flags"),
         PASS_CHANNEL_THIRD,
         Call("pin_item"),
         RET,
      ]),
      ("create_group", vec![Loc(OTHER_GROUP), RET]),
      // Names the file of the group's menu as well.
      ("leave_group", vec![
         KEEP_ARGS,
         Loc(GROUP_MENU),
         PASS_CHANNEL_THIRD,
         Call("is_muted"),
         RET,
      ]),
   ]
}

fn body<'a>(program: &'a mut Prog, name: &str) -> &'a mut Vec<Op> {
   &mut program.iter_mut().find(|(n, _)| *n == name).unwrap().1
}

fn len(op: &Op) -> usize {
   match op {
      Bytes(bytes) => bytes.len(),
      Call(_) => 5,
      Text(_) | Loc(_) => 7,
      Pad(n) => *n,
   }
}

fn scan_as(format: BinaryFormat, program: &Prog) -> (Wave3HookSigs, Vec<(&'static str, u64)>) {
   let mut names = Vec::new();
   let mut va = TEXT_VA;
   for (name, ops) in program {
      names.push((*name, va));
      va += ops.iter().map(len).sum::<usize>() as u64;
   }
   let (mut rodata, mut data, mut text) = (Vec::new(), Vec::new(), Vec::new());
   for op in program.iter().flat_map(|(_, ops)| ops) {
      let pc = TEXT_VA + text.len() as u64;
      let mut relative = |opcode: &[u8], target: u64| {
         let next = pc + opcode.len() as u64 + 4;
         text.extend_from_slice(opcode);
         text.extend_from_slice(&((target as i64 - next as i64) as i32).to_le_bytes());
      };
      match op {
         Bytes(bytes) => text.extend_from_slice(bytes),
         Pad(n) => text.resize(text.len() + n, 0x90),
         Call(name) => {
            let target = names.iter().find(|(n, _)| n == name).unwrap().1;
            relative(&[0xE8], target);
         },
         Text(literal) => {
            relative(&[0x4C, 0x8D, 0x05], RODATA_VA + rodata.len() as u64);
            rodata.extend_from_slice(literal.as_bytes());
         },
         Loc(path) => {
            relative(&[0x4C, 0x8D, 0x05], DATA_VA + data.len() as u64);
            data.extend_from_slice(&(RODATA_VA + rodata.len() as u64).to_le_bytes());
            data.extend_from_slice(&(path.len() as u64).to_le_bytes());
            data.extend_from_slice(&200u32.to_le_bytes());
            data.extend_from_slice(&9u32.to_le_bytes());
            rodata.extend_from_slice(path.as_bytes());
         },
      }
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
      arch: Arch::X64,
      base_va: 0,
      slide: 0,
      pointer_mode: PointerMode::Direct,
      text: section(".text", TEXT_VA, &text, true),
      rodata: vec![section(".rodata", RODATA_VA, &rodata, false)],
      data: vec![section(".data", DATA_VA, &data, false)],
      function_starts: names.iter().map(|&(_, va)| va).collect(),
      relocs: Vec::new(),
      build_id: None,
   };
   let anchors = DmPinAnchors::collect(&img);
   let mut wanted = HashSet::new();
   anchors.extend_targets(&mut wanted);
   let refs = find_code_refs(&img, &wanted);
   let mut sigs = Wave3HookSigs::default();
   populate_dm_pins(&img, &anchors, &refs, &mut sigs);
   (sigs, names)
}

/// The names of what is found, and the tag of the row for "Pin".
fn found(program: &Prog) -> (Vec<&'static str>, Option<usize>) {
   let (sigs, names) = scan_as(BinaryFormat::Pe, program);
   let found = [
      sigs.dm_list_ids_rva,
      sigs.dm_menu_rows_rva,
      sigs.group_dm_menu_rva,
   ];
   let found = found.into_iter().flatten().map(|rva| {
      let name = names.iter().find(|&&(_, va)| va == rva);
      name.unwrap().0
   });
   (found.collect(), sigs.dm_menu_pin_tag)
}

const LIST: &str = "list_ids";
const ROWS: &str = "rows";
const GROUP: &str = "group_menu";

#[test]
fn everything_is_found_in_a_windows_build() {
   assert_eq!(found(&program()), (vec![LIST, ROWS, GROUP], Some(3)));
}

#[test]
fn other_systems_are_left_alone() {
   let (sigs, _) = scan_as(BinaryFormat::Elf, &program());
   assert_eq!(sigs.resolved_count(), 0);
}

#[test]
fn the_list_is_taken_only_when_it_is_certain() {
   for gone in [Text(MODEL), READ_MODEL, READ_LIST, READ_PTR, READ_LEN] {
      let mut program = program();
      body(&mut program, LIST).retain(|op| *op != gone);
      assert_eq!(found(&program).0, [ROWS, GROUP], "without {gone:?}");
   }
   let mut long = program();
   body(&mut long, LIST).push(Pad(0x200));
   assert_eq!(found(&long).0, [ROWS, GROUP]);

   let mut two = program();
   let twin = body(&mut two, LIST).clone();
   two.push(("list_twin", twin));
   assert_eq!(found(&two).0, [ROWS, GROUP]);
}

#[test]
fn the_rows_are_taken_only_when_they_are_certain() {
   for gone in [
      Loc(DM_MENU),
      KEEP_CHANNEL,
      PASS_CHANNEL,
      Call("is_pinned"),
      STORE_TAG,
      STORE_ANSWER,
   ] {
      let mut program = program();
      body(&mut program, ROWS).retain(|op| *op != gone);
      assert_eq!(found(&program), (vec![LIST], None), "without {gone:?}");
   }
   let mut no_bit = program();
   body(&mut no_bit, "is_pinned").retain(|op| *op != PINNED_BIT);
   assert_eq!(found(&no_bit), (vec![LIST], None));

   let mut twice = program();
   let rows = body(&mut twice, ROWS);
   let again = rows[6..11].to_vec();
   rows.splice(11..11, again);
   assert_eq!(found(&twice), (vec![LIST], None), "two rows for a pin");

   let mut two = program();
   let twin = body(&mut two, ROWS).clone();
   two.push(("rows_twin", twin));
   assert_eq!(found(&two), (vec![LIST], None));
}

#[test]
fn the_group_menu_is_taken_only_when_it_is_certain() {
   for gone in [
      Loc(GROUP_MENU),
      KEEP_ARGS,
      PASS_CHANNEL_THIRD,
      Call("pin_item"),
   ] {
      let mut program = program();
      body(&mut program, GROUP).retain(|op| *op != gone);
      assert_eq!(found(&program).0, [LIST, ROWS], "without {gone:?}");
   }
   let mut two = program();
   let twin = body(&mut two, GROUP).clone();
   two.push(("group_twin", twin));
   assert_eq!(found(&two).0, [LIST, ROWS]);
}
