//! Keeps messages of other people on screen after they are deleted.
//!
//! While `POLICY_KEEP_DELETED` is on, Discord's `MESSAGE_DELETE` handler is
//! skipped for messages seen from somebody else. Everything else is deleted as
//! usual: own messages, messages of an unknown author, and bulk deletes. Ids
//! are kept in RAM only.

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

const MAX_SEEN: usize = 16_384;
/// A delete carries three ids.
const MAX_DELETE_LEN: usize = 1_024;
const MAX_MESSAGE_LEN: usize = 2 * 1024 * 1024;
/// Success result of the handler.
const HANDLED: i64 = -2;

static ORIG: AtomicUsize = AtomicUsize::new(0);
static KEPT: AtomicUsize = AtomicUsize::new(0);
static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(|| Mutex::new(Seen::default()));

/// Ids of messages written by somebody else, oldest first.
#[derive(Default)]
struct Seen {
   ids:   HashSet<u64>,
   order: VecDeque<u64>,
}

impl Seen {
   fn add(&mut self, id: u64) {
      if !self.ids.insert(id) {
         return;
      }
      self.order.push_back(id);
      if self.order.len() > MAX_SEEN {
         if let Some(oldest) = self.order.pop_front() {
            self.ids.remove(&oldest);
         }
      }
   }
}

#[derive(Deserialize)]
struct MessageHead<'a> {
   #[serde(borrow)]
   id:     &'a str,
   #[serde(borrow)]
   author: AuthorHead<'a>,
}

#[derive(Deserialize)]
struct AuthorHead<'a> {
   #[serde(borrow)]
   id: &'a str,
}

#[derive(Deserialize)]
struct DeleteHead<'a> {
   #[serde(borrow)]
   id: &'a str,
}

/// Remembers the id of a parsed message, if somebody else wrote it.
pub(super) fn record_message(raw: &[u8]) {
   if raw.len() <= MAX_MESSAGE_LEN {
      if let Some(id) = foreign_message_id(raw, &crate::plugins::signed_in_accounts()) {
         SEEN.lock().unwrap_or_else(PoisonError::into_inner).add(id);
      }
   }
}

fn foreign_message_id(raw: &[u8], own: &[u64]) -> Option<u64> {
   let msg: MessageHead<'_> = serde_json::from_slice(raw).ok()?;
   let author: u64 = msg.author.id.parse().ok()?;
   (!own.is_empty() && !own.contains(&author))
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

/// Attaches the handler hook once the policy is on.
///
/// # Safety
/// `rva` must be the handler found by the scanner in the module at `base_live`.
pub(super) unsafe fn sync_hook(base_live: usize, rva: Option<u64>, outcome: &mut SyncOutcome) {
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

   const ME: u64 = 1;

   fn message(id: u64, author: u64) -> Vec<u8> {
      format!(
         r#"{{"type":0,"content":"a \"b\" \n c","author":{{"username":"x\u00e9","id":"{author}"}},"id":"{id}"}}"#
      )
      .into_bytes()
   }

   #[test]
   fn only_messages_of_others_are_remembered() {
      assert_eq!(foreign_message_id(&message(7, 2), &[ME]), Some(7));
      assert_eq!(foreign_message_id(&message(7, ME), &[ME]), None);
      assert_eq!(foreign_message_id(&message(7, ME), &[3, ME]), None);
      assert_eq!(
         foreign_message_id(&message(7, 2), &[]),
         None,
         "unknown account"
      );
      assert_eq!(foreign_message_id(br#"{"id":"7"}"#, &[ME]), None);
      assert_eq!(foreign_message_id(b"[]", &[ME]), None);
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
