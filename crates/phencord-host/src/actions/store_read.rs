//! Low-level `State` entry decoders copying owned Rust snapshots while
//! `StoreReadGuard` is held.

use super::{
   store_addrs::ResolvedStoreActions,
   store_read_ext,
};
use crate::plugins::api::actions::{
   StoreChannel,
   StoreGuild,
   StoreMember,
   StoreReadState,
   StoreRelationship,
   StoreRole,
   StoreUser,
   StoreVoiceState,
};

const MIN_PTR: usize = 0x10000;
const MAX_STR_BYTES: usize = 4096;
const MAX_TABLE_SLOTS: usize = 1 << 18;
const MAX_ITEMS: usize = 16_384;

const ARC_STR_DATA_OFF: usize = 0x10;
const GUILD_BUCKET_STRIDE: usize = 0x3C0;
const MEMBER_ENTRY_STRIDE: usize = 0xF0;
const ROLE_BUCKET_STRIDE: usize = 0x98;
const RELATIONSHIP_BUCKET_STRIDE: usize = 0x80;
const READ_STATE_BUCKET_STRIDE: usize = 0x48;
const VOICE_STATE_BUCKET_STRIDE: usize = 0x70;
const VOICE_GUILDS_BUCKET_STRIDE: usize = 0x20;
const INDEX_SET_ENTRY_STRIDE: usize = 0x10;

/// Copies a Discord `Arc<str>` (`{ arc_inner_ptr, len }`, text at `ptr + 0x10`)
/// into an owned `String`.
///
/// # Safety: `base` points to an initialized `Arc<str>` inside locked `State`.
pub(super) unsafe fn copy_arc_str(base: usize) -> Option<String> {
   // SAFETY: Caller guarantees `base` points to an initialized `Arc<str>`
   // inside locked `State`.
   unsafe {
      let arc = *(base as *const usize);
      let len = *((base + 8) as *const usize);
      if arc < MIN_PTR || len > MAX_STR_BYTES {
         return None;
      }
      if len == 0 {
         return Some(String::new());
      }
      let bytes = std::slice::from_raw_parts((arc + ARC_STR_DATA_OFF) as *const u8, len);
      Some(String::from_utf8_lossy(bytes).into_owned())
   }
}

/// Copies a plain Discord `String` (`{ cap, ptr, len }`) or `Option<String>`
/// (`cap == usize::MAX` -> `None`).
///
/// # Safety: `base` points to `{ cap, ptr, len }` inside locked `State`.
pub(super) unsafe fn copy_plain_opt_string(base: usize) -> Option<String> {
   // SAFETY: Caller guarantees `base` points to `{ cap, ptr, len }` inside
   // locked `State`.
   unsafe {
      let cap = *(base as *const usize);
      if cap == usize::MAX {
         return None;
      }
      let ptr = *((base + 8) as *const usize);
      let len = *((base + 16) as *const usize);
      if len == 0 {
         return Some(String::new());
      }
      if ptr < MIN_PTR || len > MAX_STR_BYTES || len > cap {
         return None;
      }
      let bytes = std::slice::from_raw_parts(ptr as *const u8, len);
      Some(String::from_utf8_lossy(bytes).into_owned())
   }
}

fn decode_tagged_us(raw: u64) -> Option<u64> {
   const TAG: u64 = 1 << 63;
   (raw & TAG != 0).then_some(raw & !TAG)
}

/// Visits every occupied bucket in a hashbrown `RawTable` (`{ ctrl, mask,
/// growth, items }`).
///
/// # Safety: `tab` points to an initialized `RawTable` with bucket stride `stride` while `StoreReadGuard` is held.
pub(super) unsafe fn scan_raw_table(tab: usize, stride: usize, mut visit: impl FnMut(usize)) {
   if tab < MIN_PTR || stride == 0 {
      return;
   }
   // SAFETY: Caller guarantees `tab` is a live `RawTable` with bucket stride
   // `stride`.
   unsafe {
      let ctrl = *(tab as *const usize);
      let mask = *((tab + 8) as *const usize);
      let items = *((tab + 24) as *const usize);
      if ctrl < MIN_PTR
         || items == 0
         || mask == 0
         || mask >= MAX_TABLE_SLOTS
         || (mask & (mask + 1)) != 0
      {
         return;
      }
      let ctrl_bytes = std::slice::from_raw_parts(ctrl as *const u8, mask + 1);
      let mut seen = 0usize;
      for (i, &b) in ctrl_bytes.iter().enumerate() {
         if b & 0x80 == 0 {
            let Some(back) = (i + 1).checked_mul(stride) else {
               break;
            };
            if ctrl < back + MIN_PTR {
               break;
            }
            visit(ctrl - back);
            seen += 1;
            if seen >= items || seen >= MAX_ITEMS {
               break;
            }
         }
      }
   }
}

