//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) locators of
//! what makes a change of the channel list show at once (`showHiddenChannels`).
//! A worker of Discord keeps the finished lists and looks at them only after
//! something changed in the client, or once a minute:
//! - `channel_list_update_rva` brings one such list up to date, its last
//!   argument makes it build the list anew
//! - `announce_games_rva` says that the pictures of some games changed. With no
//!   game named nothing changes, but the worker looks at its lists

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use super::{
   channel_list::unique,
   composer_decode::{
      Func,
      size,
   },
   find_location_slots_by_suffix,
   wave3b_part2::owner_funcs_all,
   wave4_muted_badge::outgoing_calls_and_tails,
};
use crate::{
   func_decode::{
      StepOp,
      arg0_reg,
      arg1_reg,
      arg2_reg,
      decode_func,
      find_callers,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

const LIST_HUB_RS: &[u8] = b"list_hub.rs";
const GAME_ART_RS: &[u8] = b"game_art.rs";

/// The updates of all kinds of lists took `0x104..=0x13A` bytes on
/// `2.0.102043`, their registration in the same file `0x528` and more.
const LIST_UPDATE_MAX_SIZE: u64 = 0x200;
/// `0x76..=0xA0` on `2.0.102043`.
const ANNOUNCE_MAX_SIZE: u64 = 0x100;
/// Calls between the update and the cache of the channel list (6 on
/// `2.0.102043`).
const UPDATE_MAX_DEPTH: usize = 9;
/// Callers looked at per level. Real ones are one or two.
const MAX_CALLERS: usize = 64;
/// Functions of `game_art.rs` that announce their games (5 or more on
/// `2.0.102043`).
const MIN_ANNOUNCING: usize = 3;
/// The tag of a change that has no data of its own, stored where another kind
/// of change keeps the capacity of a vector.
const NO_DATA_TAG: u64 = 1 << 63 | 1;

/// `core::panic::Location` slots of the source files above.
pub(crate) struct ListRefreshAnchors {
   list_hub: HashSet<u64>,
   game_art: HashSet<u64>,
}

impl ListRefreshAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         list_hub: find_location_slots_by_suffix(img, LIST_HUB_RS),
         game_art: find_location_slots_by_suffix(img, GAME_ART_RS),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.list_hub);
      out.extend(&self.game_art);
   }
}

/// The update of the list whose rows come from `cache`, the function that hands
/// out the finished rows. Every kind of list has its own copy of the update.
pub(super) fn locate_list_update(
   img: &BinaryImage<'_>,
   anchors: &ListRefreshAnchors,
   all_refs: &[CodeRef],
   cache: Func,
) -> Option<Func> {
   let updates: HashSet<u64> = owner_funcs_all(img, all_refs, &[&anchors.list_hub])
      .into_iter()
      .filter(|&f| size(f) <= LIST_UPDATE_MAX_SIZE && keeps_update_args(img, f))
      .map(|f| f.0)
      .collect();
   if updates.is_empty() {
      return None;
   }
   let mut seen = HashSet::from([cache.0]);
   let mut level = seen.clone();
   for _ in 0..UPDATE_MAX_DEPTH {
      let callers: BTreeSet<Func> = find_callers(img, &level)
         .into_iter()
         .filter_map(|(site, _)| img.find_function(site))
         .map(|f| (f.start, f.end))
         .filter(|f| seen.insert(f.0))
         .collect();
      if callers.iter().any(|f| updates.contains(&f.0)) {
         return unique(
            callers
               .into_iter()
               .filter(|f| updates.contains(&f.0))
               .collect(),
         );
      }
      if callers.is_empty() || callers.len() > MAX_CALLERS {
         return None;
      }
      level = callers.into_iter().map(|f| f.0).collect();
   }
   None
}

/// `update(&mut self, &client, force)`: asks the client for the time first and
/// keeps `force` for later.
fn keeps_update_args(img: &BinaryImage<'_>, f: Func) -> bool {
   let (first, client, force) = (arg0_reg(img), arg1_reg(img), arg2_reg(img));
   let (mut asks_client, mut keeps_force) = (false, false);
   for step in decode_func(img, f.0, f.1) {
      match step.op {
         StepOp::MovReg { rd, rm } if rd == first && rm == client => asks_client = true,
         StepOp::MovReg { rm, .. } if rm == force => keeps_force = true,
         StepOp::Call { .. } => return asks_client && keeps_force,
         _ => {},
      }
   }
   false
}

