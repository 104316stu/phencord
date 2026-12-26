//! Outbound presence transformation (`AutoDndWhilePlaying`, activity
//! filtering), OS idle-time query, and inbound Gateway event observer detour.

use std::{
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::atomic::{
      AtomicU8,
      Ordering,
   },
};

use super::{
   ACTIVE_ACCOUNTS,
   ACTIVE_GATEWAY,
   ACTIVE_PRESENCE,
   ORIG_GATEWAY_DISPATCH,
   ORIG_PRESENCE_UPDATE,
};

/// Queries OS user inactivity duration in milliseconds
/// (`CGEventSourceSecondsSinceLastEventType` on macOS, `GetLastInputInfo` on
/// Windows) for `CustomIdle`.
pub fn os_idle_duration_ms() -> Option<u64> {
   #[cfg(all(target_os = "macos", not(test)))]
   {
      #[link(name = "CoreGraphics", kind = "framework")]
      unsafe extern "C" {
         fn CGEventSourceSecondsSinceLastEventType(source_state_id: i32, event_type: u32) -> f64;
      }
      // kCGEventSourceStateCombinedSessionState = 0, kCGAnyInputEventType =
      // !0u32 SAFETY: CoreGraphics C API takes value arguments and has no
      // pointer preconditions.
      let secs = unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) };
      if secs.is_finite() && secs >= 0.0 {
         return Some((secs * 1000.0) as u64);
      }
      None
   }
   #[cfg(all(target_os = "windows", not(test)))]
   {
      #[repr(C)]
      struct LastInputInfo {
         cb_size: u32,
         dw_time: u32,
      }
      #[link(name = "user32")]
      unsafe extern "system" {
         fn GetLastInputInfo(plii: *mut LastInputInfo) -> i32;
      }
      #[link(name = "kernel32")]
      unsafe extern "system" {
         fn GetTickCount() -> u32;
      }
      let mut lii = LastInputInfo {
         cb_size: std::mem::size_of::<LastInputInfo>() as u32,
         dw_time: 0,
      };
      // SAFETY: `lii` is initialized with `cb_size ==
      // size_of::<LastInputInfo>()` as required by Win32.
      let ok = unsafe { GetLastInputInfo(&mut lii) };
      if ok != 0 {
         // SAFETY: `GetTickCount` has no preconditions.
         let now = unsafe { GetTickCount() };
         return Some(u64::from(now.wrapping_sub(lii.dw_time)));
      }
      None
   }
   #[cfg(not(all(any(target_os = "macos", target_os = "windows"), not(test))))]
   {
      None
   }
}

/// Evaluates `AutoDndWhilePlaying` against an outbound Gateway `PresenceUpdate`
/// (`status`: `0=online, 1=idle, 2=dnd, 3=invisible, 4=offline`) and posts
/// `set_status` jobs on game start/end without calling `pick_status`
/// synchronously inside the presence hook. `CustomIdle` does not rewrite
/// packets: it changes Discord's own idle threshold instead. `is_inactive`
/// tells whether that threshold is passed.
pub fn transform_outbound_presence_status(
   status: u8,
   has_playing_game: bool,
   is_inactive: bool,
) -> u8 {
   let next = crate::wasm_bridge::auto_dnd_on_presence_game(has_playing_game, status, is_inactive);
   if let Some(next) = next {
      let mapped = match next {
         phencord_sdk::types_v2_system::UserStatus::Online => {
            crate::plugins::api::actions::Status::Online
         },
         phencord_sdk::types_v2_system::UserStatus::Idle => {
            crate::plugins::api::actions::Status::Idle
         },
         phencord_sdk::types_v2_system::UserStatus::Dnd => {
            crate::plugins::api::actions::Status::Dnd
         },
         phencord_sdk::types_v2_system::UserStatus::Invisible => {
            crate::plugins::api::actions::Status::Invisible
         },
      };
      let _ = crate::actions::set_status(mapped, None);
   }
   if let Some(overridden) = crate::wasm_bridge::auto_dnd_status_override(has_playing_game, status)
   {
      return overridden;
   }
   crate::plugins::permissions_rpc_dev::auto_dnd_on_presence_game(has_playing_game, status);
   crate::plugins::permissions_rpc_dev::auto_dnd_status_override(has_playing_game, status)
      .unwrap_or(status)
}

