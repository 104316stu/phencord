//! Locates what Discord shows only to some people (Windows `x86_64`):
//! - `member_rows` draw a member of a server or group. Each copies its row at
//!   the start, and a byte of it says whether Discord shows the crown of the
//!   owner (`forceOwnerCrown`).
//! - `guild_tooltip_rva` draws the tooltip of a server. A byte of what it is
//!   given says whether Discord tells that invites are paused
//!   (`showHiddenThings`).
//! - `timeout_until_rva` and `timeout_now_rva` are what `timeout_perm_gate_rva`
//!   asks before it asks for the permission.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   composer_decode::Func,
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_part2::{
      func_calls_set,
      owner_funcs_all,
      unique_owner_all,
   },
};
use crate::{
   func_decode::{
      Step,
      StepOp,
      arg0_reg,
      arg1_reg,
      arg2_reg,
      decode_func,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
};

const GUILD_OWNER: &[u8] = b"GUILD_OWNER";
const GROUP_OWNER: &[u8] = b"GROUP_OWNER";
const ROLE_DOT: &[u8] = b"member-role-dot-";
const INVITES_PAUSED: &[u8] = b"INVITES_DISABLED_TOOLTIP";
const TOOLTIP_SORT: &[u8] = b"guild-tooltip-sort";

/// There are four on `2.0.102170`.
pub const MAX_MEMBER_ROWS: usize = 4;
/// From the id of the member to the first and last of the flags copied with it.
/// The last one is the crown.
const FLAGS: std::ops::RangeInclusive<i64> = 0x28..=CROWN_OFF;
/// From the id of the member to the byte for the crown.
pub const CROWN_OFF: i64 = 0x2E;
const MAX_USER_OFF: i64 = 0x1000;
/// In what the tooltip is given: the id of the server and the byte that says
/// whether to tell about the invites.
pub const TOOLTIP_GUILD_OFF: i64 = 0x40;
pub const TOOLTIP_PAUSED_OFF: i64 = 0x48;

/// Texts only the wanted functions name.
pub(crate) struct ServerHintAnchors {
   guild_owner:    HashSet<u64>,
   group_owner:    HashSet<u64>,
   role_dot:       HashSet<u64>,
   invites_paused: HashSet<u64>,
   tooltip_sort:   HashSet<u64>,
}

impl ServerHintAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      let is_known = img.arch == Arch::X64 && img.format == BinaryFormat::Pe;
      let find = |text: &[u8]| {
         if is_known {
            direct_and_slots(img, text)
         } else {
            HashSet::new()
         }
      };
      let mut role_dot = find(ROLE_DOT);
      // A template has the length of its text in front.
      role_dot.extend(role_dot.clone().into_iter().map(|va| va - 1));
      Self {
         guild_owner: find(GUILD_OWNER),
         group_owner: find(GROUP_OWNER),
         role_dot,
         invites_paused: find(INVITES_PAUSED),
         tooltip_sort: find(TOOLTIP_SORT),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      for texts in [
         &self.guild_owner,
         &self.group_owner,
         &self.role_dot,
         &self.invites_paused,
         &self.tooltip_sort,
      ] {
         out.extend(texts);
      }
   }
}

/// Needs `timeout_perm_gate_rva`.
pub(crate) fn populate_server_hints(
   img: &BinaryImage<'_>,
   anchors: &ServerHintAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   if img.arch != Arch::X64 || img.format != BinaryFormat::Pe {
      return;
   }
   out.member_rows = locate_member_rows(img, anchors, all_refs);
   out.guild_tooltip_rva = unique_owner_all(img, all_refs, &[
      &anchors.invites_paused,
      &anchors.tooltip_sort,
   ])
   .filter(|&f| reads_paused_byte(&decode_func(img, f.0, f.1)))
   .map(|f| img.va_to_rva(f.0));
   let gate = out
      .timeout_perm_gate_rva
      .and_then(|rva| img.find_function(img.base_va + rva))
      .and_then(|f| gate_questions(img, (f.start, f.end)));
   if let Some((until, now)) = gate {
      out.timeout_until_rva = Some(img.va_to_rva(until));
      out.timeout_now_rva = Some(img.va_to_rva(now));
   }
}

