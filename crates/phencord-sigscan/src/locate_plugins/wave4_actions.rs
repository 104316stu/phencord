//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for Wave 4D action dispatch and upload hooks:
//! - `window_dispatch_action_rva` (`Window::dispatch_action_on_node`)
//! - `nav_upload_file_typeid_rva` (`TypeId` of `nav::UploadFile`)
//! - `nav_upload_file_handler_rva` (`on_action::<nav::UploadFile>` handler)

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
};

use super::{
   composer_decode::{
      Func,
      size,
   },
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_part2::owner_funcs_all,
   wave4_muted_badge::{
      ordered_outgoing_calls_and_tails,
      outgoing_calls_and_tails,
   },
};
use crate::{
   func_decode::{
      self,
      StepOp,
      through_outlined,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
   locate::find_code_refs,
};

const DISPATCH_ACTION_FMT: &[u8] = b"\x1edispatching action for window \xc0\x00";
const DISPATCH_ACTION_STR: &[u8] = b"dispatching action for window ";
const NAV_UPLOAD_FILE_NAME: &[u8] = b"nav::UploadFile";
const NAV_UPLOAD_FILE_DOC: &[u8] = b"`UPLOAD_FILE`.";

/// Known `TypeId::of::<nav::UploadFile>()` bytes on Discord Phoenix
/// `2.0.101686` (LE words `0xb1bfefd6120d8659`, `0x06662da71336b5b7`).
const NAV_UPLOAD_FILE_TYPEID: [u8; 16] = [
   0x59, 0x86, 0x0D, 0x12, 0xD6, 0xEF, 0xBF, 0xB1, 0xB7, 0xB5, 0x36, 0x13, 0xA7, 0x2D, 0x66, 0x06,
];

const DISPATCH_CLOSURE_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x8..=0x80;
const DISPATCH_CORE_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x500..=0x8000;
const UPLOAD_DESC_MAX_SIZE: u64 = 0x120;
const UPLOAD_REG_MIN_SIZE: u64 = 0x30;
const UPLOAD_VT_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x20..=0x100;
const UPLOAD_HANDLER_MIN_SIZE: u64 = 0x40;

/// Rodata string VAs, descriptor slots, and `TypeId` constants collected
/// before the shared single-pass code-reference scan.
pub(crate) struct Wave4ActionsAnchors {
   dispatch_action:     HashSet<u64>,
   upload_name:         HashSet<u64>,
   upload_doc:          HashSet<u64>,
   upload_typeid_const: HashSet<u64>,
}

impl Wave4ActionsAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      let mut dispatch_action = direct_and_slots(img, DISPATCH_ACTION_FMT);
      dispatch_action.extend(direct_and_slots(img, DISPATCH_ACTION_STR));
      Self {
         dispatch_action,
         upload_name: direct_and_slots(img, NAV_UPLOAD_FILE_NAME),
         upload_doc: direct_and_slots(img, NAV_UPLOAD_FILE_DOC),
         upload_typeid_const: img
            .find_bytes_in_rodata(&NAV_UPLOAD_FILE_TYPEID)
            .into_iter()
            .collect(),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.dispatch_action);
      out.extend(&self.upload_name);
      out.extend(&self.upload_doc);
      out.extend(&self.upload_typeid_const);
   }
}

/// Populates `window_dispatch_action_rva`, `nav_upload_file_typeid_rva`, and
/// `nav_upload_file_handler_rva` on `out` when uniquely resolved.
pub(crate) fn populate_wave4_actions(
   img: &BinaryImage<'_>,
   anchors: &Wave4ActionsAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   out.window_dispatch_action_rva =
      locate_window_dispatch_action(img, &anchors.dispatch_action, all_refs)
         .map(|va| img.va_to_rva(va));

   let (desc_fn, typeid_va) = locate_upload_file_typeid(img, anchors, all_refs);
   if let Some(tid_va) = typeid_va {
      out.nav_upload_file_typeid_rva = Some(img.va_to_rva(tid_va));
      out.nav_upload_file_handler_rva =
         locate_upload_file_handler(img, anchors, all_refs, desc_fn, tid_va)
            .map(|va| img.va_to_rva(va));
   }
}