#[repr(C, align(8))]
struct RawPresenceUpdate {
   activities_cap: usize,
   activities_ptr: *const u8,
   activities_len: usize,
   /// Since when nobody has touched the computer, zero while somebody does.
   since:          u64,
   afk:            u8,
   status:         u8,
   _pad:           [u8; 6],
}

const RAW_ACTIVITY_STRIDE: usize = 0x190;
const RAW_ACTIVITY_U64S: usize = RAW_ACTIVITY_STRIDE / std::mem::size_of::<u64>();
const _: () = assert!(RAW_ACTIVITY_STRIDE.is_multiple_of(std::mem::size_of::<u64>()));
/// `Option<ApplicationId>`: non-zero tag at `+0`, snowflake at `+8`.
const RAW_ACTIVITY_APP_ID_OFF: usize = 0x0;
/// `Arc<str>`: pointer to the `ArcInner` (two counters, then the text) and the
/// length.
const RAW_ACTIVITY_NAME_OFF: usize = 0x128;
const ARC_STR_DATA_OFF: usize = 0x10;
const RAW_ACTIVITY_KIND_OFF: usize = 0x18A;

/// Kind, name and application id of one live `Activity`.
///
/// # Safety
/// `elem` must point at an initialized Discord `Activity` (stride `0x190`).
unsafe fn read_activity<'a>(elem: *const u8) -> (u8, &'a str, Option<u64>) {
   // SAFETY: offsets inside one `Activity`, see the constants above.
   unsafe {
      let kind = *elem.add(RAW_ACTIVITY_KIND_OFF);
      let tag = elem
         .add(RAW_ACTIVITY_APP_ID_OFF)
         .cast::<u64>()
         .read_unaligned();
      let id = elem
         .add(RAW_ACTIVITY_APP_ID_OFF + 8)
         .cast::<u64>()
         .read_unaligned();
      let arc = elem
         .add(RAW_ACTIVITY_NAME_OFF)
         .cast::<*const u8>()
         .read_unaligned();
      let len = elem
         .add(RAW_ACTIVITY_NAME_OFF + 8)
         .cast::<usize>()
         .read_unaligned();
      let name = if !arc.is_null() && len <= 256 {
         let bytes = std::slice::from_raw_parts(arc.add(ARC_STR_DATA_OFF), len);
         std::str::from_utf8(bytes).unwrap_or("")
      } else {
         ""
      };
      (kind, name, (tag != 0 && id != 0).then_some(id))
   }
}

/// `true` for a "Playing" activity that is not published by Phencord's own
/// `CustomRPC` or `MusicRichPresence` (`own`, see
/// [`crate::rpc_ipc::own_rpc_app_ids`]).
fn is_detected_game(kind: u8, app_id: Option<u64>, own: (Option<u64>, Option<u64>)) -> bool {
   kind == 0 && (app_id.is_none() || (app_id != own.0 && app_id != own.1))
}

const SPOTIFY_SHOWN: u8 = 1;
const OTHER_ACTIVITY_SHOWN: u8 = 2;
/// What the last presence Discord composed showed besides Phencord's own RPC
/// activities.
static OUTGOING_ACTIVITIES: AtomicU8 = AtomicU8::new(0);

/// `SPOTIFY_SHOWN` for Discord's own Spotify activity, `OTHER_ACTIVITY_SHOWN`
/// for any other activity except Custom Status and the ones Phencord publishes
/// itself.
fn activity_flags(
   kind: u8,
   name: &str,
   app_id: Option<u64>,
   own: (Option<u64>, Option<u64>),
) -> u8 {
   let own_rpc = app_id.is_some() && (app_id == own.0 || app_id == own.1);
   if kind == 4 || own_rpc {
      0
   } else if kind == 2 && app_id.is_none() && name.eq_ignore_ascii_case("spotify") {
      SPOTIFY_SHOWN | OTHER_ACTIVITY_SHOWN
   } else {
      OTHER_ACTIVITY_SHOWN
   }
}

/// `(Spotify shown, another activity shown)` in the last presence Discord sent
/// (before any Phencord filter), for `MusicRichPresence`'s Hide With Spotify /
/// Hide With Activity.
#[cfg_attr(test, allow(dead_code))]
pub fn outgoing_activity_flags() -> (bool, bool) {
   let flags = OUTGOING_ACTIVITIES.load(Ordering::Acquire);
   (
      flags & SPOTIFY_SHOWN != 0,
      flags & OTHER_ACTIVITY_SHOWN != 0,
   )
}

