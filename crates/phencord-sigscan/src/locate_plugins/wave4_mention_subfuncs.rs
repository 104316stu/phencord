//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for the three `mentionAvatars` sub-function entry points:
//! - `mention_bounds_overlay_rva` (unique callee inside the `leyline`
//!   `{}/word-splits` + `{}/link-target` pill renderer that applies `position`
//!   and `inset` via `0x2a0`-byte `StyleRefinement` copy helpers)
//! - `mention_div_children_rva` (the immediate next direct call after the
//!   bounds overlay call, pushing `Option<AnyElement>` onto `div.children`)
//! - `bind_user_mention_rva` (the `user-mention:` binder reachable at minimum
//!   call depth from the unique `message-content` + `message-text ` renderer,
//!   disambiguating across monomorphized copies such as `gift-promotions` and
//!   `discord-desktop-markup/src/chat/tree.rs`)
//! - `user_mention_vtable_rva` and `role_mention_vtable_rva` (the unique chat
//!   `message-content` `Rc<dyn Fn() -> SharedString>` closure vtables with
//!   `size == 8, align == 8` for direct capture reads)

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use super::{
   composer_decode::{
      Func,
      read_u64,
      size,
   },
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_part2::{
      owner_funcs_all,
      unique_owner_all,
   },
};
use crate::{
   func_decode::{
      self,
      StepOp,
      func_calls,
      through_outlined,
   },
   image::{
      BinaryImage,
      CodeRef,
   },
   locate::find_code_refs,
};

const WORD_SPLITS: &[u8] = b"{}/word-splits";
const LINK_TARGET: &[u8] = b"{}/link-target";
const USER_MENTION_FMT: &[u8] = b"\ruser-mention:\xc0\x00";
const USER_MENTION_PLAIN: &[u8] = b"user-mention:";
const ROLE_MENTION_FMT: &[u8] = b"\rrole-mention:\xc0\x00";
const ROLE_MENTION_PLAIN: &[u8] = b"role-mention:";
const MESSAGE_CONTENT: &[u8] = b"message-content";
const MESSAGE_TEXT: &[u8] = b"message-text ";

const OVERLAY_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x80..=0x300;
const STYLE_HELPER_MAX_SIZE: u64 = 0x80;
const STYLE_COPY_BYTES: u64 = 0x2A0;
const MIN_STYLE_COPY_HELPERS: usize = 3;
const DIV_CHILDREN_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x20..=0x100;

const CLOSURE_CAPTURE_SIZE: u64 = 8;
const CLOSURE_VTABLE_SLOTS: [u64; 3] = [0x18, 0x20, 0x28];
const BIND_MENTION_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x80..=0x600;
const MAX_BIND_BFS_DEPTH: usize = 6;
const MAX_BFS_VISITED: usize = 16_384;

/// Rodata string VAs and `(&str)` descriptor slots for `mentionAvatars`
/// sub-function locators collected before the shared code-ref scan.
pub(crate) struct Wave4MentionSubfuncAnchors {
   word_splits:        HashSet<u64>,
   link_target:        HashSet<u64>,
   user_mention_fmt:   HashSet<u64>,
   user_mention_plain: HashSet<u64>,
   role_mention_fmt:   HashSet<u64>,
   role_mention_plain: HashSet<u64>,
   message_content:    HashSet<u64>,
   message_text:       HashSet<u64>,
}

impl Wave4MentionSubfuncAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         word_splits:        direct_and_slots(img, WORD_SPLITS),
         link_target:        direct_and_slots(img, LINK_TARGET),
         user_mention_fmt:   direct_and_slots(img, USER_MENTION_FMT),
         user_mention_plain: direct_and_slots(img, USER_MENTION_PLAIN),
         role_mention_fmt:   direct_and_slots(img, ROLE_MENTION_FMT),
         role_mention_plain: direct_and_slots(img, ROLE_MENTION_PLAIN),
         message_content:    direct_and_slots(img, MESSAGE_CONTENT),
         message_text:       direct_and_slots(img, MESSAGE_TEXT),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      for set in [
         &self.word_splits,
         &self.link_target,
         &self.user_mention_fmt,
         &self.user_mention_plain,
         &self.role_mention_fmt,
         &self.role_mention_plain,
         &self.message_content,
         &self.message_text,
      ] {
         out.extend(set);
      }
   }
}