/// Decodes a `0x90`-byte Discord `UserEntry` into an owned [`StoreUser`].
///
/// # Safety: `entry` points to a valid `UserEntry` inside locked `State` (or `< MIN_PTR`).
unsafe fn decode_user_entry(entry: usize) -> Option<StoreUser> {
   if entry < MIN_PTR {
      return None;
   }
   // SAFETY: Caller guarantees `entry` is a valid 0x90-byte `UserEntry` inside
   // locked `State`.
   unsafe {
      let id = *((entry + 0x28) as *const u64);
      if id == 0 {
         return None;
      }
      let disc_raw = std::slice::from_raw_parts((entry + 0x87) as *const u8, 4);
      let disc_len = disc_raw.iter().take_while(|&&b| b.is_ascii_digit()).count();
      Some(StoreUser {
         id,
         public_flags: *((entry + 0x08) as *const u64),
         username: copy_arc_str(entry + 0x18).unwrap_or_default(),
         global_name: copy_arc_str(entry + 0x30).filter(|s| !s.is_empty()),
         avatar: copy_arc_str(entry + 0x40).filter(|s| !s.is_empty()),
         banner: store_read_ext::read_user_banner(entry),
         avatar_decoration_asset: store_read_ext::read_user_avatar_decoration_asset(entry),
         bot: *((entry + 0x82) as *const u8) != 0,
         discriminator: std::str::from_utf8(&disc_raw[..disc_len])
            .unwrap_or("0")
            .to_owned(),
      })
   }
}

/// Reads the signed-in user at `State + current_user_off`.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_current_user(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
) -> Option<StoreUser> {
   let entry = state_ptr + addrs.current_user_off?;
   // SAFETY: `State + current_user_off` is `Option<UserEntry>` (niche tag dword
   // `2` = `None`).
   unsafe {
      if *(entry as *const u32) == 2 {
         return None;
      }
      decode_user_entry(entry)
   }
}

/// Looks up one user by snowflake via `ChannelMap::get::<User>`.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_user(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
   id: u64,
) -> Option<StoreUser> {
   if id == 0 {
      return None;
   }
   let (off, get_fn) = (addrs.users_off?, addrs.user_get?);
   // SAFETY: Read-only lookup `users_map.get(State + users_off, &id)` under
   // `StoreReadGuard`.
   unsafe {
      let getter: unsafe extern "C" fn(usize, *const u64) -> usize = std::mem::transmute(get_fn);
      decode_user_entry(getter(state_ptr + off, &raw const id))
   }
}

/// Looks up one channel by snowflake via `ChannelMap::get::<Channel>`.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_channel(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
   id: u64,
) -> Option<StoreChannel> {
   if id == 0 {
      return None;
   }
   let (off, get_fn) = (addrs.channels_off?, addrs.channel_get?);
   // SAFETY: Read-only lookup `channels_map.get(State + channels_off, &id)`
   // under `StoreReadGuard`.
   unsafe {
      let getter: unsafe extern "C" fn(usize, *const u64) -> usize = std::mem::transmute(get_fn);
      let entry = getter(state_ptr + off, &raw const id);
      if entry < MIN_PTR {
         return None;
      }
      let opt_u64 = |tag_off: usize| -> Option<u64> {
         let tag = *((entry + tag_off) as *const u64);
         let val = *((entry + tag_off + 8) as *const u64);
         (tag == 1 && val != 0).then_some(val)
      };
      let mut recipients = Vec::new();
      let rec_arc = *((entry + 0x90) as *const usize);
      let mut icon = None;
      if rec_arc >= MIN_PTR {
         let rec_ptr = *((rec_arc + 0x18) as *const usize);
         let rec_len = *((rec_arc + 0x20) as *const usize);
         if rec_ptr >= MIN_PTR && rec_len > 0 && rec_len <= 128 {
            recipients
               .extend_from_slice(std::slice::from_raw_parts(rec_ptr as *const u64, rec_len));
         }
         icon = store_read_ext::read_channel_dm_icon(rec_arc);
      }
      let permission_overwrites = store_read_ext::read_channel_permission_overwrites(entry);
      let ch_id = *((entry + 0x58) as *const u64);
      Some(StoreChannel {
         id: if ch_id != 0 { ch_id } else { id },
         guild_id: opt_u64(0x00),
         parent_id: opt_u64(0x10),
         last_message_id: opt_u64(0x20),
         owner_id: opt_u64(0x30),
         name: copy_arc_str(entry + 0x60).filter(|s| !s.is_empty()),
         icon,
         recipients,
         permission_overwrites,
         position: *((entry + 0xB8) as *const u32),
         kind: *((entry + 0xBC) as *const u8),
         nsfw: *((entry + 0xBE) as *const u8) != 0,
      })
   }
}

