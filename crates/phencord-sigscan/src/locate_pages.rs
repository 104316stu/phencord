//! Locates Discord's registry of pages (Windows x64): what a page of our own
//! needs to be registered, opened and named in the title bar.
//!
//! Each crate of Discord registers a `&'static PageKind` for every page it has
//! (name, feature, six functions, flags). The Nitro page is the simplest one:
//! its descriptor, the function that opens it and its handler lead to all the
//! rest. Every result has to be the only one of its shape, and what two places
//! show is compared.

use std::collections::{
   BTreeSet,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   func_decode::{
      Step,
      StepOp,
      decode_func,
      decode_func_at,
      find_callers,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
   locate::find_str_descriptor_slots,
   locate_actions::find_location_slots_by_file,
};

/// `PageKind`: name (16 bytes), feature, six functions, flags.
pub const PAGE_KIND_SIZE: usize = 0x50;
/// `PageEntry`, the page that is open.
pub const PAGE_ENTRY_SIZE: usize = 0x58;
/// The parameters of a page; the route adds the `&'static PageKind`.
pub const PAGE_PARAMS_SIZE: usize = 0x110;
/// Entries of the vtable of a page's handler.
pub const PAGE_HANDLER_SLOTS: usize = 17;
/// Entry that tells the route of a page.
pub const PAGE_HANDLER_ROUTE: usize = 5;

const KIND_FEATURE: u64 = 0x10;
const KIND_FNS: std::ops::Range<u64> = 3..9;
const KIND_FLAGS: u64 = 0x48;
/// `Option<PageEntry>` inside the model of the route: the flag before it.
const MODEL_ENTRY: i64 = 0x90;
const RCX: u8 = 1;
const RDX: u8 = 2;
/// Tag of a name in the title bar that has an icon in front of it.
pub const TITLE_WITH_ICON: u64 = 0x8000_0000_0000_0002;

const SIMPLE_PAGE: &[u8] = b"nitro_home";
/// A page of the chat, whose feature is always loaded.
const CHAT_PAGE: &[u8] = b"message_requests";

/// RVAs of the page registry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageSigs {
   /// `register(&mut Registry, &'static PageKind)`: of what Discord fills at
   /// its start, not of the `App` it becomes a part of.
   pub register_rva:      Option<u64>,
   /// `by_name(name, len, &App) -> Option<&'static PageKind>`; only to check.
   pub by_name_rva:       Option<u64>,
   /// `PageKind` of the Nitro page.
   pub kind_rva:          Option<u64>,
   /// The feature of Message Requests, which is always loaded.
   pub feature_rva:       Option<u64>,
   /// Vtable of the Nitro page's handler.
   pub handler_rva:       Option<u64>,
   /// `show(&mut Workspace, &PageEntry, &mut Context)`, takes the entry.
   pub show_rva:          Option<u64>,
   /// `deselect_guild(&mut Workspace, 0, _, &mut Context)`.
   pub deselect_rva:      Option<u64>,
   /// `already_open(&mut Workspace, &mut Context)`.
   pub already_open_rva:  Option<u64>,
   /// `current(&Workspace, &App) -> Option<&PageEntry>`.
   pub current_rva:       Option<u64>,
   /// `App::update_entity(&mut App, &EntityId, type name, len, closure,
   /// vtable)`.
   pub update_entity_rva: Option<u64>,
   /// `title_info(sret, &Workspace, _, &App)` of the title bar.
   pub title_info_rva:    Option<u64>,
   /// Offset of the entity with the visited pages in `Workspace`.
   pub visited_off:       Option<u64>,
}

impl PageSigs {
   pub fn all_fields(&self) -> [(&'static str, Option<u64>); 12] {
      [
         ("register_rva", self.register_rva),
         ("by_name_rva", self.by_name_rva),
         ("kind_rva", self.kind_rva),
         ("feature_rva", self.feature_rva),
         ("handler_rva", self.handler_rva),
         ("show_rva", self.show_rva),
         ("deselect_rva", self.deselect_rva),
         ("already_open_rva", self.already_open_rva),
         ("current_rva", self.current_rva),
         ("update_entity_rva", self.update_entity_rva),
         ("title_info_rva", self.title_info_rva),
         ("visited_off", self.visited_off),
      ]
   }

   /// Names of what a page needs and was not found.
   pub fn missing(&self) -> Vec<&'static str> {
      self
         .all_fields()
         .into_iter()
         .filter(|(name, rva)| rva.is_none() && *name != "by_name_rva")
         .map(|(name, _)| name)
         .collect()
   }
}