/// Populates `mention_bounds_overlay_rva`, `mention_div_children_rva`,
/// `bind_user_mention_rva`, `user_mention_vtable_rva`, and
/// `role_mention_vtable_rva` on `out`.
pub(crate) fn populate_wave4_mention_subfuncs(
   img: &BinaryImage<'_>,
   anchors: &Wave4MentionSubfuncAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   let (overlay_va, div_children_va) = locate_mention_bounds_and_children(img, anchors, all_refs);
   out.mention_bounds_overlay_rva = overlay_va.map(|va| img.va_to_rva(va));
   out.mention_div_children_rva = div_children_va.map(|va| img.va_to_rva(va));
   let root = unique_owner_all(img, all_refs, &[
      &anchors.message_content,
      &anchors.message_text,
   ])
   .map(|(s, _)| s);
   let (bind_user_va, user_vtbl_va) = locate_mention_binder_and_vtable(
      img,
      &anchors.user_mention_fmt,
      &anchors.user_mention_plain,
      root,
      all_refs,
   );
   let (_, role_vtbl_va) = locate_mention_binder_and_vtable(
      img,
      &anchors.role_mention_fmt,
      &anchors.role_mention_plain,
      root,
      all_refs,
   );
   out.bind_user_mention_rva = bind_user_va.map(|va| img.va_to_rva(va));
   out.user_mention_vtable_rva = user_vtbl_va.map(|va| img.va_to_rva(va));
   out.role_mention_vtable_rva = role_vtbl_va.map(|va| img.va_to_rva(va));
}

fn locate_mention_bounds_and_children(
   img: &BinaryImage<'_>,
   anchors: &Wave4MentionSubfuncAnchors,
   all_refs: &[CodeRef],
) -> (Option<u64>, Option<u64>) {
   let Some(owner) = unique_owner_all(img, all_refs, &[&anchors.word_splits, &anchors.link_target])
   else {
      return (None, None);
   };
   let calls: Vec<u64> = func_decode::decode_func(img, owner.0, owner.1)
      .into_iter()
      .filter_map(|s| {
         match s.op {
            StepOp::Call { target } => Some(through_outlined(img, target)),
            _ => None,
         }
      })
      .collect();

   let mut seen = HashSet::new();
   let mut overlay_matches = BTreeSet::new();
   for &dst in &calls {
      if !seen.insert(dst) {
         continue;
      }
      if is_bounds_overlay_fn(img, dst) {
         overlay_matches.insert(dst);
      }
   }
   let Some(&overlay_va) = (overlay_matches.len() == 1)
      .then(|| overlay_matches.iter().next())
      .flatten()
   else {
      return (None, None);
   };

   let sites: Vec<usize> = calls
      .iter()
      .enumerate()
      .filter_map(|(idx, &dst)| (dst == overlay_va).then_some(idx))
      .collect();
   if sites.len() != 1 {
      return (Some(overlay_va), None);
   }
   let div_children_va = calls
      .get(sites[0] + 1)
      .copied()
      .filter(|&next_va| is_div_children_fn(img, overlay_va, next_va));
   (Some(overlay_va), div_children_va)
}

