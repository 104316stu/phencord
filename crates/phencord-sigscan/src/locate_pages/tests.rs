//! A Discord of a few bytes with the page registry, and copies of it with one
//! thing changed.
#![cfg(any(target_arch = "x86_64", feature = "all-targets"))]

use std::collections::HashSet;

use super::{
   PAGE_KIND_SIZE,
   PageAnchors,
   PageSigs,
   TITLE_WITH_ICON,
   is_kind,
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

const BASE: u64 = 0x1_4000_0000;
const TEXT: u64 = BASE + 0x1000;
const STRINGS: u64 = BASE + 0x10_0000;
const DATA: u64 = BASE + 0x20_0000;
/// Room for each function.
const ROOM: u64 = 0x80;

const REGISTER: u64 = 0;
const BY_NAME: u64 = 1;
const INIT: u64 = 2;
const LOOK_UP: u64 = 3;
const ROUTE: u64 = 4;
const NEW_ENTRY: u64 = 5;
const OPENER: u64 = 6;
const UPDATE: u64 = 7;
const ALREADY: u64 = 8;
const DROP: u64 = 9;
const DESELECT: u64 = 10;
const OTHER: u64 = 11;
const SHOW: u64 = 12;
const CURRENT: u64 = 13;
const TITLE_TEXT: u64 = 14;
const TITLE_KIND: u64 = 15;
const TITLE_INFO: u64 = 16;
const RECORD: u64 = 17;
const ADD_VISITED: u64 = 18;
const FUNCTIONS: u64 = 19;

const NITRO: u64 = DATA;
const CHAT: u64 = DATA + PAGE_KIND_SIZE as u64;
const FEATURES: u64 = DATA + 0x100;
const HANDLER: u64 = DATA + 0x140;
const LOCATION: u64 = DATA + 0x200;

const NAMES: [&str; 6] = [
   "nitro_home",
   "message_requests",
   "premium_hooks",
   "chat_feature_hooks",
   "FAVORITES_GUILD_NAME",
   "desktop\\src\\app_title.rs",
];

const fn at(function: u64) -> u64 {
   TEXT + function * ROOM
}

/// Where the string `NAMES[i]` is.
fn string(i: usize) -> u64 {
   STRINGS + 0x40 * i as u64
}

struct Discord {
   text:    Vec<u8>,
   strings: Vec<u8>,
   data:    Vec<u8>,
}

/// Writes one function.
struct Code<'a> {
   text: &'a mut Vec<u8>,
   pos:  usize,
}

impl Code<'_> {
   fn put(mut self, bytes: &[u8]) -> Self {
      self.text[self.pos..self.pos + bytes.len()].copy_from_slice(bytes);
      self.pos += bytes.len();
      self
   }

   fn relative(self, opcode: &[u8], target: u64) -> Self {
      let next = TEXT + (self.pos + opcode.len() + 4) as u64;
      let distance = target.wrapping_sub(next) as u32;
      self.put(opcode).put(&distance.to_le_bytes())
   }

   fn call(self, function: u64) -> Self {
      self.relative(&[0xE8], at(function))
   }

   fn lea_rcx(self, target: u64) -> Self {
      self.relative(&[0x48, 0x8D, 0x0D], target)
   }

   fn lea_rdx(self, target: u64) -> Self {
      self.relative(&[0x48, 0x8D, 0x15], target)
   }

   fn mov_edx(self, value: u32) -> Self {
      self.put(&[0xBA]).put(&value.to_le_bytes())
   }

   fn ret(self) {
      let _ = self.put(&[0xC3]);
   }
}

