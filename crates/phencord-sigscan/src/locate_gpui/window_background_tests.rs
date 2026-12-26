//! Small made-up macOS and Windows images for the window background locator.

use super::*;
use crate::{
   image::{
      PointerMode,
      Section,
   },
   locate::find_code_refs,
};

const BASE: u64 = 0x1_0000_0000;
const TEXT_VA: u64 = BASE + 0x1000;
const RODATA_VA: u64 = BASE + 0x10_0000;
const DATA_VA: u64 = BASE + 0x20_0000;

const OPAQUE: &str = "setOpaque:\0";
const COLOR: &str = "setBackgroundColor:\0";

/// A word of the data.
#[derive(Clone, Copy)]
enum Word {
   Plain(u64),
   Ptr(u64),
}
use Word::{
   Plain,
   Ptr,
};

struct Build {
   format:       BinaryFormat,
   arch:         Arch,
   pointer_mode: PointerMode,
   text:         Vec<u8>,
   starts:       Vec<u64>,
   rodata:       Vec<u8>,
   data:         Vec<u8>,
}

impl Build {
   fn new(format: BinaryFormat, arch: Arch) -> Self {
      Self {
         format,
         arch,
         pointer_mode: PointerMode::Direct,
         text: Vec::new(),
         starts: Vec::new(),
         rodata: b"\0".to_vec(),
         // A table does not start with the section.
         data: vec![0xFF; 8],
      }
   }

   fn mac() -> Self {
      Self::new(BinaryFormat::MachO, Arch::Arm64)
   }

   fn text_end(&self) -> u64 {
      TEXT_VA + self.text.len() as u64
   }

   fn name(&mut self, name: &str) -> u64 {
      let va = RODATA_VA + self.rodata.len() as u64;
      self.rodata.extend_from_slice(name.as_bytes());
      va
   }

   fn words(&mut self, words: &[Word]) -> u64 {
      let va = DATA_VA + self.data.len() as u64;
      for word in words {
         let raw = match (*word, self.pointer_mode) {
            (Plain(value), _) => value,
            (Ptr(target), PointerMode::Direct) => target,
            // On disk a pointer also says how far the next one is.
            (Ptr(target), PointerMode::MachOChained { text_base, .. }) => {
               (target - text_base) | 2 << 51
            },
         };
         self.data.extend_from_slice(&raw.to_le_bytes());
      }
      va
   }

   /// A method table of a type of 0x18 bytes. Returns its address.
   fn table(&mut self, methods: &[Word]) -> u64 {
      let drop_glue = self.func(&[0; 4]);
      let va = self.words(&[Ptr(drop_glue), Plain(0x18), Plain(8)]);
      self.words(methods);
      // Something else follows right behind.
      self.words(&[Plain(5)]);
      va
   }

   fn func(&mut self, code: &[u8]) -> u64 {
      let start = self.text_end();
      self.starts.push(start);
      self.text.extend_from_slice(code);
      start
   }

   /// A function that uses `names` and returns.
   fn arm64(&mut self, names: &[u64]) -> u64 {
      let start = self.func(&[]);
      for &name in names {
         let pages = ((name >> 12) as i64 - (self.text_end() >> 12) as i64) as u32;
         let adrp = 0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5);
         let add = 0x9100_0000 | (((name & 0xFFF) as u32) << 10);
         self.text.extend_from_slice(&adrp.to_le_bytes());
         self.text.extend_from_slice(&add.to_le_bytes());
      }
      self.text.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());
      start
   }

   fn image(&self) -> BinaryImage<'_> {
      let section = |name: &str, va, bytes, executable| {
         Section {
            name: name.to_owned(),
            va,
            bytes,
            executable,
         }
      };
      BinaryImage {
         format:          self.format,
         arch:            self.arch,
         base_va:         BASE,
         slide:           0,
         text:            section("text", TEXT_VA, self.text.as_slice(), true),
         rodata:          vec![section("rodata", RODATA_VA, self.rodata.as_slice(), false)],
         data:            vec![section("data", DATA_VA, self.data.as_slice(), false)],
         function_starts: self.starts.clone(),
         pointer_mode:    self.pointer_mode,
         relocs:          Vec::new(),
         build_id:        None,
      }
   }

   fn locate(&self) -> WindowBackgroundSigs {
      let img = self.image();
      let anchors = WindowBackgroundAnchors::collect(&img);
      let mut targets = HashSet::new();
      anchors.extend_targets(&mut targets);
      anchors.locate(&img, &find_code_refs(&img, &targets))
   }
}

