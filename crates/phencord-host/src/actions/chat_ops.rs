//! Fail-closed wrapper around Discord Phoenix's `ChatPaneOps` global singleton
//! (`TypeId` at `chat_pane_ops_typeid_rva`, getter `chat_pane_ops_get_rva`,
//! Reply slot `+0x00`, Edit slot `+0x10`).
//!
//! Deliberately does NOT dispatch `chat::ChatStartEdit` blind (its 17-byte
//! payload is not statically proven past the indirect `blr x8` at `0x411df2c`)
//! and does NOT invoke `ChatPaneOps` slots with a guessed `ChatPaneView*` or
//! fabricated `EntityId(0, 0)`. Until a live `ChatPaneViewHandle` source is
//! verified and wired, [`start_reply`] and [`start_edit`] fail closed (`false`)
//! synchronously so callers can execute safe fallbacks (such as
//! `actions::composer_mention` for Reply).

use std::sync::{
   PoisonError,
   RwLock,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
use super::abi::{
   self,
   OutBuf,
};
use super::app;

#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
const CHAT_PANE_OPS_BYTES: usize = 0xB0;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
const CHAT_PANE_OPS_OUT_BYTES: usize = 0xC0;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
#[cfg_attr(not(test), allow(dead_code))]
const CHAT_PANE_OPS_REPLY_OFF: usize = 0x00;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
#[cfg_attr(not(test), allow(dead_code))]
const CHAT_PANE_OPS_EDIT_OFF: usize = 0x10;

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
struct ChatPaneOpsAddrs {
   typeid_va: usize,
   get_fn:    usize,
   reply_va:  usize,
   edit_va:   usize,
}

static CHAT_OPS_ADDRS: RwLock<Option<ChatPaneOpsAddrs>> = RwLock::new(None);
static WARNED_UNAVAILABLE: AtomicBool = AtomicBool::new(false);

fn warn_unavailable_once(msg: &str) {
   if !WARNED_UNAVAILABLE.swap(true, Ordering::AcqRel) {
      log::debug!("{msg}");
   }
}

fn chat_ops_addrs() -> Option<ChatPaneOpsAddrs> {
   *CHAT_OPS_ADDRS
      .read()
      .unwrap_or_else(PoisonError::into_inner)
}

#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
#[cfg_attr(not(test), allow(dead_code))]
fn read_usize_le(buf: &[u8], off: usize) -> usize {
   let bytes: [u8; std::mem::size_of::<usize>()] = buf[off..off + std::mem::size_of::<usize>()]
      .try_into()
      .unwrap();
   usize::from_le_bytes(bytes)
}

/// Verified `ChatPaneView` context required by `ChatPaneOps` slots `+0x00`
/// (Reply) and `+0x10` (Edit).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub(super) struct ChatPaneViewHandle {
   view_ptr:   usize,
   entity_gen: u32,
   entity_idx: u32,
   window_ptr: usize,
   app_ptr:    usize,
}

/// Initializes live `ChatPaneOps` addresses from `Wave3HookSigs`. Attaches zero
/// inline hooks.
///
/// # Safety
/// `sigs` must come from a verified `ScanReport` of the current process image
/// mapped at `base_live`.
pub(super) unsafe fn init(base_live: usize, sigs: &Wave3HookSigs) {
   let (Some(typeid_rva), Some(get_rva), Some(reply_rva), Some(edit_rva)) = (
      sigs.chat_pane_ops_typeid_rva,
      sigs.chat_pane_ops_get_rva,
      sigs.chat_pane_reply_rva,
      sigs.chat_pane_edit_rva,
   ) else {
      *CHAT_OPS_ADDRS
         .write()
         .unwrap_or_else(PoisonError::into_inner) = None;
      return;
   };
   let typeid_va = base_live.wrapping_add(typeid_rva as usize);
   let get_fn = base_live.wrapping_add(get_rva as usize);
   let reply_va = base_live.wrapping_add(reply_rva as usize);
   let edit_va = base_live.wrapping_add(edit_rva as usize);
   if typeid_va < 0x10000
      || get_fn < 0x10000
      || reply_va < 0x10000
      || edit_va < 0x10000
      || reply_va == edit_va
   {
      *CHAT_OPS_ADDRS
         .write()
         .unwrap_or_else(PoisonError::into_inner) = None;
      return;
   }
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      *CHAT_OPS_ADDRS
         .write()
         .unwrap_or_else(PoisonError::into_inner) = Some(ChatPaneOpsAddrs {
         typeid_va,
         get_fn,
         reply_va,
         edit_va,
      });
      log::info!(
         "actions::chat_ops: sigs loaded (get={get_rva:#x}, reply={reply_rva:#x}, edit={edit_rva:#x}); awaiting verified ChatPaneView handle"
      );
   }
   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      let _ = (typeid_va, get_fn, reply_va, edit_va);
      *CHAT_OPS_ADDRS
         .write()
         .unwrap_or_else(PoisonError::into_inner) = None;
      log::info!("actions::chat_ops: ChatPaneOps ABI not yet enabled on this target");
   }
}