impl Discord {
   fn new() -> Self {
      let mut d = Self {
         text:    vec![0xCC; (FUNCTIONS * ROOM) as usize],
         strings: vec![0; 0x40 * NAMES.len()],
         data:    vec![0; 0x240],
      };
      for (i, name) in NAMES.iter().enumerate() {
         d.strings[0x40 * i..][..name.len()].copy_from_slice(name.as_bytes());
      }
      for (kind, name, feature) in [(NITRO, 0, 0), (CHAT, 1, 1)] {
         d.word(kind, string(name));
         d.word(kind + 8, NAMES[name].len() as u64);
         d.word(kind + 0x10, FEATURES + 0x10 * feature);
         for i in 3..9 {
            d.word(kind + 8 * i, at(OTHER));
         }
         d.word(kind + 0x48, 0xFF);
         let feature_name = 2 + feature as usize;
         d.word(FEATURES + 0x10 * feature, string(feature_name));
         d.word(
            FEATURES + 0x10 * feature + 8,
            NAMES[feature_name].len() as u64,
         );
      }
      d.word(HANDLER + 0x10, 1);
      for i in 3..17 {
         d.word(HANDLER + 8 * i, at(if i == 5 { ROUTE } else { OTHER }));
      }
      d.word(LOCATION, string(5));
      d.word(LOCATION + 8, NAMES[5].len() as u64);
      d.word(LOCATION + 0x10, 7 | (9 << 32));

      for f in 0..FUNCTIONS {
         d.code(f).ret();
      }
      d.code(INIT)
         .lea_rdx(NITRO)
         .call(REGISTER)
         .lea_rdx(CHAT)
         .call(REGISTER)
         .ret();
      d.code(LOOK_UP)
         .lea_rcx(string(1))
         .mov_edx(16)
         .call(BY_NAME)
         .ret();
      // mov r8d, 110h; ..; mov [rsi+110h], rdx
      d.code(ROUTE)
         .put(&[0x41, 0xB8, 0x10, 0x01, 0, 0])
         .lea_rdx(NITRO)
         .put(&[0x48, 0x89, 0x96, 0x10, 0x01, 0, 0])
         .ret();
      d.code(NEW_ENTRY).lea_rdx(HANDLER).ret();
      d.opener(&[
         OTHER, UPDATE, ALREADY, DROP, DESELECT, OTHER, OTHER, DROP, OTHER, NEW_ENTRY, SHOW, OTHER,
      ]);
      // mov ecx, 0Bh; mov r8d, 118h
      d.code(SHOW)
         .put(&[0xB9, 0x0B, 0, 0, 0, 0x41, 0xB8, 0x18, 0x01, 0, 0])
         .call(OTHER)
         .call(RECORD)
         .ret();
      d.code(RECORD)
         .call(ADD_VISITED)
         .call(OTHER)
         .call(ADD_VISITED)
         .ret();
      // lea rdx, [rcx+0EC0h]
      d.code(ADD_VISITED)
         .put(&[0x48, 0x8D, 0x91, 0xC0, 0x0E, 0, 0])
         .call(UPDATE)
         .ret();
      d.code(DESELECT).call(OTHER).call(CURRENT).ret();
      // cmp byte [rsi+88h], 0; add rcx, 90h
      d.code(CURRENT)
         .put(&[0x80, 0xBE, 0x88, 0, 0, 0, 0])
         .put(&[0x48, 0x81, 0xC1, 0x90, 0, 0, 0])
         .ret();
      d.code(TITLE_TEXT)
         .lea_rcx(string(4))
         .lea_rdx(LOCATION)
         .ret();
      d.code(TITLE_KIND).call(OTHER).call(CURRENT).ret();
      d.code(TITLE_INFO)
         .call(TITLE_KIND)
         .call(TITLE_TEXT)
         .put(&[0x48, 0xB8])
         .put(&TITLE_WITH_ICON.to_le_bytes())
         .ret();
      d
   }

   fn code(&mut self, function: u64) -> Code<'_> {
      Code {
         text: &mut self.text,
         pos:  (function * ROOM) as usize,
      }
   }

   fn opener(&mut self, calls: &[u64]) {
      let code = self.code(OPENER).lea_rdx(string(0));
      calls.iter().fold(code, |c, &f| c.call(f)).ret();
   }

   fn word(&mut self, va: u64, value: u64) {
      let at = (va - DATA) as usize;
      self.data[at..at + 8].copy_from_slice(&value.to_le_bytes());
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
         format:          BinaryFormat::Pe,
         arch:            Arch::X64,
         base_va:         BASE,
         slide:           0,
         text:            section(".text", TEXT, &self.text, true),
         rodata:          vec![section(".rdata", STRINGS, &self.strings, false)],
         data:            vec![section(".data", DATA, &self.data, false)],
         function_starts: (0..FUNCTIONS).map(at).collect(),
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      }
   }

   fn scan(&self) -> PageSigs {
      let img = self.image();
      let anchors = PageAnchors::collect(&img);
      let mut targets = HashSet::new();
      anchors.extend_targets(&mut targets);
      anchors.locate(&img, &find_code_refs(&img, &targets))
   }
}