fn found(table: u64, func: u64) -> WindowBackgroundSigs {
   WindowBackgroundSigs {
      window_vtable_rva: Some(table - BASE),
      set_background_rva: Some(func - BASE),
      ..NOTHING
   }
}

const NOTHING: WindowBackgroundSigs = WindowBackgroundSigs {
   window_vtable_rva:   None,
   set_background_rva:  None,
   hwnd_off:            None,
   hide_base_layer_rva: None,
};

#[test]
fn macos_method_uses_both_selectors_and_stands_in_a_table() {
   // Pointers as the running process has them and as the file has them.
   for pointer_mode in [PointerMode::Direct, PointerMode::MachOChained {
      format:    6,
      text_base: BASE,
   }] {
      let mut b = Build::mac();
      b.pointer_mode = pointer_mode;
      let longer = [
         b.name("setOpaque:forLayer:\0"),
         b.name("setBackgroundColor:forSegment:\0"),
      ];
      let (opaque, color) = (b.name(OPAQUE), b.name(COLOR));
      let of_longer_names = b.arm64(&longer);
      let only_opaque = b.arm64(&[opaque]);
      let only_color = b.arm64(&[color]);
      // This one stands in no table.
      b.arm64(&[opaque, color]);
      let method = b.arm64(&[color, opaque]);
      let other = b.arm64(&[]);
      b.table(&[Ptr(only_opaque), Ptr(only_color), Ptr(of_longer_names)]);
      let supertrait = b.table(&[Ptr(other)]);
      let table = b.table(&[
         Ptr(other),
         Ptr(supertrait),
         Plain(0),
         Ptr(other),
         Ptr(method),
         Ptr(other),
      ]);
      assert_eq!(b.locate(), found(table, method));
   }
}

#[test]
fn a_function_outside_of_every_table_is_not_the_method() {
   let mut b = Build::mac();
   let (opaque, color) = (b.name(OPAQUE), b.name(COLOR));
   let func = b.arm64(&[opaque, color]);
   assert_eq!(b.locate(), NOTHING);
   // Neither is one whose address is kept somewhere else.
   b.words(&[Plain(3), Ptr(func), Plain(8)]);
   assert_eq!(b.locate(), NOTHING);
}

#[test]
fn more_than_one_method_or_table_is_refused() {
   let mut b = Build::mac();
   let (opaque, color) = (b.name(OPAQUE), b.name(COLOR));
   let method = b.arm64(&[opaque, color]);
   // The same address twice in one table is still one answer.
   let table = b.table(&[Ptr(method), Ptr(method)]);
   assert_eq!(b.locate(), found(table, method));

   let second_method = b.arm64(&[opaque, color]);
   let tables = b.data.len();
   for candidate in [method, second_method] {
      b.data.truncate(tables);
      b.table(&[Ptr(candidate)]);
      assert_eq!(b.locate(), NOTHING);
   }
}