/// Traces `"dispatching action for window "` -> `EntityMap::update` closure
/// vtable -> `call_mut` -> unique `Window::dispatch_action_on_node` callee.
fn locate_window_dispatch_action(
   img: &BinaryImage<'_>,
   dispatch_action: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> Option<u64> {
   let owners = owner_funcs_all(img, all_refs, &[dispatch_action]);
   let mut candidates = BTreeSet::new();

   for owner in owners {
      for vt_va in closure_vtables_in_func(img, owner, DISPATCH_CLOSURE_SIZE_RANGE) {
         let Some(call_mut_raw) = vt_va.checked_add(32).and_then(|v| img.read_ptr(v)) else {
            continue;
         };
         let call_mut_va = through_outlined(img, call_mut_raw);
         let Some(fr_cm) = img.find_function(call_mut_va) else {
            continue;
         };
         if fr_cm.start != call_mut_va {
            continue;
         }
         let inner_matches = find_dispatch_action_core_callees(img, (fr_cm.start, fr_cm.end));
         if inner_matches.len() == 1 {
            candidates.insert(*inner_matches.iter().next().unwrap());
         }
      }
   }

   (candidates.len() == 1).then(|| *candidates.iter().next().unwrap())
}

fn find_dispatch_action_core_callees(img: &BinaryImage<'_>, f: Func) -> BTreeSet<u64> {
   let mut out = BTreeSet::new();
   for dst_va in outgoing_calls_and_tails(img, f) {
      let Some(fr) = img.find_function(dst_va) else {
         continue;
      };
      let callee = (fr.start, fr.end);
      if fr.start != dst_va || !DISPATCH_CORE_SIZE_RANGE.contains(&size(callee)) {
         continue;
      }
      if is_dispatch_action_core(img, callee) {
         out.insert(dst_va);
      }
   }
   out
}

/// Verifies `Window::dispatch_action_on_node` shape: writes a 1-byte flag to a
/// non-stack struct (`App::propagate_event = true`) and loads the function
/// pointer at `+0x18` (`ActionVtbl::type_id`).
fn is_dispatch_action_core(img: &BinaryImage<'_>, f: Func) -> bool {
   let mut has_flag_store = false;
   let mut has_vtbl_type_id_load = false;
   for step in func_decode::decode_func(img, f.0, f.1) {
      match step.op {
         StepOp::Store { base, size: 1, .. } if !func_decode::is_stack_reg(img.arch, base) => {
            has_flag_store = true;
         },
         StepOp::Load {
            base,
            offset: 0x18,
            size: 8,
            ..
         } if !func_decode::is_stack_reg(img.arch, base) => {
            has_vtbl_type_id_load = true;
         },
         _ => {},
      }
      if has_flag_store && has_vtbl_type_id_load {
         return true;
      }
   }
   false
}

/// Locates `nav::UploadFile`'s descriptor function and `TypeId` constant VA.
/// Prefers the descriptor function (build-independent across rustc bumps) and
/// falls back to a unique match of `NAV_UPLOAD_FILE_TYPEID` in rodata.
fn locate_upload_file_typeid(
   img: &BinaryImage<'_>,
   anchors: &Wave4ActionsAnchors,
   all_refs: &[CodeRef],
) -> (Option<Func>, Option<u64>) {
   let desc_owners: Vec<Func> =
      owner_funcs_all(img, all_refs, &[&anchors.upload_name, &anchors.upload_doc])
         .into_iter()
         .filter(|&f| size(f) <= UPLOAD_DESC_MAX_SIZE)
         .collect();

   if desc_owners.len() == 1 {
      let desc = desc_owners[0];
      let tid_cands: BTreeSet<u64> = rip_or_addr_refs(img, desc)
         .into_iter()
         .filter(|&va| {
            !anchors.upload_name.contains(&va)
               && !anchors.upload_doc.contains(&va)
               && is_in_rodata(img, va, 16)
         })
         .collect();
      if tid_cands.len() == 1 {
         return (Some(desc), tid_cands.into_iter().next());
      }
      // Descriptor matched cleanly even if its TypeId load wasn't decoded; fall
      // back to the unique constant hit while keeping `desc` excluded from
      // handler owners.
      let fallback = (anchors.upload_typeid_const.len() == 1)
         .then(|| *anchors.upload_typeid_const.iter().next().unwrap());
      return (Some(desc), fallback);
   }

   let fallback = (anchors.upload_typeid_const.len() == 1)
      .then(|| *anchors.upload_typeid_const.iter().next().unwrap());
   (None, fallback)
}

/// Locates the `on_action::<nav::UploadFile>` handler from the registration
/// closure vtable referencing `typeid_va`.
fn locate_upload_file_handler(
   img: &BinaryImage<'_>,
   anchors: &Wave4ActionsAnchors,
   all_refs: &[CodeRef],
   desc_fn: Option<Func>,
   typeid_va: u64,
) -> Option<u64> {
   let fallback_refs;
   let refs: &[CodeRef] = if anchors.upload_typeid_const.contains(&typeid_va) {
      all_refs
   } else {
      fallback_refs = find_code_refs(img, &HashSet::from([typeid_va]));
      &fallback_refs
   };

   let mut owners = BTreeSet::new();
   for r in refs {
      if r.target_va != typeid_va {
         continue;
      }
      let Some(fr) = img.find_function(r.insn_va) else {
         continue;
      };
      let f = (fr.start, fr.end);
      if desc_fn == Some(f) || size(f) < UPLOAD_REG_MIN_SIZE {
         continue;
      }
      owners.insert(f);
   }

   let mut handlers = BTreeSet::new();
   for owner in owners {
      for vt_va in closure_vtables_in_func(img, owner, UPLOAD_VT_SIZE_RANGE) {
         let (Some(call_once_raw), Some(call_mut_raw)) = (
            vt_va.checked_add(24).and_then(|v| img.read_ptr(v)),
            vt_va.checked_add(32).and_then(|v| img.read_ptr(v)),
         ) else {
            continue;
         };
         let call_once_va = through_outlined(img, call_once_raw);
         let call_mut_va = through_outlined(img, call_mut_raw);
         let (Some(fr_co), Some(fr_cm)) = (
            img.find_function(call_once_va),
            img.find_function(call_mut_va),
         ) else {
            continue;
         };
         if fr_cm.start != call_mut_va || size((fr_cm.start, fr_cm.end)) < UPLOAD_HANDLER_MIN_SIZE {
            continue;
         }
         let co_delegates = call_once_va == call_mut_va
            || ordered_outgoing_calls_and_tails(img, (fr_co.start, fr_co.end))
               .contains(&call_mut_va);
         if co_delegates {
            handlers.insert(call_mut_va);
         }
      }
   }

   (handlers.len() == 1).then(|| *handlers.iter().next().unwrap())
}

pub(super) fn is_in_text(img: &BinaryImage<'_>, va: u64) -> bool {
   img.text.contains_va(va)
}

pub(super) fn is_in_rodata(img: &BinaryImage<'_>, va: u64, len: usize) -> bool {
   img.rodata.iter().any(|s| s.slice_at(va, len).is_some())
}

/// Finds all data vtable candidates referenced by `f` matching the Rust
/// closure/FnMut layout `[drop, size, align=8, call_once, call_mut]` where
/// `drop` is null or in `.text`, `size` is in `size_range`, and both
/// `call_once` and `call_mut` lie in `.text`.
pub(super) fn closure_vtables_in_func(
   img: &BinaryImage<'_>,
   f: Func,
   size_range: std::ops::RangeInclusive<u64>,
) -> BTreeSet<u64> {
   let mut out = BTreeSet::new();
   for target in rip_or_addr_refs(img, f) {
      if !target.is_multiple_of(8) {
         continue;
      }
      let drop_ok = match img.read_ptr(target) {
         Some(va) => is_in_text(img, va),
         None => img.read_u64(target) == Some(0),
      };
      if !drop_ok {
         continue;
      }
      let (Some(sz), Some(align), Some(call_once), Some(call_mut)) = (
         target.checked_add(8).and_then(|v| img.read_u64(v)),
         target.checked_add(16).and_then(|v| img.read_u64(v)),
         target.checked_add(24).and_then(|v| img.read_ptr(v)),
         target.checked_add(32).and_then(|v| img.read_ptr(v)),
      ) else {
         continue;
      };
      if size_range.contains(&sz)
         && align == 8
         && is_in_text(img, call_once)
         && is_in_text(img, call_mut)
      {
         out.insert(target);
      }
   }
   out
}

/// Collects all code-referenced target VAs inside `f`, including RIP-relative
/// SSE/vector loads (`movups`, `movdqa`, etc.) on x86-64.
pub(super) fn rip_or_addr_refs(img: &BinaryImage<'_>, f: Func) -> BTreeSet<u64> {
   match img.arch {
      Arch::Arm64 => {
         func_decode::decode_func(img, f.0, f.1)
            .into_iter()
            .filter_map(|s| {
               match s.op {
                  StepOp::Addr { target, .. } => Some(target),
                  _ => None,
               }
            })
            .collect()
      },
      Arch::X64 => rip_refs_x64(img, f),
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn rip_refs_x64(img: &BinaryImage<'_>, f: Func) -> BTreeSet<u64> {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };
   let Some(bytes) = img.text.slice_at(f.0, size(f) as usize) else {
      return BTreeSet::new();
   };
   Decoder::with_ip(64, bytes, f.0, DecoderOptions::NONE)
      .into_iter()
      .filter(|insn| insn.is_ip_rel_memory_operand() && insn.memory_base() == Register::RIP)
      .map(|insn| {
         let addr = insn.ip_rel_memory_address();
         if insn.mnemonic() == Mnemonic::Mov
            && insn.op0_kind() == OpKind::Register
            && insn.op1_kind() == OpKind::Memory
            && !img.relocs.is_empty()
         {
            if let Ok(idx) = img.relocs.binary_search_by_key(&addr, |r| r.va) {
               return img.relocs[idx].target_va;
            }
         }
         addr
      })
      .collect()
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn rip_refs_x64(_img: &BinaryImage<'_>, _f: Func) -> BTreeSet<u64> {
   BTreeSet::new()
}