/// Builds a rewritten copy of `presence` when activity filtering or
/// `AutoDndWhilePlaying` changes it. Keep the returned `Vec<u64>` alive across
/// the original host call so `copy.activities_ptr` remains valid.
///
/// # Safety
/// `presence` must be a non-null pointer to an initialized Discord
/// `PresenceUpdate`.
unsafe fn prepare_rewritten_presence(presence: *const u8) -> Option<(RawPresenceUpdate, Vec<u64>)> {
   // SAFETY: `presence` is a non-null `&PresenceUpdate` passed by Discord
   // Phoenix.
   let raw = unsafe { presence.cast::<RawPresenceUpdate>().read_unaligned() };
   // Sanity-check status enum (`0..=5`) and bounded activity count before
   // reading fields.
   if raw.status > 5 || raw.afk > 1 || raw.activities_len > 32 {
      return None;
   }

   let mut filtered_buf: Vec<u64> = Vec::new();
   let mut copy = RawPresenceUpdate {
      activities_cap: raw.activities_cap,
      activities_ptr: raw.activities_ptr,
      activities_len: raw.activities_len,
      since:          raw.since,
      afk:            raw.afk,
      status:         raw.status,
      _pad:           raw._pad,
   };

   let rewritten = panic::catch_unwind(AssertUnwindSafe(|| {
      let _hook = crate::actions::enter_hook_scope();
      let mut has_playing_game = false;
      let mut kept_indices: Vec<usize> = Vec::with_capacity(raw.activities_len);
      let mut filtered_any = false;
      let mut shown = 0u8;

      if raw.activities_len > 0 && !raw.activities_ptr.is_null() {
         let own_rpc = crate::rpc_ipc::own_rpc_app_ids();
         for idx in 0..raw.activities_len {
            // SAFETY: `idx < raw.activities_len` (<= 32) inside Discord's live
            // `Vec<Activity>`.
            let (kind, name, app_id) =
               unsafe { read_activity(raw.activities_ptr.add(idx * RAW_ACTIVITY_STRIDE)) };
            if is_detected_game(kind, app_id, own_rpc) {
               has_playing_game = true;
            }
            shown |= activity_flags(kind, name, app_id, own_rpc);
            if crate::wasm_bridge::should_filter_outbound_activity(kind, name, app_id)
               || crate::plugins::permissions_rpc_dev::should_filter_outbound_activity(
                  kind, name, app_id,
               )
            {
               filtered_any = true;
            } else {
               kept_indices.push(idx);
            }
         }
      }

      OUTGOING_ACTIVITIES.store(shown, Ordering::Release);

      let next_status =
         transform_outbound_presence_status(raw.status, has_playing_game, raw.since != 0);
      if !filtered_any && next_status == raw.status {
         return false;
      }

      copy.status = next_status;
      if filtered_any {
         // Bitwise-copy only kept elements into a temporary 8-byte-aligned
         // read-only buffer (`orig` only borrows `&PresenceUpdate` and never
         // drops or reallocates `activities`).
         filtered_buf.resize(kept_indices.len() * RAW_ACTIVITY_U64S, 0);
         let dst_base = filtered_buf.as_mut_ptr().cast::<u8>();
         for (dst_idx, src_idx) in kept_indices.iter().enumerate() {
            // SAFETY: `src_idx < raw.activities_len`, `dst_idx <
            // kept_indices.len()`, and `filtered_buf` is freshly allocated
            // (non-overlapping) and 8-byte aligned.
            unsafe {
               std::ptr::copy_nonoverlapping(
                  raw.activities_ptr.add(src_idx * RAW_ACTIVITY_STRIDE),
                  dst_base.add(dst_idx * RAW_ACTIVITY_STRIDE),
                  RAW_ACTIVITY_STRIDE,
               );
            }
         }
         copy.activities_ptr = if kept_indices.is_empty() {
            std::ptr::NonNull::<u64>::dangling().as_ptr().cast::<u8>()
         } else {
            filtered_buf.as_ptr().cast::<u8>()
         };
         copy.activities_len = kept_indices.len();
         copy.activities_cap = kept_indices.len();
      }
      true
   }))
   .unwrap_or(false);

   rewritten.then_some((copy, filtered_buf))
}