/// Addresses to look for in the scan of the code.
#[derive(Default)]
pub(crate) struct PageAnchors {
   simple:      HashSet<u64>,
   chat:        HashSet<u64>,
   /// The name inside the descriptor, which the opener uses too.
   simple_name: HashSet<u64>,
   chat_names:  HashSet<u64>,
   title_text:  HashSet<u64>,
   title_file:  HashSet<u64>,
}

fn only<T>(items: impl IntoIterator<Item = T>) -> Option<T> {
   let mut items = items.into_iter();
   let first = items.next()?;
   items.next().is_none().then_some(first)
}

fn is_code(img: &BinaryImage<'_>, va: Option<u64>) -> bool {
   va.is_some_and(|va| img.text.contains_va(va))
}

/// Whether a `PageKind` named `name` is at `va`.
fn is_kind(img: &BinaryImage<'_>, va: u64, name: &[u8]) -> bool {
   let text = |at: u64| {
      let len = usize::try_from(img.read_u64(at + 8)?).ok()?;
      (1..=64).contains(&len).then_some(())?;
      img.read_va(img.read_ptr(at)?, len)
   };
   text(va) == Some(name)
      && img
         .read_ptr(va + KIND_FEATURE)
         .and_then(text)
         .is_some_and(|f| f.iter().all(|b| b.is_ascii_lowercase() || *b == b'_'))
      && KIND_FNS
         .into_iter()
         .all(|i| is_code(img, img.read_ptr(va + i * 8)))
      && img
         .read_u64(va + KIND_FLAGS)
         .is_some_and(|flags| flags < 1 << 24)
}

fn kinds(img: &BinaryImage<'_>, name: &[u8]) -> HashSet<u64> {
   let names = img.find_bytes_in_rodata(name).into_iter().collect();
   find_str_descriptor_slots(img, &names, name.len() as u64)
      .into_iter()
      .filter(|&va| is_kind(img, va, name))
      .collect()
}

/// Whether the vtable of a handler is at `va`: no data, and functions of which
/// `route` is the one that tells the route.
fn is_handler(img: &BinaryImage<'_>, va: u64, route: u64) -> bool {
   let word = |i: usize| img.read_u64(va + 8 * i as u64);
   word(0) == Some(0)
      && word(1) == Some(0)
      && word(2) == Some(1)
      && (3..PAGE_HANDLER_SLOTS).all(|i| is_code(img, img.read_ptr(va + 8 * i as u64)))
      && img.read_ptr(va + 8 * PAGE_HANDLER_ROUTE as u64) == Some(route)
}

fn calls(steps: &[Step]) -> Vec<u64> {
   steps
      .iter()
      .filter_map(|s| {
         match s.op {
            StepOp::Call { target } => Some(target),
            _ => None,
         }
      })
      .collect()
}

fn has_value(steps: &[Step], wanted: u64) -> bool {
   steps
      .iter()
      .any(|s| matches!(s.op, StepOp::MovImm { value, .. } if value == wanted))
}

/// The function called with the address that `r` puts in `reg`, right after it.
fn called_with(img: &BinaryImage<'_>, r: &CodeRef, reg: u8, len: Option<u64>) -> Option<u64> {
   let steps = decode_func(img, r.insn_va, r.insn_va + 0x20);
   let first = steps.first()?;
   if !matches!(first.op, StepOp::Addr { reg: to, target } if to == reg && target == r.target_va) {
      return None;
   }
   let mut fits = len.is_none();
   for step in &steps[1..steps.len().min(5)] {
      match step.op {
         StepOp::Call { target } => return fits.then_some(target),
         StepOp::MovImm { reg: RDX, value } => fits |= Some(value) == len,
         StepOp::MovReg { .. } | StepOp::MovImm { .. } => {},
         _ => return None,
      }
   }
   None
}

/// What the function that opens the Nitro page calls.
#[derive(Debug, PartialEq, Eq)]
struct Opener {
   handler:       u64,
   show:          u64,
   deselect:      u64,
   already_open:  u64,
   update_entity: u64,
}