#[test]
fn a_table_starts_with_drop_glue_size_and_alignment() {
   let mut b = Build::mac();
   let code = b.arm64(&[]);
   let elsewhere = b.words(&[Plain(0)]);
   let header = [Ptr(code), Plain(0x18), Plain(8)];
   let with = |methods: &[Word]| [header.as_slice(), methods].concat();
   let long = |methods: u64| with(&vec![Ptr(code); methods as usize]);
   let cases: Vec<(&str, Vec<Word>, bool)> = vec![
      ("first method", with(&[]), true),
      ("no drop glue", vec![Plain(0), Plain(0), Plain(1)], true),
      (
         "supertrait table and gap",
         with(&[Ptr(elsewhere), Plain(0), Ptr(code)]),
         true,
      ),
      ("as long as allowed", long(MAX_TABLE_BYTES / 8 - 1), true),
      ("too far from its start", long(MAX_TABLE_BYTES / 8), false),
      (
         "alignment of 3",
         vec![Ptr(code), Plain(0x18), Plain(3)],
         false,
      ),
      (
         "size of 0x14 aligned by 8",
         vec![Ptr(code), Plain(0x14), Plain(8)],
         false,
      ),
      (
         "huge size",
         vec![Ptr(code), Plain(MAX_STRUCT_BYTES), Plain(8)],
         false,
      ),
      // The end of a list of (function, name, length of the name).
      (
         "list of names",
         vec![Ptr(code), Ptr(elsewhere), Plain(8)],
         false,
      ),
      (
         "drop glue is data",
         vec![Ptr(elsewhere), Plain(0x18), Plain(8)],
         false,
      ),
      (
         "drop glue is a number",
         vec![Plain(7), Plain(0x18), Plain(8)],
         false,
      ),
   ];
   for (what, before, is_table) in cases {
      let start = b.words(&before);
      let slot = b.words(&[Ptr(code)]);
      let want = is_table.then_some(start);
      assert_eq!(table_start(&b.image(), slot), want, "{what}");
   }
   // Methods up to the very start of the section.
   b.data.clear();
   b.words(&[Ptr(code); 4]);
   assert_eq!(table_start(&b.image(), DATA_VA + 24), None);
   assert_eq!(table_start(&b.image(), DATA_VA), None);
}