pub(super) unsafe extern "C" fn detour_presence_update_to_value(
   sret: *mut c_void,
   presence: *const u8,
) -> *mut c_void {
   let tramp = ORIG_PRESENCE_UPDATE.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_PRESENCE_UPDATE` was published by `attach_sret_into` for
   // `PresenceUpdate::to_value`.
   let orig: unsafe extern "C" fn(*mut c_void, *const u8) -> *mut c_void =
      unsafe { std::mem::transmute(tramp) };

   if !ACTIVE_PRESENCE.load(Ordering::Relaxed) || presence.is_null() {
      // SAFETY: Forwarding original host arguments to the trampoline.
      unsafe { orig(sret, presence) };
      return sret;
   }

   // SAFETY: `presence` is non-null and borrowed from Discord Phoenix.
   if let Some((copy, _filtered_buf)) = unsafe { prepare_rewritten_presence(presence) } {
      // SAFETY: `copy` and `_filtered_buf` remain live for the duration of
      // `orig(sret, &copy)`.
      unsafe { orig(sret, (&raw const copy).cast::<u8>()) };
   } else {
      // SAFETY: Forwarding original host arguments to the trampoline.
      unsafe { orig(sret, presence) };
   }
   sret
}

pub(super) unsafe extern "C" fn detour_presence_update_serialize(
   presence: *const u8,
   serializer: *mut c_void,
) -> *mut c_void {
   let tramp = ORIG_PRESENCE_UPDATE.load(Ordering::Acquire);
   if tramp == 0 {
      return std::ptr::null_mut();
   }
   // SAFETY: `ORIG_PRESENCE_UPDATE` was published by `attach_into` for
   // `impl Serialize for PresenceUpdate::serialize`.
   let orig: unsafe extern "C" fn(*const u8, *mut c_void) -> *mut c_void =
      unsafe { std::mem::transmute(tramp) };

   if !ACTIVE_PRESENCE.load(Ordering::Relaxed) || presence.is_null() {
      // SAFETY: Forwarding original host arguments to the trampoline.
      return unsafe { orig(presence, serializer) };
   }

   // SAFETY: `presence` is non-null and borrowed from Discord Phoenix.
   if let Some((copy, _filtered_buf)) = unsafe { prepare_rewritten_presence(presence) } {
      // SAFETY: `copy` and `_filtered_buf` remain live for the duration of
      // `orig(&copy, serializer)`.
      unsafe { orig((&raw const copy).cast::<u8>(), serializer) }
   } else {
      // SAFETY: Forwarding original host arguments to the trampoline.
      unsafe { orig(presence, serializer) }
   }
}

/// Fast pre-filter so unrelated Gateway events incur zero JSON parsing
/// overhead.
pub fn is_observed_gateway_event(event: &str) -> bool {
   if crate::wasm_bridge::is_gateway_event_observed(event) {
      return true;
   }
   match event {
      // High-volume or single-plugin events stay gated on the specific plugin
      // that reads them.
      "GUILD_MEMBER_LIST_UPDATE" => return crate::plugins::is_active("memberCount"),
      "MESSAGE_CREATE" | "RELATIONSHIP_UPDATE" => {
         return crate::plugins::is_active("typingIndicator");
      },
      "GUILD_MEMBER_UPDATE" => return crate::plugins::is_active("typingTweaks"),
      "USER_SETTINGS_PROTO_UPDATE" => return crate::plugins::is_active("plainFolderIcon"),
      // Also while the plugin restarts after a trap, or it misses who left.
      "PASSIVE_UPDATE_V2" => return crate::wasm_bridge::takes_events("userVoiceShow"),
      _ => {},
   }
   matches!(
      event,
      "READY"
         | "READY_SUPPLEMENTAL"
         | "RELATIONSHIP_ADD"
         | "RELATIONSHIP_REMOVE"
         | "GUILD_CREATE"
         | "GUILD_UPDATE"
         | "GUILD_DELETE"
         | "GUILD_ROLE_CREATE"
         | "GUILD_ROLE_UPDATE"
         | "GUILD_ROLE_DELETE"
         | "CHANNEL_CREATE"
         | "CHANNEL_UPDATE"
         | "CHANNEL_DELETE"
         | "CALL_CREATE"
         | "VOICE_STATE_UPDATE"
         | "VOICE_STATE_UPDATE_BATCH"
         | "STREAM_CREATE"
         | "STREAM_DELETE"
         | "PRESENCE_UPDATE"
         | "TYPING_START"
         | "MESSAGE_DELETE"
         | "MESSAGE_DELETE_BULK"
         | "MESSAGE_ACK"
         | "SESSIONS_REPLACE"
   )
}

/// Largest `READY` or `READY_SUPPLEMENTAL` payload read; other events stop at 2
/// MiB.
const MAX_READY_LEN: usize = 16 * 1024 * 1024;

#[derive(serde::Deserialize)]
struct ReadyAccount {
   user: ReadyUser,
}

#[derive(serde::Deserialize)]
struct ReadyUser {
   id: serde_json::Value,
}

/// `READY.user.id`, read without building the rest of the payload (guilds,
/// users, settings).
pub(super) fn ready_account(raw: &[u8]) -> Option<u64> {
   let id = serde_json::from_slice::<ReadyAccount>(raw).ok()?.user.id;
   id.as_str()
      .and_then(|s| s.trim().parse().ok())
      .or_else(|| id.as_u64())
      .filter(|&id| id != 0)
}

/// Keeps what Discord says about the signed-in accounts for incoming plugins
/// and for plugins switched on later. Most events cost a few name comparisons.
fn keep_session(connection: usize, event: &str, raw: &[u8]) {
   let is_ready = event == "READY";
   let short = raw.len() <= MAX_READY_LEN;
   let mut account = None;
   if is_ready && short {
      let started = std::time::Instant::now();
      account = ready_account(raw);
      if let Some(user) = account {
         crate::plugins::note_ready_account(connection, user);
         log::info!(
            "plugin_bus: signed-in account read from READY ({} KiB in {} us)",
            raw.len() / 1024,
            started.elapsed().as_micros()
         );
      }
   }
   // Of a `READY` without an account only the fact that it came is kept.
   if is_ready || short {
      crate::wasm_bridge::remember_gateway_event(connection, account, event, raw);
   }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "C" fn detour_gateway_dispatch(
   observers_ptr: usize,
   observers_len: usize,
   state: usize,
   event_ptr: *const u8,
   event_len: usize,
   payload_ptr: *const u8,
   payload_len: usize,
   extra0: usize,
   extra1: usize,
) {
   let tramp = ORIG_GATEWAY_DISPATCH.load(Ordering::Acquire);
   if tramp == 0 {
      return;
   }
   // SAFETY: `ORIG_GATEWAY_DISPATCH` was published by `attach_into` for the
   // Gateway dispatch observer.
   let orig: unsafe extern "C" fn(
      usize,
      usize,
      usize,
      *const u8,
      usize,
      *const u8,
      usize,
      usize,
      usize,
   ) = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe {
      orig(
         observers_ptr,
         observers_len,
         state,
         event_ptr,
         event_len,
         payload_ptr,
         payload_len,
         extra0,
         extra1,
      );
   }

   let keeps_accounts = ACTIVE_ACCOUNTS.load(Ordering::Relaxed);
   let spoilers_on =
      super::wave3_policy::is_policy_enabled(super::wave3_policy::POLICY_REVEAL_ALL_SPOILERS);
   if !(ACTIVE_GATEWAY.load(Ordering::Relaxed) || keeps_accounts || spoilers_on)
      || event_ptr.is_null()
      || payload_ptr.is_null()
      || !(1..=64).contains(&event_len)
      || payload_len < 2
   {
      return;
   }

   let _ = panic::catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: `event_ptr`/`event_len` is a valid non-null UTF-8 slice
      // borrowed from the caller.
      let ev_bytes = unsafe { std::slice::from_raw_parts(event_ptr, event_len) };
      let Ok(event) = std::str::from_utf8(ev_bytes) else {
         return;
      };
      if keeps_accounts {
         // SAFETY: `payload_ptr`/`payload_len` is a valid byte slice borrowed
         // from the caller.
         keep_session(state, event, unsafe {
            std::slice::from_raw_parts(payload_ptr, payload_len)
         });
      }
      // Asked for after the event is kept: a plugin that is switched on now
      // hears it here or with the account.
      if !ACTIVE_GATEWAY.load(Ordering::Acquire) {
         if spoilers_on {
            // SAFETY: `payload_ptr`/`payload_len` is a valid byte slice
            // borrowed from the caller.
            let raw = unsafe { std::slice::from_raw_parts(payload_ptr, payload_len) };
            super::spoiler_reveal::record_gateway_message_bytes(ev_bytes, raw);
         }
         return;
      }
      if !is_observed_gateway_event(event) {
         if spoilers_on && payload_len <= super::spoiler_reveal::MAX_SPOILER_EVENT_LEN {
            // SAFETY: `payload_ptr`/`payload_len` is a valid bounded byte
            // slice borrowed from the caller.
            let raw = unsafe { std::slice::from_raw_parts(payload_ptr, payload_len) };
            super::spoiler_reveal::record_gateway_message_bytes(ev_bytes, raw);
         }
         return;
      }
      let max_len = if matches!(event, "READY" | "READY_SUPPLEMENTAL") {
         MAX_READY_LEN
      } else {
         2 * 1024 * 1024
      };
      if payload_len > max_len {
         return;
      }
      // SAFETY: `payload_ptr`/`payload_len` is a valid bounded byte slice
      // borrowed from the caller.
      let raw = unsafe { std::slice::from_raw_parts(payload_ptr, payload_len) };
      if let Ok(val) = serde_json::from_slice::<serde_json::Value>(raw) {
         if spoilers_on {
            super::spoiler_reveal::record_gateway_message_value(event, &val);
         }
         crate::plugins::dispatch_gateway_event_from(state, event, &val);
      }
   }));
}

#[cfg(test)]
mod tests {
   use super::*;

   /// One `Activity` with an `Arc<str>` name laid out like Discord's
   /// (`ArcInner` counters first).
   fn fake_activity(kind: u8, name: &str, app_id: Option<u64>) -> (Vec<u64>, Vec<u64>) {
      let mut arc = vec![1u64, 1u64];
      let mut text = name.as_bytes().to_vec();
      text.resize(text.len().next_multiple_of(8), 0);
      arc.extend(
         text
            .chunks(8)
            .map(|c| u64::from_le_bytes(c.try_into().unwrap())),
      );
      let mut elem = vec![0u64; RAW_ACTIVITY_U64S];
      if let Some(id) = app_id {
         elem[RAW_ACTIVITY_APP_ID_OFF / 8] = 1;
         elem[RAW_ACTIVITY_APP_ID_OFF / 8 + 1] = id;
      }
      elem[RAW_ACTIVITY_NAME_OFF / 8] = arc.as_ptr() as u64;
      elem[RAW_ACTIVITY_NAME_OFF / 8 + 1] = name.len() as u64;
      let bytes = elem.as_mut_ptr().cast::<u8>();
      // SAFETY: `RAW_ACTIVITY_KIND_OFF < RAW_ACTIVITY_STRIDE`, inside `elem`.
      unsafe { *bytes.add(RAW_ACTIVITY_KIND_OFF) = kind };
      (elem, arc)
   }

   #[test]
   fn activity_name_is_read_after_the_arc_counters() {
      let (elem, _arc) = fake_activity(2, "Spotify", None);
      // SAFETY: `elem` is a fully initialized fake `Activity`.
      let (kind, name, app_id) = unsafe { read_activity(elem.as_ptr().cast()) };
      assert_eq!((kind, name, app_id), (2, "Spotify", None));

      let (elem, _arc) = fake_activity(0, "Lab Game", Some(1_108_588_077_900_898_414));
      // SAFETY: `elem` is a fully initialized fake `Activity`.
      let (kind, name, app_id) = unsafe { read_activity(elem.as_ptr().cast()) };
      assert_eq!(
         (kind, name, app_id),
         (0, "Lab Game", Some(1_108_588_077_900_898_414))
      );
   }

   #[test]
   fn spotify_and_other_activities_are_told_apart() {
      let own = (Some(7), Some(8));
      assert_eq!(
         activity_flags(2, "Spotify", None, own),
         SPOTIFY_SHOWN | OTHER_ACTIVITY_SHOWN
      );
      assert_eq!(
         activity_flags(2, "Spotify", Some(9), own),
         OTHER_ACTIVITY_SHOWN
      );
      assert_eq!(
         activity_flags(0, "Lab Game", Some(9), own),
         OTHER_ACTIVITY_SHOWN
      );
      assert_eq!(activity_flags(2, "Music", Some(8), own), 0);
      assert_eq!(activity_flags(0, "My Status", Some(7), own), 0);
      assert_eq!(activity_flags(4, "Custom Status", None, own), 0);
   }

   #[test]
   fn phencord_rpc_activities_are_not_games() {
      let own = (Some(7), Some(8));
      assert!(is_detected_game(0, None, own));
      assert!(is_detected_game(0, Some(9), own));
      assert!(!is_detected_game(0, Some(7), own));
      assert!(!is_detected_game(0, Some(8), own));
      assert!(!is_detected_game(2, Some(9), own));
      assert!(is_detected_game(0, Some(7), (None, None)));
   }

   #[test]
   fn filtered_activity_pointers_are_8_byte_aligned() {
      let empty = std::ptr::NonNull::<u64>::dangling().as_ptr().cast::<u8>();
      assert!((empty as usize).is_multiple_of(8));
      let buf = vec![0u64; RAW_ACTIVITY_U64S * 2];
      assert!((buf.as_ptr().cast::<u8>() as usize).is_multiple_of(8));
      assert_eq!(
         buf.len() * std::mem::size_of::<u64>(),
         RAW_ACTIVITY_STRIDE * 2
      );
   }

   /// The status from before a game comes back although Discord has called the
   /// account idle in between.
   #[test]
   fn an_idle_computer_is_not_taken_for_a_picked_status() {
      const ID: &str = "autoDndWhilePlaying.discordDesktop";
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      let discord = crate::actions::tests_store::StoreActionsTestGuard::new();
      discord.set_full_addrs();
      crate::plugins::reset_for_tests();
      let policy = phencord_sdk::types_v2_system::AutoDndPolicy {
         enabled:           true,
         exclude_invisible: true,
         target_status:     phencord_sdk::types_v2_system::UserStatus::Online,
      };
      crate::wasm_bridge::set_auto_dnd_policy(ID, Some(&policy)).unwrap();
      let (game, _arc) = fake_activity(0, "Lab Game", Some(42));
      let says = |status: u8, has_game: bool, since: u64| {
         let activities_len = usize::from(has_game);
         let presence = RawPresenceUpdate {
            activities_cap: activities_len,
            activities_ptr: game.as_ptr().cast::<u8>(),
            activities_len,
            since,
            afk: 0,
            status,
            _pad: [0; 6],
         };
         // SAFETY: `presence` and the game it points at outlive the call.
         let _ = unsafe { prepare_rewritten_presence((&raw const presence).cast()) };
         discord.drain();
         discord.take_action_calls()
      };
      let set = |code: u8| vec![("set_status".to_owned(), format!("{code}:255"))];
      let (online, idle, dnd) = (0, 1, 2);
      assert_eq!(says(dnd, true, 0), set(online));
      assert_eq!(says(online, true, 0), []);
      assert_eq!(says(idle, true, 1_798_000_000_000), []);
      assert_eq!(says(online, false, 0), set(dnd));
      crate::plugins::reset_for_tests();
   }

   #[test]
   fn presence_update_detours_preserve_abi_and_rewrite_copy() {
      use std::cell::Cell;

      thread_local! {
         static SERIALIZE_SEEN: Cell<Option<(usize, usize, u8, usize)>> = const { Cell::new(None) };
         static SERIALIZE_RET: Cell<usize> = const { Cell::new(0) };
         static TO_VALUE_SEEN: Cell<Option<(usize, usize, u8, usize)>> = const { Cell::new(None) };
      }

      unsafe extern "C" fn fake_serialize(
         presence: *const u8,
         serializer: *mut c_void,
      ) -> *mut c_void {
         // SAFETY: `presence` points to `RawPresenceUpdate` passed by the test.
         let raw = unsafe { presence.cast::<RawPresenceUpdate>().read_unaligned() };
         SERIALIZE_SEEN.with(|c| {
            c.set(Some((
               presence as usize,
               serializer as usize,
               raw.status,
               raw.activities_len,
            )));
         });
         SERIALIZE_RET.with(Cell::get) as *mut c_void
      }

      unsafe extern "C" fn fake_to_value(sret: *mut c_void, presence: *const u8) -> *mut c_void {
         // SAFETY: `presence` points to `RawPresenceUpdate` passed by the test.
         let raw = unsafe { presence.cast::<RawPresenceUpdate>().read_unaligned() };
         TO_VALUE_SEEN.with(|c| {
            c.set(Some((
               sret as usize,
               presence as usize,
               raw.status,
               raw.activities_len,
            )));
         });
         sret
      }

      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      let prev_orig = ORIG_PRESENCE_UPDATE.load(Ordering::Acquire);
      let prev_active = ACTIVE_PRESENCE.load(Ordering::Acquire);
      crate::wasm_bridge::reset_for_tests();

      let (game_elem, _arc) = fake_activity(0, "Lab Game", Some(42));
      let input = RawPresenceUpdate {
         activities_cap: 1,
         activities_ptr: game_elem.as_ptr().cast::<u8>(),
         activities_len: 1,
         since:          0,
         afk:            0,
         status:         0, // online
         _pad:           [0; 6],
      };
      let input_ptr = (&raw const input).cast::<u8>();
      let mut sret_slot = 0usize;
      let sret_ptr = (&raw mut sret_slot).cast::<c_void>();
      let mut ser_slot = 0x1234usize;
      let ser_ptr = (&raw mut ser_slot).cast::<c_void>();

      // Active `autoDndWhilePlaying` forces DND (`2`) on a copy.
      crate::wasm_bridge::set_auto_dnd_policy(
         "autoDndWhilePlaying.discordDesktop",
         Some(&phencord_sdk::types_v2_system::AutoDndPolicy {
            enabled:           true,
            exclude_invisible: false,
            target_status:     phencord_sdk::types_v2_system::UserStatus::Dnd,
         }),
      )
      .unwrap();
      ACTIVE_PRESENCE.store(true, Ordering::Release);

      // 1. `Serialize::serialize`: preserves `serializer` verbatim, passes
      //    copy, and returns `orig`'s exact `*mut c_void` (both null and error
      //    ptr).
      ORIG_PRESENCE_UPDATE.store(fake_serialize as *const () as usize, Ordering::Release);
      SERIALIZE_RET.with(|c| c.set(0));
      // SAFETY: `ORIG_PRESENCE_UPDATE` holds `fake_serialize`.
      let ret_ok = unsafe { detour_presence_update_serialize(input_ptr, ser_ptr) };
      assert!(ret_ok.is_null());
      let (seen_p, seen_ser, seen_status, seen_len) =
         SERIALIZE_SEEN.with(Cell::get).expect("fake_serialize ran");
      assert_ne!(
         seen_p, input_ptr as usize,
         "rewritten presence must use copy"
      );
      assert_eq!(
         seen_ser, ser_ptr as usize,
         "serializer pointer must be unchanged"
      );
      assert_eq!((seen_status, seen_len), (2, 1));

      let err_sentinel = 0xDEAD_BEEFusize;
      SERIALIZE_RET.with(|c| c.set(err_sentinel));
      // SAFETY: `ORIG_PRESENCE_UPDATE` holds `fake_serialize`.
      let ret_err = unsafe { detour_presence_update_serialize(input_ptr, ser_ptr) };
      assert_eq!(ret_err as usize, err_sentinel);

      // 2. Legacy `to_value(sret, presence)`: preserves `sret` and passes copy.
      ORIG_PRESENCE_UPDATE.store(fake_to_value as *const () as usize, Ordering::Release);
      // SAFETY: `ORIG_PRESENCE_UPDATE` holds `fake_to_value`.
      let ret_sret = unsafe { detour_presence_update_to_value(sret_ptr, input_ptr) };
      assert_eq!(ret_sret, sret_ptr);
      let (seen_sret, seen_p, seen_status, seen_len) =
         TO_VALUE_SEEN.with(Cell::get).expect("fake_to_value ran");
      assert_eq!(seen_sret, sret_ptr as usize);
      assert_ne!(seen_p, input_ptr as usize);
      assert_eq!((seen_status, seen_len), (2, 1));

      crate::wasm_bridge::reset_for_tests();
      ORIG_PRESENCE_UPDATE.store(prev_orig, Ordering::Release);
      ACTIVE_PRESENCE.store(prev_active, Ordering::Release);
   }
}
