//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) locators of
//! the server channel list (`showHiddenChannels`):
//! - `channel_list_memo_rva` hands out the finished rows of a server, from its
//!   cache while nothing has changed
//! - `channel_list_rows_rva` builds these rows
//! - `channel_access_rva` answers the permissions of the signed-in account in
//!   one channel
//!
//! All three resolve together or not at all: showing the hidden rows needs the
//! last two, and without the first one the finished list would stay as it was
//! until the next minute. What makes Discord ask for the list right after the
//! plugin was switched is in `channel_list_refresh`, what keeps the page of a
//! hidden channel open is in `channel_page`. These may be missing.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeSet,
      HashSet,
   },
   ops::Range,
};

use super::{
   channel_list_refresh::{
      ListRefreshAnchors,
      locate_announce_games,
      locate_list_update,
   },
   channel_page::{
      ChannelPageAnchors,
      locate_leaves_channel,
   },
   composer_decode::{
      Func,
      size,
   },
   find_location_slots_by_suffix,
   wave3::Wave3HookSigs,
   wave3b_part2::{
      owner_funcs_all,
      unique_owner_all,
   },
   wave4_muted_badge::{
      caller_funcs_through_thunks,
      has_u32_imm_wide,
      outgoing_calls_and_tails,
   },
};
use crate::{
   func_decode::{
      StepOp,
      arg1_reg,
      decode_func,
   },
   image::{
      BinaryImage,
      CodeRef,
   },
};

/// Source files named by the panics of the functions wanted here. A Windows
/// build writes `src\guild_memo.rs`, so only the crate root keeps its
/// directory.
const SIDEBAR_SELECTORS_RS: &[u8] = b"sidebar_selectors.rs";
const GUILD_MEMO_RS: &[u8] = b"guild_memo.rs";
const CHANNELS_LIB_RS: &[u8] = b"crates/channels/src/lib.rs";

/// Channel kinds that answer with a fixed set of permissions: direct messages,
/// group chats and their threads (`1 << 1 | 1 << 3 | 1 << 18`).
const PRIVATE_KINDS_IMM: u32 = 0x4_000A;
/// Those fixed permissions.
const PRIVATE_ACCESS_IMM: u32 = 0x31_8E40;
/// `VIEW_CHANNEL | READ_MESSAGE_HISTORY`, what a guild preview may do.
const PREVIEW_ACCESS_IMM: u32 = 0x1_0400;

/// Fields of Discord's channel record. The scanner takes the permission answer
/// only while it reads all of them there.
pub const CHANNEL_GUILD_OFF: usize = 0x00;
pub const CHANNEL_ID_OFF: usize = 0x58;
pub const CHANNEL_FLAGS_OFF: usize = 0x88;
pub const CHANNEL_KIND_OFF: usize = 0xBC;

/// `0x120..=0x150` on `2.0.102043`. The only caller takes `0x1D0` and more, and
/// other arguments: with the wrapper inlined it must not pass for it.
const MEMO_WRAPPER_MAX_SIZE: u64 = 0x180;
const CHANNEL_ACCESS_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x100..=0x800;
/// Calls between the memo wrapper and the row builder (3 on `2.0.102043`).
const ROWS_MAX_DEPTH: usize = 6;
/// Calls between the row builder and the permission answer (3 or 4 on
/// `2.0.102043`).
const ACCESS_MAX_DEPTH: usize = 6;
/// Functions looked at by one search. Real ones need a few hundred.
const MAX_VISITED: usize = 20_000;

/// `core::panic::Location` slots of the source files above.
pub(crate) struct ChannelListAnchors {
   sidebar_selectors: HashSet<u64>,
   guild_memo:        HashSet<u64>,
   channels_lib:      HashSet<u64>,
   refresh:           ListRefreshAnchors,
   page:              ChannelPageAnchors,
}

impl ChannelListAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         sidebar_selectors: find_location_slots_by_suffix(img, SIDEBAR_SELECTORS_RS),
         guild_memo:        find_location_slots_by_suffix(img, GUILD_MEMO_RS),
         channels_lib:      find_location_slots_by_suffix(img, CHANNELS_LIB_RS),
         refresh:           ListRefreshAnchors::collect(img),
         page:              ChannelPageAnchors::collect(img),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.sidebar_selectors);
      out.extend(&self.guild_memo);
      out.extend(&self.channels_lib);
      self.refresh.extend_targets(out);
      self.page.extend_targets(out);
   }
}