fn is_bounds_overlay_fn(img: &BinaryImage<'_>, fn_va: u64) -> bool {
   let Some(fr) = img.find_function(fn_va) else {
      return false;
   };
   if fn_va != fr.start || !OVERLAY_SIZE_RANGE.contains(&size((fr.start, fr.end))) {
      return false;
   }
   let mut style_helpers = BTreeSet::new();
   for step in func_decode::decode_func(img, fr.start, fr.end) {
      let StepOp::Call { target } = step.op else {
         continue;
      };
      // Inspect the direct callee first: `through_outlined` would unwrap tiny
      // style helpers (`<= 0x20` B) that tail-call `memcpy(sret, x1, 0x2a0)`.
      for cand in [target, through_outlined(img, target)] {
         let Some(sfr) = img.find_function(cand) else {
            continue;
         };
         if cand == sfr.start
            && size((sfr.start, sfr.end)) <= STYLE_HELPER_MAX_SIZE
            && func_has_mov_imm(img, (sfr.start, sfr.end), STYLE_COPY_BYTES)
         {
            style_helpers.insert(cand);
            break;
         }
      }
   }
   style_helpers.len() >= MIN_STYLE_COPY_HELPERS
}

fn func_has_mov_imm(img: &BinaryImage<'_>, f: Func, value: u64) -> bool {
   func_decode::decode_func(img, f.0, f.1)
      .into_iter()
      .any(|s| matches!(s.op, StepOp::MovImm { value: imm, .. } if imm == value))
}

fn is_div_children_fn(img: &BinaryImage<'_>, overlay_va: u64, fn_va: u64) -> bool {
   if fn_va == overlay_va {
      return false;
   }
   let Some(fr) = img.find_function(fn_va) else {
      return false;
   };
   fn_va == fr.start
      && DIV_CHILDREN_SIZE_RANGE.contains(&size((fr.start, fr.end)))
      && !func_calls(img, fr.start, fr.end).is_empty()
}

fn locate_mention_binder_and_vtable(
   img: &BinaryImage<'_>,
   fmt_anchors: &HashSet<u64>,
   plain_anchors: &HashSet<u64>,
   root: Option<u64>,
   all_refs: &[CodeRef],
) -> (Option<u64>, Option<u64>) {
   let mut owners = owner_funcs_all(img, all_refs, &[fmt_anchors]);
   if owners.is_empty() {
      owners = owner_funcs_all(img, all_refs, &[plain_anchors]);
   }
   if owners.is_empty() {
      return (None, None);
   }
   let owner_starts: HashSet<u64> = owners.into_iter().map(|(s, _)| s).collect();
   let vtable_vas = find_closure_vtables(img, &owner_starts);
   if vtable_vas.is_empty() {
      return (None, None);
   }

   let mut candidates: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
   for r in find_code_refs(img, &vtable_vas) {
      let Some(fr) = img.find_function(r.insn_va) else {
         continue;
      };
      if BIND_MENTION_SIZE_RANGE.contains(&size((fr.start, fr.end))) {
         candidates.entry(fr.start).or_default().insert(r.target_va);
      }
   }
   if candidates.is_empty() {
      return (None, None);
   }
   let binder_va = if candidates.len() == 1 {
      candidates.keys().next().copied()
   } else {
      let Some(root_va) = root else {
         return (None, None);
      };
      let cand_keys: BTreeSet<u64> = candidates.keys().copied().collect();
      find_nearest_callee(img, root_va, &cand_keys)
   };
   let Some(binder_va) = binder_va else {
      return (None, None);
   };
   let vtbls = &candidates[&binder_va];
   let vtbl_va = (vtbls.len() == 1)
      .then(|| vtbls.iter().next().copied())
      .flatten();
   (Some(binder_va), vtbl_va)
}

fn read_ptr_fast(img: &BinaryImage<'_>, va: u64) -> Option<u64> {
   if !img.relocs.is_empty() {
      if let Ok(idx) = img.relocs.binary_search_by_key(&va, |r| r.va) {
         return Some(img.relocs[idx].target_va);
      }
   }
   img.decode_pointer(read_u64(img, va)?)
}