fn guild_bucket_stride(addrs: &ResolvedStoreActions) -> usize {
   let s = addrs.guild_bucket_stride;
   if (0x380..=0x500).contains(&s) && s.is_multiple_of(8) {
      s
   } else {
      GUILD_BUCKET_STRIDE
   }
}

/// Returns the guild bucket base (`0x3C0` B in `2.0.101081`, `0x3C8` B in
/// `2.0.101686+`) for `guild_id`.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
unsafe fn find_guild_bucket(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
   guild_id: u64,
) -> Option<usize> {
   if guild_id == 0 {
      return None;
   }
   let off = addrs.guilds_off?;
   if !addrs.guild_get_takes_state_and_id {
      if let Some(get_fn) = addrs.guild_get {
         // SAFETY: `guild_get(State + guilds_off, &guild_id)` returns `bucket +
         // 8` or 0 (`2.0.101081`).
         unsafe {
            let getter: unsafe extern "C" fn(usize, *const u64) -> usize =
               std::mem::transmute(get_fn);
            let guild_ptr = getter(state_ptr + off, &raw const guild_id);
            return (guild_ptr >= MIN_PTR + 8).then(|| guild_ptr - 8);
         }
      }
   }
   let mut found = None;
   // SAFETY: Scanning `State + guilds_off` hashbrown table under
   // `StoreReadGuard` (`2.0.101686+`).
   unsafe {
      scan_raw_table(state_ptr + off, guild_bucket_stride(addrs), |bucket| {
         if found.is_none() && *(bucket as *const u64) == guild_id {
            found = Some(bucket);
         }
      });
   }
   found
}

/// Reads an owned snapshot of one guild by snowflake.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_guild(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
   guild_id: u64,
) -> Option<StoreGuild> {
   // SAFETY: Read-only lookup under `StoreReadGuard`; all offsets verified
   // against Phoenix `Guild`.
   unsafe {
      let bucket = find_guild_bucket(state_ptr, addrs, guild_id)?;
      let id = *((bucket + 0x1B0) as *const u64);
      let member_count = if *((bucket + 0x210) as *const u64) == 1 {
         *((bucket + 0x218) as *const u64)
      } else {
         0
      };
      let joined_at_ms = (*((bucket + 0x220) as *const u64) == 1)
         .then(|| *((bucket + 0x228) as *const u64))
         .filter(|&v| v != 0);

      let mut channel_ids = Vec::new();
      let ch_ptr = *((bucket + 0x258) as *const usize);
      let ch_len = *((bucket + 0x260) as *const usize);
      if ch_ptr >= MIN_PTR && ch_len > 0 && ch_len <= MAX_ITEMS {
         for i in 0..ch_len {
            let elem = ch_ptr + i * INDEX_SET_ENTRY_STRIDE;
            let (w0, w1) = (*(elem as *const u64), *((elem + 8) as *const u64));
            let ch_id = if read_channel(state_ptr, addrs, w1).is_some() {
               w1
            } else if read_channel(state_ptr, addrs, w0).is_some() {
               w0
            } else {
               w1
            };
            if ch_id != 0 {
               channel_ids.push(ch_id);
            }
         }
      }
      Some(StoreGuild {
         id: if id != 0 { id } else { guild_id },
         name: copy_arc_str(bucket + 0x1A0).unwrap_or_default(),
         owner_id: *((bucket + 0x1C0) as *const u64),
         icon: copy_plain_opt_string(bucket + 0xC8).filter(|s| !s.is_empty()),
         banner: copy_plain_opt_string(bucket + 0xE0).filter(|s| !s.is_empty()),
         preferred_locale: copy_plain_opt_string(bucket + 0x158).unwrap_or_default(),
         premium_tier: *((bucket + 0x203) as *const u8),
         member_count,
         joined_at_ms,
         channel_ids,
      })
   }
}