/// `row(sret; &row, ..)`, with the offset of the member's id in the row.
fn locate_member_rows(
   img: &BinaryImage<'_>,
   anchors: &ServerHintAnchors,
   all_refs: &[CodeRef],
) -> Vec<(u64, u32)> {
   let Some(crown) = unique_owner_all(img, all_refs, &[&anchors.guild_owner, &anchors.group_owner])
   else {
      return Vec::new();
   };
   let rows: Vec<_> = owner_funcs_all(img, all_refs, &[&anchors.role_dot])
      .into_iter()
      .filter(|&f| func_calls_set(img, f).contains(&crown.0))
      .filter_map(|f| {
         let off = user_off(&decode_func(img, f.0, f.1), arg1_reg(img))?;
         Some((img.va_to_rva(f.0), off))
      })
      .collect();
   // More than ever before are something else.
   if rows.len() > MAX_MEMBER_ROWS {
      return Vec::new();
   }
   rows
}

/// Finds two ids beside each other in the row, and a run of flags at the known
/// distance from them.
fn user_off(steps: &[Step], row: u8) -> Option<u32> {
   let mut ids = HashSet::new();
   let mut flags = HashSet::new();
   for step in steps {
      match step.op {
         StepOp::Call { .. } | StepOp::Ret => break,
         StepOp::Load {
            base, offset, size, ..
         } if base == row => {
            match size {
               8 => ids.insert(offset),
               1 => flags.insert(offset),
               _ => false,
            };
         },
         _ => {},
      }
   }
   let mut found = ids.iter().copied().filter(|&off| {
      (0..MAX_USER_OFF).contains(&off)
         && ids.contains(&(off + 8))
         && FLAGS.clone().all(|flag| flags.contains(&(off + flag)))
   });
   let off = found.next().filter(|_| found.next().is_none())?;
   u32::try_from(off).ok()
}

/// Whether the function reads the server and then the byte, both once.
fn reads_paused_byte(steps: &[Step]) -> bool {
   let reads = |wanted: i64, wanted_size: u8| {
      steps
         .iter()
         .enumerate()
         .filter(|(_, step)| {
            matches!(step.op, StepOp::Load { offset, size, .. }
               if offset == wanted && size == wanted_size)
         })
         .map(|(at, _)| at)
         .collect::<Vec<_>>()
   };
   let paused = reads(TOOLTIP_PAUSED_OFF, 1);
   let [paused] = paused[..] else {
      return false;
   };
   reads(TOOLTIP_GUILD_OFF, 8)
      .first()
      .is_some_and(|&guild| guild < paused)
}

/// `gate(&store, guild, user)` starts with `until(&store, guild, user) ->
/// Option<u64>` and compares it with `now()`. Returns both.
fn gate_questions(img: &BinaryImage<'_>, gate: Func) -> Option<(u64, u64)> {
   let steps = decode_func(img, gate.0, gate.1);
   let mut calls = steps.iter().enumerate().filter_map(|(at, step)| {
      match step.op {
         StepOp::Call { target } => Some((at, step.va + u64::from(step.len), target)),
         _ => None,
      }
   });
   let (at, after_until, until) = calls.next()?;
   let (_, after_now, now) = calls.next()?;
   let arguments = [arg0_reg(img), arg1_reg(img), arg2_reg(img)];
   let are_kept = steps[..at].iter().all(|step| {
      !matches!(step.op,
         StepOp::MovReg { rd: reg, .. }
         | StepOp::Load { reg, .. }
         | StepOp::MovImm { reg, .. }
         | StepOp::Addr { reg, .. } if arguments.contains(&reg))
   });
   // `cmp rax, 1; jne` and `cmp reg, rax; jbe`
   let is_some = img.text.slice_at(after_until, 5)? == [0x48, 0x83, 0xF8, 0x01, 0x75];
   let is_later = match *img.text.slice_at(after_now, 4)? {
      [0x48 | 0x49, 0x39, modrm, 0x76] => modrm & 0xF8 == 0xC0,
      _ => false,
   };
   (are_kept && is_some && is_later).then_some((until, now))
}