/// Fills the channel list addresses of `out` when the first three of them
/// resolve uniquely.
pub(crate) fn populate_channel_list(
   img: &BinaryImage<'_>,
   anchors: &ChannelListAnchors,
   all_refs: &[CodeRef],
   out: &mut Wave3HookSigs,
) {
   let Some((memo, rows, access)) = locate_channel_list(img, anchors, all_refs) else {
      return;
   };
   let rva = |f: Func| img.va_to_rva(f.0);
   out.channel_list_memo_rva = Some(rva(memo));
   out.channel_list_rows_rva = Some(rva(rows));
   out.channel_access_rva = Some(rva(access));
   out.channel_list_update_rva = locate_list_update(img, &anchors.refresh, all_refs, memo).map(rva);
   out.announce_games_rva = locate_announce_games(img, &anchors.refresh, all_refs).map(rva);
   out.leaves_channel_rva = locate_leaves_channel(img, &anchors.page, all_refs).map(rva);
}

fn locate_channel_list(
   img: &BinaryImage<'_>,
   anchors: &ChannelListAnchors,
   all_refs: &[CodeRef],
) -> Option<(Func, Func, Func)> {
   // The cache of the channel list is the only function of both files. It is
   // generic, its caller is where the list asks for the rows.
   let cache = unique_owner_all(img, all_refs, &[
      &anchors.sidebar_selectors,
      &anchors.guild_memo,
   ])?;
   let memo = unique(caller_funcs_through_thunks(img, cache.0))?;
   if size(memo) > MEMO_WRAPPER_MAX_SIZE {
      return None;
   }
   let row_builders: HashSet<u64> = owner_funcs_all(img, all_refs, &[&anchors.channels_lib])
      .into_iter()
      .map(|f| f.0)
      .collect();
   // The wrapper also builds the rows itself while the cache may not be used,
   // which is the short way to the row builder.
   let rows = nearest_callee(img, memo, Some(cache.0), ROWS_MAX_DEPTH, |f| {
      row_builders.contains(&f.0)
   })?;
   let access = nearest_callee(img, rows, None, ACCESS_MAX_DEPTH, |f| {
      is_channel_access(img, f)
   })?;
   Some((memo, rows, access))
}

fn is_channel_access(img: &BinaryImage<'_>, f: Func) -> bool {
   CHANNEL_ACCESS_SIZE_RANGE.contains(&size(f))
      && [PRIVATE_KINDS_IMM, PRIVATE_ACCESS_IMM, PREVIEW_ACCESS_IMM]
         .into_iter()
         .all(|imm| has_u32_imm_wide(img, f, imm))
      && reads_channel_record(img, f)
}

/// The channel comes as the second argument, its fields are read before the
/// first call.
fn reads_channel_record(img: &BinaryImage<'_>, f: Func) -> bool {
   let channel = arg1_reg(img);
   let read: Vec<Range<usize>> = decode_func(img, f.0, f.1)
      .into_iter()
      .take_while(|step| !matches!(step.op, StepOp::Call { .. }))
      .filter_map(|step| {
         match step.op {
            StepOp::Load {
               base, offset, size, ..
            } if base == channel => {
               let start = usize::try_from(offset).ok()?;
               Some(start..start + usize::from(size))
            },
            _ => None,
         }
      })
      .collect();
   // Only one bit of the flags is asked for, a load of its byte is enough.
   let flag = CHANNEL_FLAGS_OFF + 1;
   read.contains(&(CHANNEL_ID_OFF..CHANNEL_ID_OFF + 8))
      && read.contains(&(CHANNEL_KIND_OFF..CHANNEL_KIND_OFF + 2))
      && read.iter().any(|field| field.start == CHANNEL_GUILD_OFF)
      && read.iter().any(|field| field.contains(&flag))
}

/// Searches the calls of `root` level by level and returns the wanted function
/// of the first level that has one. `None` when that level has several.
fn nearest_callee(
   img: &BinaryImage<'_>,
   root: Func,
   skip: Option<u64>,
   max_depth: usize,
   wanted: impl Fn(Func) -> bool,
) -> Option<Func> {
   let mut seen: HashSet<u64> = skip.into_iter().chain([root.0]).collect();
   let mut level = vec![root];
   for _ in 0..max_depth {
      let mut next = Vec::new();
      for f in level {
         for callee in outgoing_calls_and_tails(img, f) {
            let Some(fr) = img.find_function(callee) else {
               continue;
            };
            if fr.start == callee && seen.insert(callee) {
               next.push((fr.start, fr.end));
            }
         }
      }
      let found: BTreeSet<Func> = next.iter().copied().filter(|&f| wanted(f)).collect();
      if !found.is_empty() {
         return unique(found);
      }
      if next.is_empty() || seen.len() > MAX_VISITED {
         return None;
      }
      level = next;
   }
   None
}

pub(super) fn unique(found: BTreeSet<Func>) -> Option<Func> {
   (found.len() == 1)
      .then(|| found.into_iter().next())
      .flatten()
}
