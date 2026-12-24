//! Keeps messages on screen after they are deleted.
//!
//! While `POLICY_KEEP_DELETED` is on, Discord's `MESSAGE_DELETE` handler is
//! skipped for messages seen before. Own deletes, bulk deletes and deletes
//! found after a reconnect take the message out of its channel by themselves,
//! so that function is skipped too. Messages never seen and ephemeral ones are
//! deleted as usual. Ids are kept in RAM only.

use std::{
   collections::{
      HashSet,
      VecDeque,
   },
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use serde::Deserialize;

use super::{
   install_plugin_hooks::attach_once,
   retry::SyncOutcome,
   wave3_policy::{
      POLICY_KEEP_DELETED,
      is_policy_enabled,
   },
};
use crate::wasm_bridge::store_view::{
   self,
   Ignored,
};

const MAX_SEEN: usize = 16_384;
/// A delete carries three ids.
const MAX_DELETE_LEN: usize = 1_024;
const MAX_MESSAGE_LEN: usize = 2 * 1024 * 1024;
const FLAG_EPHEMERAL: u64 = 1 << 6;
/// In Vencord one plugin logs edits and deletes; here this one has the settings
/// for whom to leave out.
const SETTINGS_OF: &str = "messageLogger";
/// Success result of the handler.
const HANDLED: i64 = -2;

static ORIG: AtomicUsize = AtomicUsize::new(0);
static ORIG_REMOVE: AtomicUsize = AtomicUsize::new(0);
static KEPT: AtomicUsize = AtomicUsize::new(0);
/// Messages whose removal plugins were told about.
static TOLD: LazyLock<Mutex<Seen>> = LazyLock::new(|| Mutex::new(Seen::default()));
static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(|| Mutex::new(Seen::default()));

/// Ids of messages, oldest first.
#[derive(Default)]
struct Seen {
   ids:   HashSet<u64>,
   order: VecDeque<u64>,
}

impl Seen {
   /// Whether `id` is new.
   fn add(&mut self, id: u64) -> bool {
      if !self.ids.insert(id) {
         return false;
      }
      self.order.push_back(id);
      if self.order.len() > MAX_SEEN {
         if let Some(oldest) = self.order.pop_front() {
            self.ids.remove(&oldest);
         }
      }
      true
   }
}

/// The author tells a message from other objects that have an id.
#[derive(Deserialize)]
struct MessageHead<'a> {
   #[serde(borrow)]
   id:         &'a str,
   #[serde(borrow)]
   author:     AuthorHead<'a>,
   #[serde(default)]
   flags:      u64,
   #[serde(default, borrow)]
   channel_id: Option<&'a str>,
   /// Not in the pages of a channel.
   #[serde(default, borrow)]
   guild_id:   Option<&'a str>,
}

#[derive(Deserialize)]
struct AuthorHead<'a> {
   #[serde(borrow)]
   id:  &'a str,
   #[serde(default)]
   bot: Option<bool>,
}

#[derive(Deserialize)]
struct DeleteHead<'a> {
   #[serde(borrow)]
   id: &'a str,
}

/// Remembers the id of a parsed message.
pub(super) fn record_message(raw: &[u8]) {
   if raw.len() <= MAX_MESSAGE_LEN {
      let ignored = store_view::ignored(SETTINGS_OF);
      if let Some(id) = message_id(raw, &ignored) {
         SEEN.lock().unwrap_or_else(PoisonError::into_inner).add(id);
      }
   }
}

/// Deleted messages Discord got back: it finds out by itself that the server
/// does not have them.
pub(super) fn remember(ids: &[u64]) {
   let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
   for &id in ids {
      seen.add(id);
   }
}