/// Reads the opener: `is it open? update_entity, already_open, drop; else
/// deselect, .., drop, new view, new entry, show`.
fn read_opener(img: &BinaryImage<'_>, opener: u64, route: u64) -> Option<Opener> {
   let calls = calls(&decode_func_at(img, opener));
   let (at, handler) = only(calls.iter().enumerate().filter_map(|(at, &callee)| {
      let vtables: BTreeSet<u64> = decode_func_at(img, callee)
         .iter()
         .filter_map(|s| {
            match s.op {
               StepOp::Addr { target, .. } => Some(target),
               _ => None,
            }
         })
         .filter(|&va| is_handler(img, va, route))
         .collect();
      Some((at, only(vtables)?))
   }))?;
   let drop = *calls.get(at.checked_sub(2)?)?;
   let first_drop = calls.iter().position(|&c| c == drop)?;
   if first_drop + 1 >= at - 2 {
      return None;
   }
   let found = Opener {
      handler,
      show: *calls.get(at + 1)?,
      deselect: calls[first_drop + 1],
      already_open: *calls.get(first_drop.checked_sub(1)?)?,
      update_entity: *calls.get(first_drop.checked_sub(2)?)?,
   };
   let distinct: BTreeSet<u64> = [
      found.show,
      found.deselect,
      found.already_open,
      found.update_entity,
      drop,
   ]
   .into();
   (distinct.len() == 5).then_some(found)
}

/// Whether `va` returns the entry of the model of the route.
fn is_current(img: &BinaryImage<'_>, va: u64) -> bool {
   let mut steps = decode_func_at(img, va);
   steps.truncate(
      steps
         .iter()
         .position(|s| s.op == StepOp::Ret)
         .unwrap_or_default(),
   );
   steps.len() < 60
      && steps
         .iter()
         .any(|s| matches!(s.op, StepOp::Load { offset, size: 1, .. } if offset == MODEL_ENTRY - 8))
      && steps.iter().any(|s| {
         matches!(s.op, StepOp::AddImm {
            rd: RCX,
            imm: MODEL_ENTRY,
            ..
         })
      })
}

