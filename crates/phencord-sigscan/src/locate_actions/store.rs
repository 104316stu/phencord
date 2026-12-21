//! Line-number-free locators for Discord Phoenix `State` store read
//! lock/unlock, user/channel/guild getters, and `State` map field offsets.

#[path = "store_offsets.rs"] mod offsets;

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use super::{
   Func,
   Funcs,
   find_location_slots_by_file,
   rest::resolved_calls,
   shapes::{
      batch_callers,
      has_normal_return,
      only,
      size,
   },
};
use crate::{
   func_decode::{
      self,
      StepOp,
      is_stack_reg,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

/// Unique panic message inside `CacheLock`'s lock-ordering checker (zero line
/// numbers).
const CACHE_LOCK_ORDER_MSG: &str =
   "a cache lock while this thread holds a lock ordered after the cache";

/// Dynamically located RVAs & `State` offsets powering `actions::read` /
/// `StoreView`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoreActionSigs {
   pub read_lock_rva:                Option<u64>,
   pub read_unlock_rva:              Option<u64>,
   pub user_get_rva:                 Option<u64>,
   pub channel_get_rva:              Option<u64>,
   pub guild_get_rva:                Option<u64>,
   pub current_user_off:             Option<usize>,
   pub users_off:                    Option<usize>,
   pub channels_off:                 Option<usize>,
   pub guilds_off:                   Option<usize>,
   pub read_states_off:              Option<usize>,
   pub relationships_off:            Option<usize>,
   pub voice_guilds_off:             Option<usize>,
   /// Byte stride of each bucket in `State.guilds` (`0x3C0` in `101081`,
   /// `0x3D0` in `101686`).
   #[serde(default)]
   pub guild_bucket_stride:          Option<usize>,
   /// `true` on `2.0.101686+` where `guild_get` takes `(state: *const State,
   /// guild_id: u64)` by value instead of `(guilds_map: *const RawTable,
   /// guild_id: *const u64)`.
   #[serde(default)]
   pub guild_get_takes_state_and_id: bool,
}

impl StoreActionSigs {
   /// Number of non-`None` store fields resolved in this scan (out of 12).
   pub fn resolved_count(&self) -> usize {
      [
         self.read_lock_rva.is_some(),
         self.read_unlock_rva.is_some(),
         self.user_get_rva.is_some(),
         self.channel_get_rva.is_some(),
         self.guild_get_rva.is_some(),
         self.current_user_off.is_some(),
         self.users_off.is_some(),
         self.channels_off.is_some(),
         self.guilds_off.is_some(),
         self.read_states_off.is_some(),
         self.relationships_off.is_some(),
         self.voice_guilds_off.is_some(),
      ]
      .into_iter()
      .filter(|&b| b)
      .count()
   }
}

#[derive(Default)]
pub(crate) struct StoreAnchors {
   cache_lock_order: HashSet<u64>,
   channel_map:      HashSet<u64>,
}

impl StoreAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         cache_lock_order: img
            .find_bytes_in_rodata(CACHE_LOCK_ORDER_MSG.as_bytes())
            .into_iter()
            .collect(),
         channel_map:      find_location_slots_by_file(img, "crates/state-core/src/channel_map.rs"),
      }
   }

   pub(crate) fn extend_targets(&self, targets: &mut HashSet<u64>) {
      targets.extend(&self.cache_lock_order);
      targets.extend(&self.channel_map);
   }

   pub(crate) fn locate(&self, img: &BinaryImage<'_>, refs: &[CodeRef]) -> StoreActionSigs {
      let funcs = |anchors: &HashSet<u64>| -> Funcs {
         refs
            .iter()
            .filter(|r| anchors.contains(&r.target_va))
            .filter_map(|r| img.find_function(r.insn_va))
            .map(|f| (f.start, f.end))
            .collect()
      };

      let (read_lock_rva, read_unlock_rva) =
         locate_read_lock_and_unlock(img, &funcs(&self.cache_lock_order));
      let (user_get_rva, channel_get_rva) =
         locate_user_and_channel_getters(img, refs, &self.channel_map);

      let guild_member_add = offsets::find_gateway_handler(img, "GUILD_MEMBER_ADD");
      let message_ack = offsets::find_gateway_handler(img, "MESSAGE_ACK");
      let relationship_add = offsets::find_gateway_handler(img, "RELATIONSHIP_ADD");
      let user_update = offsets::find_gateway_handler(img, "USER_UPDATE");

      let (guild_get_rva, guilds_off, guild_bucket_stride, guild_get_takes_state_and_id) =
         offsets::locate_guild_get_and_off(img, guild_member_add);
      let current_user_off = offsets::locate_current_user_off(img, user_update);
      let rs_lo = guilds_off.map_or(0xA000, |g| (g + 0x30) as i64);
      let read_states_off =
         offsets::locate_state_offset_in_range(img, message_ack, rs_lo..=0xF000, guilds_off);
      let relationships_off = offsets::locate_state_offset_in_range(
         img,
         relationship_add,
         0xA000..=0xF000,
         read_states_off,
      );

      let users_off = user_get_rva.and_then(|rva| {
         let va = img.base_va.wrapping_add(rva);
         relationship_add
            .and_then(|f| offsets::state_off_before_call(img, f, va, 0x1600..=0x6000))
            .or_else(|| offsets::lock_adjusted_off_from_callers(img, va, 0x1600..=0x6000))
      });
      let channels_off = channel_get_rva.and_then(|rva| {
         let va = img.base_va.wrapping_add(rva);
         guild_member_add
            .and_then(|f| offsets::state_off_before_call(img, f, va, 0x1600..=0x6000))
            .or_else(|| offsets::lock_adjusted_off_from_callers(img, va, 0x1600..=0x6000))
      });
      let voice_guilds_off = offsets::locate_voice_guilds_off(img);

      StoreActionSigs {
         read_lock_rva,
         read_unlock_rva,
         user_get_rva,
         channel_get_rva,
         guild_get_rva,
         current_user_off,
         users_off,
         channels_off,
         guilds_off,
         read_states_off,
         relationships_off,
         voice_guilds_off,
         guild_bucket_stride,
         guild_get_takes_state_and_id,
      }
   }
}