/// `announce(&client, ids, len)`, the small function several others of
/// `game_art.rs` end with.
pub(super) fn locate_announce_games(
   img: &BinaryImage<'_>,
   anchors: &ListRefreshAnchors,
   all_refs: &[CodeRef],
) -> Option<Func> {
   let mut callers: BTreeMap<u64, usize> = BTreeMap::new();
   for f in owner_funcs_all(img, all_refs, &[&anchors.game_art]) {
      for callee in outgoing_calls_and_tails(img, f) {
         *callers.entry(callee).or_default() += 1;
      }
   }
   unique(
      callers
         .into_iter()
         .filter(|&(_, n)| n >= MIN_ANNOUNCING)
         .filter_map(|(callee, _)| img.find_function(callee).filter(|f| f.start == callee))
         .map(|f| (f.start, f.end))
         .filter(|&f| is_announce(img, f))
         .collect(),
   )
}

fn is_announce(img: &BinaryImage<'_>, f: Func) -> bool {
   if size(f) > ANNOUNCE_MAX_SIZE {
      return false;
   }
   let Some(code) = img.text.slice_at(f.0, size(f) as usize) else {
      return false;
   };
   match img.arch {
      Arch::Arm64 => is_announce_arm64(img, f.0, code),
      Arch::X64 => is_announce_x64(img, f.0, code),
   }
}

/// Finds the end of a slice of ids in the last two arguments and
/// [`NO_DATA_TAG`], made in a register or loaded with its neighbour.
fn is_announce_arm64(img: &BinaryImage<'_>, start: u64, code: &[u8]) -> bool {
   let (mut slice_end, mut tag) = (false, false);
   let mut pages = [None::<u64>; 32];
   for (i, word) in code.as_chunks::<4>().0.iter().enumerate() {
      let word = u32::from_le_bytes(*word);
      let (rd, rn) = ((word & 31) as usize, (word >> 5 & 31) as usize);
      // add xd, x1, x2, lsl #3
      slice_end |= word & !31 == 0x8B02_0C20;
      if word & !31 == 0xB241_07E0 {
         // orr xd, xzr, #0x8000000000000001
         tag = true;
      } else if word & 0x9F00_0000 == 0x9000_0000 {
         // adrp xd, page
         let pc = start + 4 * i as u64;
         let page = (word >> 29 & 3) as i64 | ((word as i32) << 8 >> 13 << 2) as i64;
         pages[rd] = Some((pc & !0xFFF).wrapping_add_signed(page << 12));
      } else if word & 0xFFC0_0000 == 0x3DC0_0000 {
         // ldr qd, [xn, #imm12 * 16]
         tag |= pages[rn].is_some_and(|page| {
            img.read_u64(page + u64::from(word >> 10 & 0xFFF) * 16 + 8) == Some(NO_DATA_TAG)
         });
      }
   }
   slice_end && tag
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn is_announce_x64(img: &BinaryImage<'_>, start: u64, code: &[u8]) -> bool {
   use iced_x86::{
      Decoder,
      DecoderOptions,
      Mnemonic,
      OpKind,
      Register,
   };

   use crate::image::BinaryFormat;

   let (ids, len) = if img.format == BinaryFormat::Pe {
      (Register::RDX, Register::R8)
   } else {
      (Register::RSI, Register::RDX)
   };
   let (mut slice_end, mut tag) = (false, false);
   for insn in Decoder::with_ip(64, code, start, DecoderOptions::NONE) {
      match insn.mnemonic() {
         Mnemonic::Lea => {
            slice_end |= insn.memory_base() == ids
               && insn.memory_index() == len
               && insn.memory_index_scale() == 8
               && insn.memory_displacement64() == 0;
         },
         Mnemonic::Mov => {
            tag |= insn.op1_kind() == OpKind::Immediate64 && insn.immediate64() == NO_DATA_TAG;
         },
         _ => {},
      }
   }
   slice_end && tag
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
fn is_announce_x64(_img: &BinaryImage<'_>, _start: u64, _code: &[u8]) -> bool {
   false
}