/// Calls `App::try_global::<ChatPaneOps>(sret, app_ptr)` into a canary-guarded
/// `0xC0`-byte out-buffer and verifies slots `+0x00` (Reply) and `+0x10` (Edit)
/// match the scanned handler addresses before returning `(reply_fn, edit_fn)`.
///
/// # Safety
/// Must be called on Discord's UI thread inside an `App` update wrapper with
/// a valid `app_ptr` and verified `ops` addresses.
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
#[cfg_attr(not(test), allow(dead_code))]
unsafe fn read_verified_ops(app_ptr: usize, ops: ChatPaneOpsAddrs) -> Option<(usize, usize)> {
   if app_ptr < 0x10000 || ops.get_fn < 0x10000 {
      return None;
   }
   let mut out = OutBuf::<CHAT_PANE_OPS_OUT_BYTES>::new();
   const _: () = assert!(CHAT_PANE_OPS_BYTES <= CHAT_PANE_OPS_OUT_BYTES);
   // SAFETY: `ops.get_fn` is `App::try_global::<ChatPaneOps>(sret, app)` which
   // writes either `0` at `+0x00` (`None`) or the `0xB0`-byte singleton table
   // into `out.data`.
   unsafe { abi::call_sret_1(ops.get_fn, out.as_mut_ptr(), app_ptr) };
   if !out.check_canary("ChatPaneOps::try_global") {
      return None;
   }
   let reply_fn = read_usize_le(&out.data, CHAT_PANE_OPS_REPLY_OFF);
   let edit_fn = read_usize_le(&out.data, CHAT_PANE_OPS_EDIT_OFF);
   if reply_fn == 0 || edit_fn == 0 || reply_fn != ops.reply_va || edit_fn != ops.edit_va {
      return None;
   }
   Some((reply_fn, edit_fn))
}

/// Resolves a verified `ChatPaneView` handle for the active visible pane.
/// Currently fails closed (`None`) because `actions::workspace::LivePane` does
/// not yet expose `ChatPaneView`'s `EntityId` or prove `pane_obj` matches
/// `ChatPaneView` directly.
fn resolve_verified_pane_handle() -> Option<ChatPaneViewHandle> {
   None
}

/// Returns `true` when `ChatPaneOps` direct Reply/Edit dispatch is ready on
/// this target and has a verified `ChatPaneView` handle source.
#[allow(dead_code)]
pub(crate) fn is_available() -> bool {
   cfg!(all(target_os = "macos", target_arch = "aarch64"))
      && app::addrs_if_ready().is_some()
      && chat_ops_addrs().is_some()
      && resolve_verified_pane_handle().is_some()
}