/// Tells the plugin with a field of the message that it is not kept, so that
/// it is not saved either. Discord ignores fields it does not know.
pub(super) fn note_ignored(message: &mut serde_json::Value) {
   if !is_policy_enabled(POLICY_KEEP_DELETED) {
      return;
   }
   let id = message.get("id").and_then(serde_json::Value::as_str);
   let Some(id) = id.and_then(|id| id.parse().ok()) else {
      return;
   };
   let is_seen = {
      let seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
      seen.ids.contains(&id)
   };
   if let Some(fields) = message.as_object_mut().filter(|_| !is_seen) {
      fields.insert("phencord_ignored".to_owned(), true.into());
   }
}

fn message_id(raw: &[u8], ignored: &Ignored) -> Option<u64> {
   let msg: MessageHead<'_> = serde_json::from_slice(raw).ok()?;
   let author = msg.author.id;
   let is_own = || {
      author
         .parse()
         .is_ok_and(crate::plugins::api::is_own_account)
   };
   let among = [Some(author), msg.channel_id, msg.guild_id];
   let is_listed = among
      .iter()
      .zip(&ignored.ids)
      .any(|(id, ids)| id.is_some_and(|id| ids.split(',').any(|listed| listed.trim() == id)));
   if is_listed || (ignored.bots && msg.author.bot == Some(true)) || (ignored.own && is_own()) {
      return None;
   }
   // "Dismiss message" removes ephemeral ones.
   (msg.flags & FLAG_EPHEMERAL == 0)
      .then(|| msg.id.parse().ok())
      .flatten()
}

fn should_keep(name: &[u8], payload: &[u8], seen: &Seen) -> bool {
   name == b"MESSAGE_DELETE"
      && payload.len() <= MAX_DELETE_LEN
      && serde_json::from_slice::<DeleteHead<'_>>(payload)
         .ok()
         .and_then(|d| d.id.parse().ok())
         .is_some_and(|id| seen.ids.contains(&id))
}

/// Event of one Gateway dispatch, as Discord passes it to its handlers.
#[repr(C)]
struct RawEvent {
   name:        *const u8,
   name_len:    usize,
   payload:     *const u8,
   payload_len: usize,
}

type HandlerFn =
   unsafe extern "C" fn(*mut i64, *mut c_void, *const RawEvent, *mut c_void) -> *mut i64;

/// `remove(channel, message_id) -> removed`.
type RemoveFn = unsafe extern "C" fn(*mut c_void, u64) -> u8;

/// Attaches the hooks once the policy is on.
///
/// # Safety
/// `rva` and `remove_rva` must be the handler and the function that takes a
/// message out of a channel, found by the scanner in the module at `base_live`.
pub(super) unsafe fn sync_hook(
   base_live: usize,
   rva: Option<u64>,
   remove_rva: Option<u64>,
   outcome: &mut SyncOutcome,
) {
   if is_policy_enabled(POLICY_KEEP_DELETED)
      && ORIG_REMOVE.load(Ordering::Acquire) == 0
      && remove_rva.is_some()
   {
      // SAFETY: Upheld by the caller; the scanner checked the function's code.
      let attached = unsafe {
         attach_once(
            base_live,
            remove_rva,
            detour_remove as *const () as usize,
            &ORIG_REMOVE,
            false,
            outcome,
         )
      };
      if attached {
         log::info!("keep_deleted: attached the hook for own deletes");
      }
   }
   if !is_policy_enabled(POLICY_KEEP_DELETED) || ORIG.load(Ordering::Acquire) != 0 {
      return;
   }
   if rva.is_none() {
      log::warn!("keep_deleted: the MESSAGE_DELETE handler was not found on this Discord build");
      return;
   }
   // SAFETY: Upheld by the caller; the scanner checked the handler's ABI.
   if unsafe {
      attach_once(
         base_live,
         rva,
         detour_delete as *const () as usize,
         &ORIG,
         true,
         outcome,
      )
   } {
      log::info!("keep_deleted: attached MESSAGE_DELETE hook");
   }
}

/// Whether the user cleared this message: then Discord may take it out.
fn is_cleared(id: u64) -> bool {
   let cleared = |entries: &_| super::message_page::is_cleared(entries, id);
   store_view::with_entries("keepDeleted", cleared).unwrap_or(false)
}