#[test]
fn slots_are_found_in_sections_that_start_unaligned() {
   let mut b = Build::mac();
   let func = b.arm64(&[]);
   b.words(&[Ptr(func), Plain(1), Ptr(func)]);
   let mut img = b.image();
   // Three bytes less in front: the words stay where they are.
   img.data[0].va += 3;
   img.data[0].bytes = &img.data[0].bytes[3..];
   let slots = slots_holding(&img, &BTreeSet::from([func]));
   assert_eq!(slots, vec![(DATA_VA + 8, func), (DATA_VA + 24, func)]);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
mod windows {
   use super::*;

   const ATTRIBUTE: &str = "SetWindowCompositionAttribute\0";
   const NOT_REMOVED: &str = "composition: backdrop not removed";
   const NOT_CLEARED: &str = "composition: the window's DWM accent wasn't cleared";
   /// `mov eax, edx`, `mov rdx, [rcx]`: the argument is copied and its own
   /// register gets the window state.
   const COPY: &[u8] = &[0x89, 0xD0, 0x48, 0x8B, 0x11];
   /// `mov [rdx + 0x1a45], al`
   const STORE_BYTE: &[u8] = &[0x88, 0x82, 0x45, 0x1A, 0x00, 0x00];
   /// `mov rcx, [rdx + 0x1b10]`
   const TAKE_HANDLE: &[u8] = &[0x48, 0x8B, 0x8A, 0x10, 0x1B, 0x00, 0x00];
   const METHOD: &[&[u8]] = &[COPY, STORE_BYTE, TAKE_HANDLE];
   /// `lea r9, [rsp + 0x27]`, `mov [r9], dl`
   const KEEP_FLAG: &[u8] = &[0x4C, 0x8D, 0x4C, 0x24, 0x27, 0x41, 0x88, 0x11];

   /// The functions behind the solid layer.
   struct Layer {
      remove: u64,
      reset:  u64,
      switch: u64,
   }

   impl Build {
      fn win() -> Self {
         Self::new(BinaryFormat::Pe, Arch::X64)
      }

      fn rel32(&mut self, opcode: &[u8], target: u64) {
         self.text.extend_from_slice(opcode);
         let rel = target.wrapping_sub(self.text_end() + 4) as i32;
         self.text.extend_from_slice(&rel.to_le_bytes());
      }

      /// A function that uses a text, the one that looks the attribute setter
      /// up by its name for example.
      fn helper(&mut self, name: u64) -> u64 {
         let start = self.func(&[]);
         self.rel32(&[0x48, 0x8D, 0x0D], name); // lea rcx, [rip + name]
         self.text.push(0xC3);
         start
      }

      /// `code` and then a jump to `helper`.
      fn caller(&mut self, code: &[&[u8]], helper: u64) -> u64 {
         let start = self.func(&code.concat());
         self.rel32(&[0xE9], helper);
         start
      }

      /// `code`, a call of `remove` and then a jump to `reset`.
      fn switch(&mut self, code: &[u8], remove: u64, reset: u64) -> u64 {
         let start = self.func(code);
         self.rel32(&[0xE8], remove);
         self.rel32(&[0xE9], reset);
         start
      }

      fn layer(&mut self) -> Layer {
         let (not_removed, not_cleared) = (self.name(NOT_REMOVED), self.name(NOT_CLEARED));
         let remove = self.helper(not_removed);
         let reset = self.helper(not_cleared);
         let switch = self.switch(KEEP_FLAG, remove, reset);
         Layer {
            remove,
            reset,
            switch,
         }
      }
   }

   fn found_with(table: u64, method: u64, switch: u64) -> WindowBackgroundSigs {
      WindowBackgroundSigs {
         hwnd_off: Some(0x1B10),
         hide_base_layer_rva: Some(switch - BASE),
         ..found(table, method)
      }
   }

   /// An image with the solid layer and a method made of `code`, and what is
   /// found in it when the method is a good one.
   fn with_method(code: &[&[u8]]) -> (Build, Layer, WindowBackgroundSigs) {
      let mut b = Build::win();
      let name = b.name(ATTRIBUTE);
      let helper = b.helper(name);
      let method = b.caller(code, helper);
      let table = b.table(&[Ptr(method)]);
      let layer = b.layer();
      let want = found_with(table, method, layer.switch);
      (b, layer, want)
   }

   #[test]
   fn method_is_the_caller_that_keeps_its_argument_as_a_byte() {
      let mut b = Build::win();
      let longer_name = b.name("SetWindowCompositionAttributeData\0");
      let name = b.name(ATTRIBUTE);
      let own_name = b.name(ATTRIBUTE);
      let of_longer_name = b.helper(longer_name);
      let other_method = b.caller(METHOD, of_longer_name);
      // Another library has the same helper, called by something that keeps
      // four bytes.
      let foreign = b.helper(name);
      let foreign_method = b.caller(&[COPY, &[0x89], &STORE_BYTE[1..], TAKE_HANDLE], foreign);
      let helper = b.helper(own_name);
      // This one stands in no table.
      b.caller(METHOD, helper);
      let method = b.caller(METHOD, helper);
      b.table(&[Ptr(foreign_method), Ptr(other_method)]);
      b.table(&[Ptr(helper)]);
      let table = b.table(&[Ptr(foreign), Ptr(method)]);
      let layer = b.layer();
      assert_eq!(b.locate(), found_with(table, method, layer.switch));
   }

   #[test]
   fn method_may_have_its_helper_inlined() {
      let mut b = Build::win();
      let name = b.name(ATTRIBUTE);
      let method = b.func(&METHOD.concat());
      b.rel32(&[0x48, 0x8D, 0x0D], name);
      b.text.push(0xC3);
      let table = b.table(&[Ptr(method)]);
      let layer = b.layer();
      assert_eq!(b.locate(), found_with(table, method, layer.switch));
   }

   #[test]
   fn only_the_second_argument_counts() {
      // The other one is `mov rax, [rcx]`, `mov [rax + 8], dl`,
      // `mov rcx, [rax + 0x1b10]`, without a copy.
      let without_copy: &[&[u8]] = &[&[0x48, 0x8B, 0x01], &[0x88, 0x50, 0x08], &[
         0x48, 0x8B, 0x88, 0x10, 0x1B, 0x00, 0x00,
      ]];
      // `mov [rsp + 8], dl`: some functions put their arguments aside first.
      let put_aside: &[&[u8]] = &[&[0x88, 0x54, 0x24, 0x08], COPY, STORE_BYTE, TAKE_HANDLE];
      for code in [METHOD, without_copy, put_aside] {
         let (b, _, want) = with_method(code);
         assert_eq!(b.locate(), want, "{code:x?}");
      }
      let others: &[(&str, &[u8])] = &[
         ("mov [rdx + 8], r8b", &[0x44, 0x88, 0x42, 0x08]),
         ("mov [rsp + 8], al", &[0x88, 0x44, 0x24, 0x08]),
      ];
      for (what, store) in others {
         assert_eq!(
            with_method(&[COPY, store, TAKE_HANDLE]).0.locate(),
            NOTHING,
            "{what}"
         );
      }
      // The copy is gone by the time of the store.
      let replaced: &[(&str, &[u8])] = &[
         ("mov al, [rcx]", &[0x8A, 0x01]),
         ("mov eax, ecx", &[0x89, 0xC8]),
         ("mov eax, 1", &[0xB8, 1, 0, 0, 0]),
         ("lea rax, [rcx + 8]", &[0x48, 0x8D, 0x41, 0x08]),
         ("lea rax, [rip]", &[0x48, 0x8D, 0x05, 0, 0, 0, 0]),
         ("add eax, ecx", &[0x01, 0xC8]),
         ("xor al, 1", &[0x34, 0x01]),
         ("movzx eax, cl", &[0x0F, 0xB6, 0xC1]),
         ("cdqe", &[0x48, 0x98]),
         ("call", &[0xE8, 0, 0, 0, 0]),
         ("call [rax]", &[0xFF, 0x10]),
         ("ret", &[0xC3]),
      ];
      for (what, insn) in replaced {
         assert_eq!(
            with_method(&[COPY, insn, STORE_BYTE, TAKE_HANDLE])
               .0
               .locate(),
            NOTHING,
            "{what}"
         );
      }
   }

   #[test]
   fn the_handle_comes_out_of_the_same_state_before_the_first_call() {
      let not_the_handle: &[(&str, &[&[u8]])] = &[
         ("nothing is taken", &[COPY, STORE_BYTE]),
         ("mov ecx, [rdx + 0x1b10]", &[
            COPY,
            STORE_BYTE,
            &TAKE_HANDLE[1..],
         ]),
         ("mov rcx, [r8 + 0x1b10]", &[COPY, STORE_BYTE, &[
            0x49, 0x8B, 0x88, 0x10, 0x1B, 0x00, 0x00,
         ]]),
         ("mov r8, [rdx + 0x1b10]", &[COPY, STORE_BYTE, &[
            0x4C, 0x8B, 0x82, 0x10, 0x1B, 0x00, 0x00,
         ]]),
         ("after a call", &[
            COPY,
            STORE_BYTE,
            &[0xE8, 0, 0, 0, 0],
            TAKE_HANDLE,
         ]),
         // `mov eax, edx`, `mov rdx, [rcx + 8]`
         ("the state is not the first field", &[
            &[0x89, 0xD0, 0x48, 0x8B, 0x51, 0x08],
            STORE_BYTE,
            TAKE_HANDLE,
         ]),
      ];
      for (what, code) in not_the_handle {
         assert_eq!(with_method(code).0.locate(), NOTHING, "{what}");
      }
   }

   #[test]
   fn the_handle_counts_only_from_the_untouched_state() {
      let changes: &[(&str, &[u8])] = &[
         ("add rdx, 0x10", &[0x48, 0x83, 0xC2, 0x10]),
         ("lea rdx, [rdx + 8]", &[0x48, 0x8D, 0x52, 0x08]),
         ("mov rdx, [rdx + 0x10]", &[0x48, 0x8B, 0x52, 0x10]),
         ("mov rdx, r8", &[0x4C, 0x89, 0xC2]),
         ("add rdx, r8", &[0x4C, 0x01, 0xC2]),
         ("shl rdx, 1", &[0x48, 0xD1, 0xE2]),
         ("movzx edx, dl", &[0x0F, 0xB6, 0xD2]),
         ("xchg rdx, r8", &[0x4C, 0x87, 0xC2]),
         ("cqo", &[0x48, 0x99]),
      ];
      for (what, change) in changes {
         for code in [[COPY, change, STORE_BYTE, TAKE_HANDLE], [
            COPY,
            STORE_BYTE,
            change,
            TAKE_HANDLE,
         ]] {
            assert_eq!(with_method(&code).0.locate(), NOTHING, "{what}");
         }
      }
      // The state is taken out of something that is not the window any more.
      let other_window: &[&[u8]] = &[&[0x48, 0x83, 0xC1, 0x08], COPY, STORE_BYTE, TAKE_HANDLE];
      assert_eq!(with_method(other_window).0.locate(), NOTHING, "add rcx, 8");
      // `mov rcx, [rdx + 0x1b14]`
      let odd: &[u8] = &[0x48, 0x8B, 0x8A, 0x14, 0x1B, 0x00, 0x00];
      assert_eq!(
         with_method(&[COPY, STORE_BYTE, odd]).0.locate(),
         NOTHING,
         "a handle lies on a multiple of eight"
      );
   }

   #[test]
   fn instructions_that_touch_neither_argument_nor_state_may_stand_in_between() {
      let harmless: &[(&str, &[u8])] = &[
         ("push rbx", &[0x53]),
         ("test r8, r8", &[0x4D, 0x85, 0xC0]),
         ("movzx eax, al", &[0x0F, 0xB6, 0xC0]),
         ("add r9, r8", &[0x4D, 0x01, 0xC1]),
         ("movaps [rsp + 0x20], xmm6", &[0x0F, 0x29, 0x74, 0x24, 0x20]),
      ];
      for (what, insn) in harmless {
         let (b, _, want) = with_method(&[insn, COPY, insn, STORE_BYTE, insn, TAKE_HANDLE]);
         assert_eq!(b.locate(), want, "{what}");
      }
   }

   #[test]
   fn the_switch_of_the_solid_layer_calls_both_of_its_functions() {
      let (mut b, layer, want) = with_method(METHOD);
      // One only resets the accent, one takes away something else, one is not
      // told whether to hide or to show.
      b.caller(&[KEEP_FLAG], layer.reset);
      let other = b.helper(RODATA_VA);
      b.switch(KEEP_FLAG, other, layer.reset);
      b.switch(&[], layer.remove, layer.reset);
      assert_eq!(b.locate(), want);
      // Two answers are none.
      b.switch(KEEP_FLAG, layer.remove, layer.reset);
      assert_eq!(b.locate(), NOTHING);
   }

   #[test]
   fn a_build_without_the_switch_cannot_show_the_wallpaper() {
      for text in [NOT_REMOVED, NOT_CLEARED] {
         let (mut b, ..) = with_method(METHOD);
         let at = b
            .rodata
            .windows(text.len())
            .position(|part| part == text.as_bytes())
            .unwrap();
         b.rodata[at] = b'C';
         assert_eq!(b.locate(), NOTHING, "{text}");
      }
   }

   #[test]
   fn systems_where_the_host_cannot_use_it_are_not_searched() {
      let mut mac = Build::mac();
      let (opaque, color) = (mac.name(OPAQUE), mac.name(COLOR));
      // Discord for macOS has no such layer, but a text about it could stay.
      mac.name(NOT_REMOVED);
      let method = mac.arm64(&[opaque, color]);
      let table = mac.table(&[Ptr(method)]);
      let (mut win, ..) = with_method(METHOD);
      let targets_of = |b: &Build| {
         let mut targets = HashSet::new();
         WindowBackgroundAnchors::collect(&b.image()).extend_targets(&mut targets);
         assert_eq!(targets.is_empty(), b.locate() == NOTHING);
         targets.len()
      };
      assert_eq!([targets_of(&mac), targets_of(&win)], [2, 3]);
      assert_eq!(mac.locate(), found(table, method));

      mac.arch = Arch::X64;
      assert_eq!(targets_of(&mac), 0);
      for (format, arch) in [
         (BinaryFormat::Elf, Arch::X64),
         (BinaryFormat::Elf, Arch::Arm64),
         (BinaryFormat::Pe, Arch::Arm64),
      ] {
         (win.format, win.arch) = (format, arch);
         assert_eq!(targets_of(&win), 0, "{format:?} {arch:?}");
      }
   }
}