/// Requests native `ChatPaneOps` Reply (`+0x00`) for `message_id`.
///
/// Fails closed (`false`) synchronously when sigscan, window, ABI, or a
/// verified `ChatPaneView` handle are unavailable so the bridge can fall back
/// cleanly to `actions::composer_mention`.
pub(crate) fn start_reply(channel_id: u64, message_id: u64, mention: bool) -> bool {
   #[cfg(test)]
   if let Some(res) = test_hook::try_reply(channel_id, message_id, mention) {
      return res;
   }
   let _ = mention;
   if channel_id == 0 || message_id == 0 {
      return false;
   }
   if app::addrs_if_ready().is_none() || chat_ops_addrs().is_none() {
      warn_unavailable_once("actions::chat_ops::start_reply unavailable (missing sigs or app)");
      return false;
   }
   if resolve_verified_pane_handle().is_none() {
      warn_unavailable_once(
         "actions::chat_ops::start_reply failing closed (no verified ChatPaneView handle); using fallback",
      );
      return false;
   }
   false
}

/// Requests native `ChatPaneOps` Edit (`+0x10`) for `message_id`.
///
/// Fails closed (`false`) synchronously when sigscan, window, ABI, or a
/// verified `ChatPaneView` handle are unavailable. Never dispatches unverified
/// `chat::ChatStartEdit` blind.
pub(crate) fn start_edit(channel_id: u64, message_id: u64) -> bool {
   #[cfg(test)]
   if let Some(res) = test_hook::try_edit(channel_id, message_id) {
      return res;
   }
   if channel_id == 0 || message_id == 0 {
      return false;
   }
   if app::addrs_if_ready().is_none() || chat_ops_addrs().is_none() {
      warn_unavailable_once("actions::chat_ops::start_edit unavailable (missing sigs or app)");
      return false;
   }
   if resolve_verified_pane_handle().is_none() {
      warn_unavailable_once(
         "actions::chat_ops::start_edit failing closed (no verified ChatPaneView handle)",
      );
      return false;
   }
   false
}

#[cfg(test)]
pub(crate) mod test_hook {
   use std::sync::{
      Mutex,
      PoisonError,
   };

   #[derive(Default)]
   struct State {
      reply_result: Option<bool>,
      edit_result:  Option<bool>,
      replies:      Vec<(u64, u64, bool)>,
      edits:        Vec<(u64, u64)>,
   }

   static STATE: Mutex<State> = Mutex::new(State {
      reply_result: None,
      edit_result:  None,
      replies:      Vec::new(),
      edits:        Vec::new(),
   });

   pub(crate) fn set_overrides(reply: Option<bool>, edit: Option<bool>) {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      st.reply_result = reply;
      st.edit_result = edit;
      st.replies.clear();
      st.edits.clear();
   }

   pub(crate) fn take_replies() -> Vec<(u64, u64, bool)> {
      std::mem::take(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner).replies)
   }

   pub(crate) fn take_edits() -> Vec<(u64, u64)> {
      std::mem::take(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner).edits)
   }

   pub(super) fn try_reply(ch: u64, mid: u64, mention: bool) -> Option<bool> {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      let res = st.reply_result?;
      st.replies.push((ch, mid, mention));
      Some(res)
   }

   pub(super) fn try_edit(ch: u64, mid: u64) -> Option<bool> {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      let res = st.edit_result?;
      st.edits.push((ch, mid));
      Some(res)
   }
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   *CHAT_OPS_ADDRS
      .write()
      .unwrap_or_else(PoisonError::into_inner) = None;
   WARNED_UNAVAILABLE.store(false, Ordering::Release);
   test_hook::set_overrides(None, None);
}

#[cfg(test)]
mod tests {
   use std::sync::atomic::AtomicUsize;

   use super::*;

   static MOCK_REPLY: AtomicUsize = AtomicUsize::new(0);
   static MOCK_EDIT: AtomicUsize = AtomicUsize::new(0);

   #[repr(C)]
   struct MockOpsTable([u8; CHAT_PANE_OPS_BYTES]);

   extern "C" fn mock_get_ops(_app: usize) -> MockOpsTable {
      let reply = MOCK_REPLY.load(Ordering::Acquire);
      let edit = MOCK_EDIT.load(Ordering::Acquire);
      let mut buf = [0u8; CHAT_PANE_OPS_BYTES];
      buf[CHAT_PANE_OPS_REPLY_OFF..CHAT_PANE_OPS_REPLY_OFF + std::mem::size_of::<usize>()]
         .copy_from_slice(&reply.to_le_bytes());
      buf[CHAT_PANE_OPS_EDIT_OFF..CHAT_PANE_OPS_EDIT_OFF + std::mem::size_of::<usize>()]
         .copy_from_slice(&edit.to_le_bytes());
      MockOpsTable(buf)
   }