fn locate_read_lock_and_unlock(
   img: &BinaryImage<'_>,
   lock_order_funcs: &Funcs,
) -> (Option<u64>, Option<u64>) {
   let Some((enter_va, _)) = only(lock_order_funcs.iter().copied()) else {
      return (None, None);
   };
   let callers_map = batch_callers(img, &[enter_va]);
   let Some(callers) = callers_map.get(&enter_va) else {
      return (None, None);
   };

   let mut matches = Vec::new();
   for &f in callers {
      if !(0xA0..=0x160).contains(&size(f))
         || !has_normal_return(img, f)
         || !looks_like_read_lock(img, f)
      {
         continue;
      }
      let calls = resolved_calls(img, f);
      let Some(pos) = calls.iter().position(|&c| c == enter_va) else {
         continue;
      };
      if let Some(&u) = calls
         .get(pos + 1)
         .filter(|&&u| looks_like_read_unlock(img, u))
      {
         matches.push((f.0, u));
      }
   }
   let Some((lock_va, unlock_va)) = only(matches) else {
      return (None, None);
   };
   (Some(img.va_to_rva(lock_va)), Some(img.va_to_rva(unlock_va)))
}

pub(super) fn looks_like_read_lock(img: &BinaryImage<'_>, f: Func) -> bool {
   let steps = func_decode::decode_func(img, f.0, f.1);
   let has_add_10 = steps
      .iter()
      .any(|s| matches!(s.op, StepOp::AddImm { rn, imm: 0x10, .. } if !is_stack_reg(img.arch, rn)));
   let first_call = steps
      .iter()
      .position(|s| matches!(s.op, StepOp::Call { .. }))
      .unwrap_or(steps.len());
   let sets_nonzero_mode = steps[..first_call].iter().any(|s| {
      match (img.arch, img.format, s.op) {
         (Arch::Arm64, _, StepOp::MovImm { reg: 1 | 2, value }) => value != 0,
         (Arch::X64, crate::image::BinaryFormat::Pe, StepOp::MovImm { reg: 8 | 9, value }) => {
            value != 0
         },
         (Arch::X64, _, StepOp::MovImm { reg: 1 | 2, value }) => value != 0,
         _ => false,
      }
   });
   has_add_10 && !sets_nonzero_mode
}

