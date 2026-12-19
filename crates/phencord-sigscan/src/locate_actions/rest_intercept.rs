//! Zero-RVA cross-platform locator for `libdiscord_http`'s `RequestFuture`
//! vtable, `drop`, `poll`, `inner_attempt_poll`, and outer state layout.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashMap,
};

use super::{
   Func,
   Funcs,
   rest::resolved_calls,
   rest_route::is_box_request_future,
   shapes::{
      has_normal_return,
      only,
      size,
   },
};
use crate::{
   func_decode::{
      self,
      Step,
      StepOp,
      is_stack_reg,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
   },
};

const POLL_PENDING_TAG: u64 = u64::MAX - 1;
const POLL_ERR_TAG: u64 = u64::MAX;
const MIN_FUTURE_SIZE: u64 = 0x1000;
const MAX_FUTURE_SIZE: u64 = 0x4000;
const EXPECTED_FUTURE_ALIGN: u64 = 8;
const MIN_POLL_FN_SIZE: u64 = 0x400;
const MIN_INNER_ATTEMPT_SIZE: u64 = 0x800;
const DROP_STATE_SCAN_STEPS: usize = 80;
const POLL_STATE_SCAN_STEPS: usize = 96;

#[derive(Default)]
pub(super) struct RestInterceptSigs {
   pub(super) box_request_future_rva:    Option<u64>,
   pub(super) request_future_vtable_rva: Option<u64>,
   pub(super) request_future_drop_rva:   Option<u64>,
   pub(super) request_future_poll_rva:   Option<u64>,
   pub(super) inner_attempt_poll_rva:    Option<u64>,
   pub(super) request_future_size:       Option<u64>,
   pub(super) request_future_align:      Option<u64>,
   pub(super) request_future_state_off:  Option<u64>,
}

/// Locates `RequestFuture` interception hooks and layout with strict
/// fail-closed validation across Mach-O, PE, and ELF.
pub(super) fn locate_rest_intercept(
   img: &BinaryImage<'_>,
   box_request_future_va: Option<u64>,
   request_rva: Option<u64>,
   alloc_rva: Option<u64>,
   method_table_funcs: &Funcs,
) -> RestInterceptSigs {
   let Some(box_va) =
      resolve_box_request_future_va(img, box_request_future_va, request_rva, alloc_rva)
   else {
      return RestInterceptSigs::default();
   };
   let box_steps = func_decode::decode_func_at(img, box_va);
   let Some(expected_size) = extract_expected_size(&box_steps) else {
      return RestInterceptSigs::default();
   };
   let Some((vt_va, drop_va, poll_va)) = resolve_vtable(img, &box_steps, expected_size) else {
      return RestInterceptSigs::default();
   };
   let Some(expected_state_off) = expected_size.checked_sub(8) else {
      return RestInterceptSigs::default();
   };
   let (Some(drop_range), Some(poll_range)) =
      (img.find_function(drop_va), img.find_function(poll_va))
   else {
      return RestInterceptSigs::default();
   };
   if drop_range.start != drop_va || poll_range.start != poll_va {
      return RestInterceptSigs::default();
   }
   let drop_fn = (drop_range.start, drop_range.end);
   let poll_fn = (poll_range.start, poll_range.end);
   if size(poll_fn) < MIN_POLL_FN_SIZE || !has_normal_return(img, poll_fn) {
      return RestInterceptSigs::default();
   }

   let drop_steps = func_decode::decode_func(img, drop_fn.0, drop_fn.1);
   let poll_steps = func_decode::decode_func(img, poll_fn.0, poll_fn.1);
   if !reads_state_off(img, &drop_steps, DROP_STATE_SCAN_STEPS, expected_state_off)
      || !reads_state_off(img, &poll_steps, POLL_STATE_SCAN_STEPS, expected_state_off)
   {
      return RestInterceptSigs::default();
   }
   if !has_poll_result_tags(img, poll_fn, &poll_steps) {
      return RestInterceptSigs::default();
   }

   let inner_attempt_poll_rva = locate_inner_attempt_poll(img, poll_fn, method_table_funcs);
   RestInterceptSigs {
      box_request_future_rva: Some(img.va_to_rva(box_va)),
      request_future_vtable_rva: Some(img.va_to_rva(vt_va)),
      request_future_drop_rva: Some(img.va_to_rva(drop_va)),
      request_future_poll_rva: Some(img.va_to_rva(poll_va)),
      inner_attempt_poll_rva,
      request_future_size: Some(expected_size),
      request_future_align: Some(EXPECTED_FUTURE_ALIGN),
      request_future_state_off: Some(expected_state_off),
   }
}

fn resolve_box_request_future_va(
   img: &BinaryImage<'_>,
   box_request_future_va: Option<u64>,
   request_rva: Option<u64>,
   alloc_rva: Option<u64>,
) -> Option<u64> {
   if let Some(va) = box_request_future_va {
      return Some(va);
   }
   let req_va = img.base_va.wrapping_add(request_rva?);
   let alloc_va = img.base_va.wrapping_add(alloc_rva?);
   let req_range = img.find_function(req_va)?;
   let hits: BTreeSet<u64> = resolved_calls(img, (req_range.start, req_range.end))
      .into_iter()
      .filter(|&c| is_box_request_future(img, c, alloc_va))
      .collect();
   only(hits)
}