impl PageAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      if (img.format, img.arch) != (BinaryFormat::Pe, Arch::X64) {
         return Self::default();
      }
      let text = |s: &[u8]| -> HashSet<u64> { img.find_bytes_in_rodata(s).into_iter().collect() };
      let simple = kinds(img, SIMPLE_PAGE);
      Self {
         simple_name: simple.iter().filter_map(|&va| img.read_ptr(va)).collect(),
         simple,
         chat: kinds(img, CHAT_PAGE),
         chat_names: text(CHAT_PAGE),
         title_text: text(b"FAVORITES_GUILD_NAME"),
         title_file: find_location_slots_by_file(img, "src/app_title.rs"),
      }
   }

   pub(crate) fn extend_targets(&self, targets: &mut HashSet<u64>) {
      for set in [
         &self.simple,
         &self.chat,
         &self.simple_name,
         &self.chat_names,
         &self.title_text,
         &self.title_file,
      ] {
         targets.extend(set);
      }
   }

   pub(crate) fn locate(&self, img: &BinaryImage<'_>, refs: &[CodeRef]) -> PageSigs {
      let rva = |va: Option<u64>| va.map(|va| img.va_to_rva(va));
      let to = |set: &HashSet<u64>| -> Vec<CodeRef> {
         refs
            .iter()
            .filter(|r| set.contains(&r.target_va))
            .copied()
            .collect()
      };
      let funcs = |refs: &[CodeRef]| -> BTreeSet<u64> {
         refs
            .iter()
            .filter_map(|r| Some(img.find_function(r.insn_va)?.start))
            .collect()
      };
      let kind = only(self.simple.iter().copied());
      let chat = only(self.chat.iter().copied());
      let mut sigs = PageSigs {
         kind_rva: rva(kind),
         feature_rva: rva(chat.and_then(|va| img.read_ptr(va + KIND_FEATURE))),
         ..PageSigs::default()
      };

      // Both pages are registered by the same function.
      let simple_refs = to(&self.simple);
      let registers = |refs: &[CodeRef]| -> BTreeSet<u64> {
         refs
            .iter()
            .filter_map(|r| called_with(img, r, RDX, None))
            .collect()
      };
      let register = only(registers(&simple_refs)).filter(|&f| {
         only(registers(&to(&self.chat))) == Some(f)
            && simple_refs
               .iter()
               .filter(|r| called_with(img, r, RDX, None).is_some())
               .count()
               == 1
      });
      sigs.register_rva = rva(register);
      sigs.by_name_rva = rva(only(
         to(&self.chat_names)
            .iter()
            .filter_map(|r| called_with(img, r, RCX, Some(CHAT_PAGE.len() as u64)))
            .collect::<BTreeSet<u64>>(),
      ));

      // The other function that knows the descriptor tells the route: the
      // parameters, copied, and the descriptor after them.
      let route = only(simple_refs.iter().filter_map(|r| {
         called_with(img, r, RDX, None).is_none().then_some(())?;
         let start = img.find_function(r.insn_va)?.start;
         let steps = decode_func_at(img, start);
         let params = PAGE_PARAMS_SIZE as u64;
         (has_value(&steps, params)
            && steps.iter().any(
               |s| matches!(s.op, StepOp::Store { offset, size: 8, .. } if offset == params as i64),
            ))
         .then_some(start)
      }));
      let opener = route.and_then(|route| {
         only(
            funcs(&to(&self.simple_name))
               .into_iter()
               .filter_map(|f| read_opener(img, f, route)),
         )
      });
      if let Some(opener) = opener {
         sigs.handler_rva = rva(Some(opener.handler));
         sigs.deselect_rva = rva(Some(opener.deselect));
         sigs.already_open_rva = rva(Some(opener.already_open));
         sigs.update_entity_rva = rva(Some(opener.update_entity));
         // Moves the entry in words, and the route.
         let show = decode_func_at(img, opener.show);
         let fits = has_value(&show, PAGE_ENTRY_SIZE as u64 / 8)
            && has_value(&show, PAGE_PARAMS_SIZE as u64 + 8);
         sigs.show_rva = rva(fits.then_some(opener.show));
         sigs.visited_off = calls(&show)
            .last()
            .and_then(|&record| visited_offset(img, record, opener.update_entity));
         let current = only(
            calls(&decode_func_at(img, opener.deselect))
               .into_iter()
               .collect::<BTreeSet<u64>>()
               .into_iter()
               .filter(|&f| is_current(img, f)),
         );
         sigs.current_rva = rva(current);
         sigs.title_info_rva = rva(current.and_then(|current| {
            let texts = funcs(&to(&self.title_text));
            let text = only(
               funcs(&to(&self.title_file))
                  .into_iter()
                  .filter(|f| texts.contains(f)),
            )?;
            locate_title_info(img, text, current)
         }));
      }
      sigs
   }
}

/// `record` notes the new page in the entity of the visited ones: each function
/// that updates it takes its address from the `Workspace`, its first argument.
fn visited_offset(img: &BinaryImage<'_>, record: u64, update_entity: u64) -> Option<u64> {
   let offsets: BTreeSet<i64> = calls(&decode_func_at(img, record))
      .into_iter()
      .filter_map(|f| {
         let steps = decode_func_at(img, f);
         if !calls(&steps).contains(&update_entity) {
            return None;
         }
         steps.iter().find_map(|s| {
            match s.op {
               StepOp::AddImm {
                  rd: RDX,
                  rn: RCX,
                  imm,
               } => Some(imm),
               _ => None,
            }
         })
      })
      .collect();
   u64::try_from(only(offsets)?)
      .ok()
      .filter(|off| (8..0x4000).contains(off) && off % 8 == 0)
}

/// The only caller of the function with the names of the title bar, which first
/// asks which page is open.
fn locate_title_info(img: &BinaryImage<'_>, text: u64, current: u64) -> Option<u64> {
   let callers: BTreeSet<u64> = find_callers(img, &HashSet::from([text]))
      .into_iter()
      .filter_map(|(site, _)| Some(img.find_function(site)?.start))
      .collect();
   only(callers).filter(|&va| {
      let steps = decode_func_at(img, va);
      has_value(&steps, TITLE_WITH_ICON)
         && calls(&steps)
            .first()
            .is_some_and(|&kind| calls(&decode_func_at(img, kind)).contains(&current))
   })
}

#[cfg(test)] mod tests;