fn looks_like_read_unlock(img: &BinaryImage<'_>, va: u64) -> bool {
   let Some(range) = img.find_function(va) else {
      return false;
   };
   let f = (range.start, range.end);
   let len = size(f);
   if !(0x80..=0x220).contains(&len) || !has_normal_return(img, f) {
      return false;
   }
   let Some(bytes) = img.text.slice_at(f.0, (len as usize).min(0x60)) else {
      return false;
   };
   match img.arch {
      Arch::X64 => {
         bytes.windows(4).any(|w| w == [0xF0, 0x48, 0x0F, 0xC1])
            && bytes.windows(4).any(|w| w == [0x48, 0x83, 0xF8, 0x12])
      },
      Arch::Arm64 => {
         let ws: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
         ws.iter().any(|&w| (w & 0xFFE0_FC00) == 0xF860_0000)
            && ws.iter().any(|&w| (w & 0xFFFF_FC1F) == 0xF100_481F)
      },
   }
}

/// Locates `ChannelMap::get::<User>` (stride `0x90`) and
/// `ChannelMap::get::<Channel>` (stride `0xc0`) without relying on source line
/// numbers.
///
/// Both getters are monomorphizations of the same generic `ChannelMap::get`
/// method and therefore reference the exact same `core::panic::Location` slot
/// VA (unlike `get_mut`, which points at a distinct `Location` slot). Matching
/// `channel_get` by sharing `user_get`'s `Location` slot cleanly rejects
/// `get_mut` regardless of line-number shifts.
fn locate_user_and_channel_getters(
   img: &BinaryImage<'_>,
   refs: &[CodeRef],
   cm_locs: &HashSet<u64>,
) -> (Option<u64>, Option<u64>) {
   let mut fn_locs: BTreeMap<Func, BTreeSet<u64>> = BTreeMap::new();
   for r in refs {
      if !cm_locs.contains(&r.target_va) {
         continue;
      }
      if let Some(f) = img.find_function(r.insn_va) {
         fn_locs
            .entry((f.start, f.end))
            .or_default()
            .insert(r.target_va);
      }
   }

   let mut users: BTreeSet<(u64, u64)> = BTreeSet::new();
   let mut channels: BTreeSet<(u64, u64)> = BTreeSet::new();
   let mut cm_ref_funcs: BTreeSet<u64> = BTreeSet::new();
   for (f, locs) in fn_locs {
      cm_ref_funcs.insert(f.0);
      if !(0xE0..=0x180).contains(&size(f)) || !has_normal_return(img, f) {
         continue;
      }
      let Some(single_loc) = only(locs) else {
         continue;
      };
      match channel_map_stride(img, f) {
         Some(0x90) => {
            users.insert((f.0, single_loc));
         },
         Some(0xC0) => {
            channels.insert((f.0, single_loc));
         },
         _ => {},
      }
   }

   let user = only(users);
   let chan = match user {
      Some((_, shared_loc)) => {
         only(
            channels
               .into_iter()
               .filter(|&(_, loc)| loc == shared_loc)
               .map(|(va, _)| va),
         )
      },
      None => only(channels.into_iter().map(|(va, _)| va)),
   };
   let mut user_va = user.map(|(va, _)| va);
   let mut chan_va = chan;

   // `2.0.101991`: `ChannelMap::get` dropped its `channel_map.rs` `Location`
   // ref while `ChannelMap::insert` retained it; probe adjacent sibling
   // functions (`±0x800` B) using pointer-return shape filtering.
   if (user_va.is_none() || chan_va.is_none()) && !cm_ref_funcs.is_empty() {
      let mut sib_users = BTreeSet::new();
      let mut sib_chans = BTreeSet::new();
      for ref_va in cm_ref_funcs {
         let lo = ref_va.saturating_sub(0x800);
         let hi = ref_va.saturating_add(0x800);
         let start_idx = img.function_starts.partition_point(|&va| va < lo);
         for &cand_va in &img.function_starts[start_idx..] {
            if cand_va > hi {
               break;
            }
            let Some(fr) = img.find_function(cand_va) else {
               continue;
            };
            let f = (fr.start, fr.end);
            if !(0xE0..=0x180).contains(&size(f)) || !has_normal_return(img, f) {
               continue;
            }
            match channel_map_stride(img, f) {
               Some(0x90) => {
                  sib_users.insert(f.0);
               },
               Some(0xC0) => {
                  sib_chans.insert(f.0);
               },
               _ => {},
            }
         }
      }
      if user_va.is_none() {
         user_va = only(sib_users);
      }
      if chan_va.is_none() {
         chan_va = only(sib_chans);
      }
   }

   (
      user_va.map(|va| img.va_to_rva(va)),
      chan_va.map(|va| img.va_to_rva(va)),
   )
}