fn extract_expected_size(box_steps: &[Step]) -> Option<u64> {
   let sizes: BTreeSet<u64> = box_steps
      .iter()
      .filter_map(|s| {
         match s.op {
            StepOp::MovImm { value, .. }
               if (MIN_FUTURE_SIZE..=MAX_FUTURE_SIZE).contains(&value)
                  && value.is_multiple_of(8) =>
            {
               Some(value)
            },
            _ => None,
         }
      })
      .collect();
   only(sizes)
}

fn resolve_vtable(
   img: &BinaryImage<'_>,
   box_steps: &[Step],
   expected_size: u64,
) -> Option<(u64, u64, u64)> {
   let addrs: BTreeSet<u64> = box_steps
      .iter()
      .filter_map(|s| {
         match s.op {
            StepOp::Addr { target, .. } => Some(target),
            _ => None,
         }
      })
      .collect();
   let mut candidates = Vec::new();
   for vt in addrs {
      if img.text.contains_va(vt) || !vt.is_multiple_of(8) || img.read_va(vt, 32).is_none() {
         continue;
      }
      let (Some(size_slot), Some(align_slot), Some(poll_slot)) = (
         vt.checked_add(0x08),
         vt.checked_add(0x10),
         vt.checked_add(0x18),
      ) else {
         continue;
      };
      if img.read_u64(size_slot) != Some(expected_size) {
         continue;
      }
      if img.read_u64(align_slot) != Some(EXPECTED_FUTURE_ALIGN) {
         continue;
      }
      let (Some(drop_raw), Some(poll_raw)) = (img.read_ptr(vt), img.read_ptr(poll_slot)) else {
         continue;
      };
      let (Some(drop_va), Some(poll_va)) = (
         resolve_vtable_entry(img, drop_raw),
         resolve_vtable_entry(img, poll_raw),
      ) else {
         continue;
      };
      if poll_va == drop_va {
         continue;
      }
      candidates.push((vt, drop_va, poll_va));
   }
   only(candidates)
}

/// Resolves a vtable function slot to a verified function entry VA, following
/// only single-instruction entry thunks (`<= 32` bytes, first instruction is
/// an external unconditional jump) and never intra-function jumps.
fn resolve_vtable_entry(img: &BinaryImage<'_>, mut va: u64) -> Option<u64> {
   for _ in 0..3 {
      let r = img.find_function(va)?;
      if r.start != va || !img.text.contains_va(va) {
         return None;
      }
      let len = size((r.start, r.end));
      if len == 0 {
         return None;
      }
      if len > 32 {
         return Some(va);
      }
      let steps = func_decode::decode_func(img, r.start, r.end);
      match steps.first().map(|s| s.op) {
         Some(StepOp::Jump { target }) => {
            if target == va || (r.start..r.end).contains(&target) {
               return None;
            }
            va = target;
         },
         _ => return Some(va),
      }
   }
   let r = img.find_function(va)?;
   (r.start == va && img.text.contains_va(va)).then_some(va)
}

/// Whether an x64 prologue establishes `rbp` (reg 5) as a frame pointer from
/// `rsp` (reg 4).
fn uses_rbp_fp(img: &BinaryImage<'_>, steps: &[Step]) -> bool {
   img.arch == Arch::X64
      && steps.iter().take(16).any(|s| {
         matches!(
            s.op,
            StepOp::MovReg { rd: 5, rm: 4 } | StepOp::AddImm { rd: 5, rn: 4, .. }
         )
      })
}