   #[test]
   fn chat_ops_fails_closed_without_sigs_ids_or_pane_handle() {
      let _g = super::super::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      super::super::tests::reset_hooks_to_real();
      app::reset_runtime_for_tests();
      reset_for_tests();

      assert!(!is_available());
      assert!(!start_reply(
         130_000_000_000_000_001,
         200_000_000_000_000_001,
         true
      ));
      assert!(!start_edit(
         130_000_000_000_000_001,
         200_000_000_000_000_001
      ));

      // Partial sigs stay uninitialized.
      let partial = Wave3HookSigs {
         chat_pane_ops_typeid_rva: Some(0x20000),
         chat_pane_ops_get_rva: Some(0x30000),
         chat_pane_reply_rva: Some(0x40000),
         chat_pane_edit_rva: None,
         ..Wave3HookSigs::default()
      };
      // SAFETY: Incomplete sigs fail closed without reading memory.
      unsafe { init(0, &partial) };
      assert!(chat_ops_addrs().is_none());

      // Identical reply & edit pointers fail closed.
      let dup = Wave3HookSigs {
         chat_pane_ops_typeid_rva: Some(0x20000),
         chat_pane_ops_get_rva: Some(0x30000),
         chat_pane_reply_rva: Some(0x40000),
         chat_pane_edit_rva: Some(0x40000),
         ..Wave3HookSigs::default()
      };
      // SAFETY: Equal reply/edit addresses fail closed without reading memory.
      unsafe { init(0, &dup) };
      assert!(chat_ops_addrs().is_none());

      // Even with full valid sigs, missing verified ChatPaneView handle fails
      // closed synchronously (never dispatches blind ChatStartEdit).
      let full = Wave3HookSigs {
         chat_pane_ops_typeid_rva: Some(0x20000),
         chat_pane_ops_get_rva: Some(0x30000),
         chat_pane_reply_rva: Some(0x40000),
         chat_pane_edit_rva: Some(0x50000),
         ..Wave3HookSigs::default()
      };
      // SAFETY: Stored pointers are never dereferenced without a pane handle.
      unsafe { init(0, &full) };
      assert!(!is_available());
      assert!(!start_reply(0, 200_000_000_000_000_001, true));
      assert!(!start_reply(130_000_000_000_000_001, 0, true));
      assert!(!start_reply(
         130_000_000_000_000_001,
         200_000_000_000_000_001,
         true
      ));
      assert!(!start_edit(
         130_000_000_000_000_001,
         200_000_000_000_000_001
      ));
      reset_for_tests();
   }

   #[test]
   fn read_verified_ops_checks_null_and_slot_mismatch() {
      let _g = super::super::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let ops = ChatPaneOpsAddrs {
         typeid_va: 0x20000,
         get_fn:    mock_get_ops as *const () as usize,
         reply_va:  0x40000,
         edit_va:   0x50000,
      };
      // Null singleton -> None.
      MOCK_REPLY.store(0, Ordering::Release);
      MOCK_EDIT.store(0, Ordering::Release);
      // SAFETY: Calls our own `mock_get_ops` with non-null sentinel `app_ptr`.
      assert_eq!(unsafe { read_verified_ops(0x20000, ops) }, None);

      // Mismatched edit slot -> None.
      MOCK_REPLY.store(0x40000, Ordering::Release);
      MOCK_EDIT.store(0x50008, Ordering::Release);
      // SAFETY: Same mock call.
      assert_eq!(unsafe { read_verified_ops(0x20000, ops) }, None);

      // Exact matching slots -> Some((reply, edit)).
      MOCK_EDIT.store(0x50000, Ordering::Release);
      // SAFETY: Same mock call.
      assert_eq!(
         unsafe { read_verified_ops(0x20000, ops) },
         Some((0x40000, 0x50000))
      );
   }
}