#[test]
fn finds_everything_a_page_needs() {
   let sigs = Discord::new().scan();
   let rva = |va: u64| Some(va - BASE);
   assert_eq!(sigs, PageSigs {
      register_rva:      rva(at(REGISTER)),
      by_name_rva:       rva(at(BY_NAME)),
      kind_rva:          rva(NITRO),
      feature_rva:       rva(FEATURES + 0x10),
      handler_rva:       rva(HANDLER),
      show_rva:          rva(at(SHOW)),
      deselect_rva:      rva(at(DESELECT)),
      already_open_rva:  rva(at(ALREADY)),
      current_rva:       rva(at(CURRENT)),
      update_entity_rva: rva(at(UPDATE)),
      title_info_rva:    rva(at(TITLE_INFO)),
      visited_off:       Some(0xEC0),
   });
   assert!(sigs.missing().is_empty());
}

#[test]
fn a_descriptor_needs_its_functions_its_feature_and_small_flags() {
   let d = Discord::new();
   assert!(is_kind(&d.image(), NITRO, b"nitro_home"));
   assert!(!is_kind(&d.image(), NITRO, b"nitro_hom"));
   assert!(!is_kind(&d.image(), DATA + 0x10_0000, b"nitro_home"));
   for (offset, value) in [
      (8, 11),
      (0x10, 0),
      (0x10, LOCATION),
      (0x18, 0),
      (0x40, DATA),
      (0x48, u64::MAX),
   ] {
      let mut d = Discord::new();
      d.word(NITRO + offset, value);
      assert!(!is_kind(&d.image(), NITRO, b"nitro_home"), "{offset:#x}");
      let sigs = d.scan();
      assert_eq!((sigs.kind_rva, sigs.show_rva), (None, None));
      assert!(!sigs.missing().is_empty());
   }
}

#[test]
fn what_is_not_the_only_one_is_not_used() {
   // Two pages registered by different functions.
   let mut d = Discord::new();
   d.code(INIT)
      .lea_rdx(NITRO)
      .call(REGISTER)
      .lea_rdx(CHAT)
      .call(OTHER)
      .ret();
   assert_eq!(d.scan().missing(), ["register_rva"]);

   // Two functions that open the page.
   let mut d = Discord::new();
   d.code(OTHER)
      .lea_rdx(string(0))
      .call(UPDATE)
      .call(ALREADY)
      .call(DROP)
      .call(DESELECT)
      .call(DROP)
      .call(REGISTER)
      .call(NEW_ENTRY)
      .call(SHOW)
      .ret();
   let sigs = d.scan();
   assert_eq!((sigs.handler_rva, sigs.show_rva), (None, None));

   // Two that name the title bar.
   let mut d = Discord::new();
   d.code(LOOK_UP).call(TITLE_TEXT).ret();
   assert_eq!(d.scan().missing(), ["title_info_rva"]);
}

#[test]
fn other_shapes_are_not_used() {
   // A handler with data of its own.
   let mut d = Discord::new();
   d.word(HANDLER + 8, 8);
   assert_eq!(d.scan().handler_rva, None);

   // An opener that drops nothing.
   let mut d = Discord::new();
   d.opener(&[UPDATE, ALREADY, DESELECT, OTHER, NEW_ENTRY, SHOW]);
   assert_eq!(d.scan().show_rva, None);

   // An entry of another size.
   let mut d = Discord::new();
   d.code(SHOW)
      .put(&[0xB9, 0x0C, 0, 0, 0, 0x41, 0xB8, 0x18, 0x01, 0, 0])
      .call(RECORD)
      .ret();
   assert_eq!(d.scan().missing(), ["show_rva"]);

   // Visited pages in two places.
   let mut d = Discord::new();
   d.code(OTHER)
      .put(&[0x48, 0x8D, 0x91, 0xC8, 0x0E, 0, 0])
      .call(UPDATE)
      .ret();
   assert_eq!(d.scan().missing(), ["visited_off"]);

   // Another model of the route; the title bar is checked against it.
   let mut d = Discord::new();
   d.code(CURRENT).ret();
   assert_eq!(d.scan().missing(), ["current_rva", "title_info_rva"]);
}

#[test]
fn only_windows_x64_is_looked_at() {
   let d = Discord::new();
   let mut img = d.image();
   img.format = BinaryFormat::Elf;
   let mut targets = HashSet::new();
   PageAnchors::collect(&img).extend_targets(&mut targets);
   assert!(targets.is_empty());
   assert_eq!(PageSigs::default().missing().len(), 11);
}