/// Lists all cached guild IDs sorted ascending.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_guild_ids(state_ptr: usize, addrs: &ResolvedStoreActions) -> Vec<u64> {
   let Some(off) = addrs.guilds_off else {
      return Vec::new();
   };
   let mut ids = Vec::new();
   // SAFETY: Scanning `State + guilds_off` hashbrown table under
   // `StoreReadGuard`.
   unsafe {
      scan_raw_table(state_ptr + off, guild_bucket_stride(addrs), |bucket| {
         let id = *(bucket as *const u64);
         if id != 0 {
            ids.push(id);
         }
      });
   }
   ids.sort_unstable();
   ids
}

/// Reads one cached guild member snapshot from the guild's `IndexMap`.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_member(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
   guild_id: u64,
   user_id: u64,
) -> Option<StoreMember> {
   if user_id == 0 {
      return None;
   }
   // SAFETY: Guild bucket +0x290 is `IndexMap<UserId, Member>` (`{ cap, ptr,
   // len }`, stride 0xF0).
   unsafe {
      let bucket = find_guild_bucket(state_ptr, addrs, guild_id)?;
      let ptr = *((bucket + 0x298) as *const usize);
      let len = *((bucket + 0x2A0) as *const usize);
      if ptr < MIN_PTR || len == 0 || len > MAX_ITEMS {
         return None;
      }
      for i in 0..len {
         let entry = ptr + i * MEMBER_ENTRY_STRIDE;
         let key = *((entry + 0xE8) as *const u64);
         if key != user_id {
            continue;
         }
         let (roles_ptr, roles_len) = (
            *((entry + 0x38) as *const usize),
            *((entry + 0x40) as *const usize),
         );
         let mut roles = Vec::new();
         if roles_ptr >= MIN_PTR && roles_len > 0 && roles_len <= 512 {
            roles.extend_from_slice(std::slice::from_raw_parts(
               roles_ptr as *const u64,
               roles_len,
            ));
         }
         let disabled_raw = *((entry + 0x80) as *const u64);
         return Some(StoreMember {
            user_id: key,
            nick: copy_arc_str(entry + 0x50).filter(|s| !s.is_empty()),
            roles,
            joined_at_us: decode_tagged_us(*((entry + 0x70) as *const u64)),
            communication_disabled_until_us: (disabled_raw != 0)
               .then(|| decode_tagged_us(disabled_raw))
               .flatten(),
         });
      }
      None
   }
}

/// Reads all roles of `guild_id` sorted descending by position.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_roles(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
   guild_id: u64,
) -> Vec<StoreRole> {
   let mut out = Vec::new();
   // SAFETY: Guild bucket +0x2E8 -> `Arc<RawTable<Role>>` (table at `arc +
   // 0x10`, stride 0x98).
   unsafe {
      let Some(bucket) = find_guild_bucket(state_ptr, addrs, guild_id) else {
         return out;
      };
      let arc = *((bucket + 0x2E8) as *const usize);
      if arc < MIN_PTR {
         return out;
      }
      scan_raw_table(arc + 0x10, ROLE_BUCKET_STRIDE, |rb| {
         let id = *(rb as *const u64);
         if id != 0 {
            out.push(StoreRole {
               id,
               name: copy_arc_str(rb + 0x18).unwrap_or_default(),
               permissions: *((rb + 0x30) as *const u64),
               icon: copy_arc_str(rb + 0x38).filter(|s| !s.is_empty()),
               unicode_emoji: copy_arc_str(rb + 0x48).filter(|s| !s.is_empty()),
               color: *((rb + 0x88) as *const u32),
               primary_color: *((rb + 0x8C) as *const u32),
               position: *((rb + 0x90) as *const u32),
               hoist: *((rb + 0x94) as *const u8) != 0,
            });
         }
      });
   }
   out.sort_by(|a, b| b.position.cmp(&a.position).then_with(|| a.id.cmp(&b.id)));
   out
}