unsafe extern "C" fn detour_remove(channel: *mut c_void, id: u64) -> u8 {
   let keep = is_policy_enabled(POLICY_KEEP_DELETED)
      && panic::catch_unwind(|| {
         let is_seen = {
            let seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
            seen.ids.contains(&id)
         };
         is_seen && !is_cleared(id)
      })
      .unwrap_or(false);
   if keep {
      let _ = panic::catch_unwind(|| {
         let new = TOLD.lock().unwrap_or_else(PoisonError::into_inner).add(id);
         if new {
            // Not every way here comes with a Gateway event.
            let data = serde_json::json!({ "id": id.to_string() });
            crate::wasm_bridge::dispatch_gateway_event("MESSAGE_DELETE", &data);
         }
      });
      return 0;
   }
   // SAFETY: `ORIG_REMOVE` holds the trampoline of a function with this ABI,
   // published before the hook becomes active.
   let orig: RemoveFn = unsafe { std::mem::transmute(ORIG_REMOVE.load(Ordering::Acquire)) };
   // SAFETY: Forwards the original arguments.
   unsafe { orig(channel, id) }
}

unsafe extern "C" fn detour_delete(
   sret: *mut i64,
   state: *mut c_void,
   event: *const RawEvent,
   out: *mut c_void,
) -> *mut i64 {
   let keep = is_policy_enabled(POLICY_KEEP_DELETED)
      && !sret.is_null()
      && panic::catch_unwind(AssertUnwindSafe(|| {
         // SAFETY: Discord passes a borrowed event that outlives this call.
         let Some(ev) = (unsafe { event.as_ref() }) else {
            return false;
         };
         if ev.name.is_null() || ev.payload.is_null() || ev.name_len > 64 {
            return false;
         }
         if ev.payload_len > MAX_DELETE_LEN {
            return false;
         }
         // SAFETY: Both are live, non-null slices of the borrowed event.
         let (name, payload) = unsafe {
            (
               std::slice::from_raw_parts(ev.name, ev.name_len),
               std::slice::from_raw_parts(ev.payload, ev.payload_len),
            )
         };
         let seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
         should_keep(name, payload, &seen)
      }))
      .unwrap_or(false);
   if keep {
      if KEPT.fetch_add(1, Ordering::Relaxed) == 0 {
         log::info!("keep_deleted: kept the first deleted message");
      }
      // SAFETY: `sret` is the caller's result slot; success is this one write.
      unsafe { sret.write(HANDLED) };
      return sret;
   }
   // The trampoline is published before the hook becomes active.
   // SAFETY: `ORIG` holds the trampoline of a function with this ABI.
   let orig: HandlerFn = unsafe { std::mem::transmute(ORIG.load(Ordering::Acquire)) };
   // SAFETY: Forwards the original arguments.
   unsafe { orig(sret, state, event, out) }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn message(id: u64, author: u64) -> Vec<u8> {
      format!(
         r#"{{"type":0,"content":"a \"b\" \n c","author":{{"username":"x\u00e9","id":"{author}"}},"id":"{id}"}}"#
      )
      .into_bytes()
   }

   #[test]
   fn only_messages_are_remembered() {
      let message_id = |raw: &[u8]| super::message_id(raw, &Ignored::default());
      assert_eq!(message_id(&message(7, 2)), Some(7));
      assert_eq!(message_id(br#"{"id":"7"}"#), None);
      assert_eq!(message_id(b"[]"), None);
      let flagged = |flags| format!(r#"{{"id":"7","author":{{"id":"2"}},"flags":{flags}}}"#);
      assert_eq!(message_id(flagged(4).as_bytes()), Some(7));
      assert_eq!(message_id(flagged(64).as_bytes()), None, "ephemeral");
   }

   #[test]
   fn whom_the_user_ignores_is_not_kept() {
      let raw = br#"{"id":"7","author":{"id":"2","bot":true},"channel_id":"3","guild_id":"4"}"#;
      let kept = |ids: [&str; 3], bots| {
         let ignored = Ignored {
            bots,
            own: false,
            ids: ids.map(str::to_owned),
         };
         message_id(raw, &ignored).is_some()
      };
      assert!(kept(["", "", ""], false));
      assert!(kept(["3,22", "2, 4", "2"], false));
      assert!(!kept(["", "", ""], true));
      assert!(!kept(["1, 2", "", ""], false));
      assert!(!kept(["", "3", ""], false));
      assert!(!kept(["", "", "5,4 "], false));
   }

   #[test]
   fn only_single_deletes_of_remembered_messages_are_skipped() {
      let mut seen = Seen::default();
      seen.add(7);
      let del = |id: &str| format!(r#"{{"id":"{id}","channel_id":"5"}}"#).into_bytes();
      assert!(should_keep(b"MESSAGE_DELETE", &del("7"), &seen));
      assert!(!should_keep(b"MESSAGE_DELETE", &del("8"), &seen));
      assert!(!should_keep(b"MESSAGE_DELETE", b"nonsense", &seen));
      assert!(!should_keep(b"MESSAGE_DELETE_BULK", &del("7"), &seen));
   }

   #[test]
   fn memory_is_bounded() {
      let mut seen = Seen::default();
      for id in 0..(MAX_SEEN as u64 + 10) {
         seen.add(id);
         seen.add(id);
      }
      assert_eq!((seen.ids.len(), seen.order.len()), (MAX_SEEN, MAX_SEEN));
      assert!(!seen.ids.contains(&9));
      assert!(seen.ids.contains(&10));
   }

   #[test]
   fn seen_messages_stay_in_their_channel() {
      use crate::plugin_bus::wave3_policy::set_policy_state;
      unsafe extern "C" fn orig(_: *mut c_void, _: u64) -> u8 {
         1
      }
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      SEEN.lock().unwrap_or_else(PoisonError::into_inner).add(87);
      ORIG_REMOVE.store(orig as *const () as usize, Ordering::Release);
      // SAFETY: `orig` ignores its arguments.
      let call = |id| unsafe { detour_remove(std::ptr::null_mut(), id) };
      set_policy_state(POLICY_KEEP_DELETED, 200, 0);
      assert_eq!((call(87), call(88)), (0, 1));
      set_policy_state(0, 200, 0);
      assert_eq!(call(87), 1, "off");
      ORIG_REMOVE.store(0, Ordering::Release);
   }

   #[test]
   fn detour_reports_success_without_calling_discord() {
      use crate::plugin_bus::wave3_policy::set_policy_state;
      unsafe extern "C" fn orig(
         sret: *mut i64,
         _: *mut c_void,
         _: *const RawEvent,
         _: *mut c_void,
      ) -> *mut i64 {
         // SAFETY: The test passes a live slot.
         unsafe { sret.write(99) };
         sret
      }
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      SEEN.lock().unwrap_or_else(PoisonError::into_inner).add(77);
      ORIG.store(orig as *const () as usize, Ordering::Release);
      let call = |id: &str| {
         let (name, payload) = (b"MESSAGE_DELETE", format!(r#"{{"id":"{id}"}}"#));
         let event = RawEvent {
            name:        name.as_ptr(),
            name_len:    name.len(),
            payload:     payload.as_ptr(),
            payload_len: payload.len(),
         };
         let mut slot = 0_i64;
         // SAFETY: All pointers are live for the call.
         unsafe {
            detour_delete(
               &raw mut slot,
               std::ptr::null_mut(),
               &raw const event,
               std::ptr::null_mut(),
            )
         };
         slot
      };
      set_policy_state(POLICY_KEEP_DELETED, 200, 0);
      assert_eq!((call("77"), call("78")), (HANDLED, 99));
      set_policy_state(0, 200, 0);
      assert_eq!(call("77"), 99, "off");
      ORIG.store(0, Ordering::Release);
   }
}