fn channel_map_stride(img: &BinaryImage<'_>, f: Func) -> Option<usize> {
   let bytes = img.text.slice_at(f.0, size(f) as usize)?;
   match img.arch {
      Arch::Arm64 => {
         let ws: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
         // `ChannelMap::get`: `ldr xN, [x0, #0x30|#0x50]` near entry
         // (`+0x30` on `2.0.101686`, `+0x50` on `2.0.101991`).
         if !ws
            .iter()
            .take(12)
            .any(|&w| (w & 0xFFFF_FFE0) == 0xF940_1800 || (w & 0xFFFF_FFE0) == 0xF940_2800)
         {
            return None;
         }
         // Require pointer-return shape (`umaddl` / `csel x0, xN, xzr`),
         // rejecting `contains_key -> bool` (`cset w0, <cond>`).
         let has_cset_w0 = ws.iter().any(|&w| (w & 0xFFFF_0FFF) == 0x1A9F_07E0);
         if has_cset_w0 {
            return None;
         }
         let has_csel_x0_xzr = ws
            .iter()
            .any(|&w| (w & 0xFFFF_0C1F) == 0x9A9F_0000 || (w & 0xFFE0_0FFF) == 0x9A80_03E0);
         let mut found = None;
         for pair in ws.windows(2) {
            let is_movz = (pair[0] & 0xFFE0_0000) == 0x5280_0000;
            let is_umaddl = (pair[1] & 0xFFE0_8000) == 0x9BA0_0000;
            let is_madd_ptr = (pair[1] & 0xFFE0_8000) == 0x9B00_0000 && has_csel_x0_xzr;
            if is_movz && (is_umaddl || is_madd_ptr) {
               let imm = ((pair[0] >> 5) & 0xFFFF) as usize;
               if imm == 0x90 || imm == 0xC0 {
                  if found.is_some() && found != Some(imm) {
                     return None;
                  }
                  found = Some(imm);
               }
            }
         }
         found
      },
      Arch::X64 => {
         // `ChannelMap::get` checks `items == 0` at `[rcx + 0x30]`
         // (`2.0.101686`) or `[rcx + 0x50]` (`2.0.101991`) near entry, unlike
         // `insert`/`push`.
         let head = &bytes[..bytes.len().min(0x38)];
         let checks_items = head
            .windows(5)
            .any(|w| w == [0x48, 0x83, 0x79, 0x30, 0x00] || w == [0x48, 0x83, 0x79, 0x50, 0x00])
            || func_decode::decode_func(img, f.0, f.0 + head.len() as u64)
               .iter()
               .any(|s| {
                  matches!(s.op, StepOp::Load { base, offset: 0x30 | 0x50, size: 8, .. }
                        if !is_stack_reg(img.arch, base))
               });
         if !checks_items {
            return None;
         }
         // Reject `contains_key -> bool` (`setcc al`: `0F 90..=9F C0`).
         let returns_bool = bytes
            .windows(3)
            .any(|w| w[0] == 0x0F && (0x90..=0x9F).contains(&w[1]) && w[2] == 0xC0);
         if returns_bool {
            return None;
         }
         let has_90 = bytes.windows(8).any(|w| {
            w[0] == 0x48
               && w[1] == 0x8D
               && (w[3] & 0xC0) == 0xC0
               && w[4] == 0x48
               && w[5] == 0xC1
               && w[7] == 4
         });
         let has_c0 = bytes.windows(8).any(|w| {
            w[0] == 0x48
               && w[1] == 0x8D
               && (w[3] & 0xC0) == 0x40
               && w[4] == 0x48
               && w[5] == 0xC1
               && w[7] == 6
         });
         match (has_90, has_c0) {
            (true, false) => Some(0x90),
            (false, true) => Some(0xC0),
            _ => None,
         }
      },
   }
}