fn reads_state_off(
   img: &BinaryImage<'_>,
   steps: &[Step],
   limit: usize,
   expected_state_off: u64,
) -> bool {
   let has_fp = uses_rbp_fp(img, steps);
   let is_local_stack = |reg: u8| {
      match img.arch {
         Arch::Arm64 => is_stack_reg(Arch::Arm64, reg),
         Arch::X64 => reg == 4 || (has_fp && reg == 5),
      }
   };
   let window = &steps[..steps.len().min(limit)];
   let off_i64 = expected_state_off as i64;
   let page_part = (expected_state_off & !0xFFF) as i64;
   let mut reg_off = [Some(0i64); 32];
   for (r, slot) in reg_off.iter_mut().enumerate() {
      if is_local_stack(r as u8) {
         *slot = None;
      }
   }

   for s in window {
      match s.op {
         StepOp::Load {
            reg,
            base,
            offset,
            size: 1,
         } => {
            if !is_local_stack(base) {
               let eff = if (base as usize) < 32 {
                  reg_off[base as usize].map_or(Some(offset), |b| b.checked_add(offset))
               } else {
                  Some(offset)
               };
               if eff == Some(off_i64) {
                  return true;
               }
            }
            if (reg as usize) < 32 {
               reg_off[reg as usize] = None;
            }
         },
         StepOp::Load { reg, .. } | StepOp::Addr { reg, .. } => {
            if (reg as usize) < 32 {
               reg_off[reg as usize] = None;
            }
         },
         StepOp::PreIdxLoad { base, .. } => {
            if (base as usize) < 32 {
               reg_off[base as usize] = None;
            }
         },
         StepOp::MovImm { reg, value } => {
            if img.arch == Arch::Arm64 && value == expected_state_off {
               return true;
            }
            if (reg as usize) < 32 {
               reg_off[reg as usize] = None;
            }
         },
         StepOp::AddImm { rd, rn, imm } => {
            if (rd as usize) < 32 {
               reg_off[rd as usize] = if is_local_stack(rn) {
                  None
               } else if let Some(b) = (rn as usize)
                  .lt(&32)
                  .then(|| reg_off[rn as usize])
                  .flatten()
               {
                  b.checked_add(imm)
               } else if (img.arch == Arch::Arm64 && imm == page_part) || imm == off_i64 {
                  Some(imm)
               } else {
                  None
               };
            }
         },
         StepOp::MovReg { rd, rm } => {
            if (rd as usize) < 32 {
               reg_off[rd as usize] = if is_local_stack(rm) || (rm as usize) >= 32 {
                  None
               } else {
                  reg_off[rm as usize]
               };
            }
         },
         StepOp::Call { .. } => {
            let clobbered: &[usize] = match (img.arch, img.format) {
               (Arch::Arm64, _) => {
                  &[
                     0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
                  ]
               },
               (Arch::X64, BinaryFormat::Pe) => &[0, 1, 2, 8, 9, 10, 11],
               (Arch::X64, _) => &[0, 1, 2, 6, 7, 8, 9, 10, 11],
            };
            for &r in clobbered {
               reg_off[r] = None;
            }
         },
         _ => {},
      }
   }
   false
}

fn has_poll_result_tags(img: &BinaryImage<'_>, poll_fn: Func, poll_steps: &[Step]) -> bool {
   let mut seen_pending = false;
   let mut seen_err = false;
   for s in poll_steps {
      match s.op {
         StepOp::MovImm { value, .. }
         | StepOp::Store {
            size: 8,
            imm: Some(value),
            ..
         } => {
            if value == POLL_PENDING_TAG {
               seen_pending = true;
            } else if value == POLL_ERR_TAG {
               seen_err = true;
            }
         },
         _ => {},
      }
      if seen_pending && seen_err {
         return true;
      }
   }

   let Some(bytes) = img.text.slice_at(poll_fn.0, size(poll_fn) as usize) else {
      return false;
   };
   match img.arch {
      Arch::Arm64 => {
         for chunk in bytes.as_chunks::<4>().0 {
            let word = u32::from_le_bytes(*chunk);
            if (word & 0xFFFF_FC1F) == 0xB100_081F {
               seen_pending = true;
            } else if (word & 0xFFFF_FC1F) == 0xB100_041F {
               seen_err = true;
            }
         }
      },
      Arch::X64 => {
         func_decode::scan_x64_cmp_imm64(poll_fn.0, bytes, |imm| {
            if imm == -2 {
               seen_pending = true;
            } else if imm == -1 {
               seen_err = true;
            }
         });
      },
   }
   seen_pending && seen_err
}

fn locate_inner_attempt_poll(
   img: &BinaryImage<'_>,
   poll_fn: Func,
   method_table_funcs: &Funcs,
) -> Option<u64> {
   let mut freq = HashMap::<u64, usize>::new();
   for c in resolved_calls(img, poll_fn) {
      *freq.entry(c).or_insert(0) += 1;
   }
   let primary: BTreeSet<u64> = freq
      .iter()
      .filter(|(&c, &n)| {
         n >= 3
            && img
               .find_function(c)
               .is_some_and(|r| r.start == c && method_table_funcs.contains(&(r.start, r.end)))
      })
      .map(|(&c, _)| c)
      .collect();
   if !primary.is_empty() {
      return only(primary).map(|va| img.va_to_rva(va));
   }

   let fallback: BTreeSet<u64> = freq
      .iter()
      .filter(|(&c, &n)| {
         n >= 3
            && img.find_function(c).is_some_and(|r| {
               r.start == c
                  && size((r.start, r.end)) >= MIN_INNER_ATTEMPT_SIZE
                  && refs_http_method_prefix(img, r.start, r.end)
            })
      })
      .map(|(&c, _)| c)
      .collect();
   only(fallback).map(|va| img.va_to_rva(va))
}

fn refs_http_method_prefix(img: &BinaryImage<'_>, start: u64, end: u64) -> bool {
   func_decode::decode_func(img, start, end)
      .into_iter()
      .any(|s| {
         let StepOp::Addr { target, .. } = s.op else {
            return false;
         };
         !img.text.contains_va(target)
            && img
               .read_va(target, 7)
               .is_some_and(|b| b == b"OPTIONS" || b == b"CONNECT")
      })
}