fn find_closure_vtables(img: &BinaryImage<'_>, owner_starts: &HashSet<u64>) -> HashSet<u64> {
   let mut out = HashSet::new();
   let mut check_slot = |slot_va: u64| {
      for back in CLOSURE_VTABLE_SLOTS {
         if let Some(base) = slot_va.checked_sub(back) {
            if is_closure_vtable(img, base, owner_starts) {
               out.insert(base);
            }
         }
      }
   };

   for sec in img.data.iter().chain(img.rodata.iter()) {
      let align_pad = ((8 - (sec.va % 8)) % 8) as usize;
      let bytes = sec.bytes;
      let mut off = align_pad;
      while off + 8 <= bytes.len() {
         let raw = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
         if let Some(decoded) = img.decode_pointer(raw) {
            if owner_starts.contains(&decoded) {
               check_slot(sec.va + off as u64);
            }
         }
         off += 8;
      }
   }

   for rel in &img.relocs {
      if rel.va.is_multiple_of(8) && owner_starts.contains(&rel.target_va) {
         check_slot(rel.va);
      }
   }
   out
}

fn is_closure_vtable(img: &BinaryImage<'_>, base: u64, owner_starts: &HashSet<u64>) -> bool {
   if !base.is_multiple_of(8) {
      return false;
   }
   let (
      Some(raw_drop),
      Some(drop_fn),
      Some(obj_size),
      Some(align),
      Some(call_once),
      Some(call_mut),
   ) = (
      read_u64(img, base),
      read_ptr_fast(img, base),
      base.checked_add(8).and_then(|v| read_u64(img, v)),
      base.checked_add(16).and_then(|v| read_u64(img, v)),
      base.checked_add(24).and_then(|v| read_ptr_fast(img, v)),
      base.checked_add(32).and_then(|v| read_ptr_fast(img, v)),
   )
   else {
      return false;
   };
   let text_lo = img.text.va;
   let text_hi = text_lo.saturating_add(img.text.bytes.len() as u64);
   let in_text = |va: u64| va >= text_lo && va < text_hi;
   let call_fn = base.checked_add(40).and_then(|v| read_ptr_fast(img, v));
   // On Mach-O `DYLD_CHAINED_PTR_64_OFFSET`, a raw 0 slot decodes to
   // `text_base`, so test the raw word for a null `drop_in_place` entry.
   (raw_drop == 0 || drop_fn == 0 || in_text(drop_fn))
      && obj_size == CLOSURE_CAPTURE_SIZE
      && align == 8
      && in_text(call_once)
      && in_text(call_mut)
      && (owner_starts.contains(&call_once)
         || owner_starts.contains(&call_mut)
         || call_fn.is_some_and(|c| owner_starts.contains(&c)))
}

fn find_nearest_callee(
   img: &BinaryImage<'_>,
   root: u64,
   candidates: &BTreeSet<u64>,
) -> Option<u64> {
   let mut visited = HashSet::from([root]);
   let mut frontier = vec![root];
   for depth in 0..=MAX_BIND_BFS_DEPTH {
      let mut hits = BTreeSet::new();
      for &va in &frontier {
         if candidates.contains(&va) {
            hits.insert(va);
         }
      }
      if !hits.is_empty() {
         return (hits.len() == 1).then(|| hits.into_iter().next()).flatten();
      }
      if depth == MAX_BIND_BFS_DEPTH {
         break;
      }
      let mut next_frontier = Vec::new();
      for &fn_va in &frontier {
         let Some(fr) = img.find_function(fn_va) else {
            continue;
         };
         for (_, dst) in func_calls(img, fr.start, fr.end) {
            if visited.len() >= MAX_BFS_VISITED {
               break;
            }
            if img.find_function(dst).is_some() && visited.insert(dst) {
               next_frontier.push(dst);
            }
         }
      }
      if next_frontier.is_empty() {
         break;
      }
      frontier = next_frontier;
   }
   None
}