/// Reads all cached relationships from `State + relationships_off`.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_relationships(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
) -> Vec<StoreRelationship> {
   let Some(off) = addrs.relationships_off else {
      return Vec::new();
   };
   let mut out = Vec::new();
   // SAFETY: `State + relationships_off` is hashbrown `RawTable` (stride 0x80).
   unsafe {
      scan_raw_table(state_ptr + off, RELATIONSHIP_BUCKET_STRIDE, |rb| {
         let user_id = *(rb as *const u64);
         if user_id == 0 {
            return;
         }
         let (sp, sl) = (
            *((rb + 0x30) as *const usize),
            *((rb + 0x38) as *const usize),
         );
         let since = (sp >= MIN_PTR && sl > 0 && sl <= 64).then(|| {
            String::from_utf8_lossy(std::slice::from_raw_parts(sp as *const u8, sl)).into_owned()
         });
         out.push(StoreRelationship {
            user_id,
            kind: *((rb + 0x7B) as *const u8),
            nickname: copy_arc_str(rb + 0x60).filter(|s| !s.is_empty()),
            since,
         });
      });
   }
   out
}

/// Reads one channel's read state from `State + read_states_off`.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_read_state(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
   channel_id: u64,
) -> Option<StoreReadState> {
   let off = addrs.read_states_off?;
   if channel_id == 0 {
      return None;
   }
   let mut found = None;
   // SAFETY: `State + read_states_off` is hashbrown `RawTable` (stride 0x48).
   unsafe {
      scan_raw_table(state_ptr + off, READ_STATE_BUCKET_STRIDE, |rb| {
         if found.is_none() && *(rb as *const u64) == channel_id {
            let (tag, msg_id) = (*((rb + 0x08) as *const u64), *((rb + 0x10) as *const u64));
            found = Some(StoreReadState {
               channel_id,
               last_message_id: (tag == 1 && msg_id != 0).then_some(msg_id),
               last_pin_us: decode_tagged_us(*((rb + 0x18) as *const u64)),
               mention_count: *((rb + 0x30) as *const u64),
            });
         }
      });
   }
   found
}

/// Reads all active voice states in `guild_id`.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_voice_states(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
   guild_id: u64,
) -> Vec<StoreVoiceState> {
   let mut out = Vec::new();
   // SAFETY: Guild bucket +0x318 is hashbrown `RawTable<VoiceState>` (stride
   // 0x70).
   unsafe {
      let Some(bucket) = find_guild_bucket(state_ptr, addrs, guild_id) else {
         return out;
      };
      scan_raw_table(bucket + 0x318, VOICE_STATE_BUCKET_STRIDE, |vb| {
         let (user_id, channel_id) = (*(vb as *const u64), *((vb + 0x20) as *const u64));
         if user_id != 0 && channel_id != 0 {
            out.push(StoreVoiceState {
               user_id,
               channel_id,
               self_mute: *((vb + 0x6B) as *const u8) != 0,
               self_stream: *((vb + 0x6C) as *const u8) != 0,
            });
         }
      });
   }
   out
}

/// Reads the guild IDs where `user_id` is currently connected to voice.
///
/// # Safety: `state_ptr` is valid under `StoreReadGuard` with verified `addrs`.
pub(super) unsafe fn read_voice_guilds_of(
   state_ptr: usize,
   addrs: &ResolvedStoreActions,
   user_id: u64,
) -> Vec<u64> {
   let Some(off) = addrs.voice_guilds_off else {
      return Vec::new();
   };
   if user_id == 0 {
      return Vec::new();
   }
   let mut out = Vec::new();
   // SAFETY: `State + voice_guilds_off` is hashbrown `RawTable` (stride 0x20:
   // `{ uid, cap, ptr, len }`).
   unsafe {
      scan_raw_table(state_ptr + off, VOICE_GUILDS_BUCKET_STRIDE, |vb| {
         if out.is_empty() && *(vb as *const u64) == user_id {
            let (ptr, len) = (
               *((vb + 0x10) as *const usize),
               *((vb + 0x18) as *const usize),
            );
            if ptr >= MIN_PTR && len > 0 && len <= 256 {
               out.extend_from_slice(std::slice::from_raw_parts(ptr as *const u64, len));
            }
         }
      });
   }
   out
}
