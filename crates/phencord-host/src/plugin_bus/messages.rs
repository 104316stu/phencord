//! Allocator-safe message JSON pipeline detours (`outgoing`, `edit`,
//! `incoming`), typing detour, and single-pass JSON/text dispatchers.

use std::{
   cell::Cell,
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::atomic::Ordering,
};

use super::{
   ACTIVE_EDIT,
   ACTIVE_INCOMING,
   ACTIVE_OUTGOING,
   ACTIVE_TYPING,
   ORIG_CREATE_MSG_TO_VALUE,
   ORIG_EDIT_MSG_POLL,
   ORIG_FROM_STR_MESSAGE,
   ORIG_JSON_STR_TO_VALUE,
   ORIG_PARSE_JSON_VALUE,
   ORIG_SCHED_MSG_TO_VALUE,
   ORIG_TRIGGER_TYPING,
   message_gates::ORIG_FORUM_POST_TO_VALUE,
};
use crate::plugins::api::HookCaps;

const OUTGOING_MODE_NONE: u8 = 0;
const OUTGOING_MODE_MESSAGE: u8 = 1;
const OUTGOING_MODE_FORUM_POST: u8 = 2;
const OUTGOING_BLOCK_SENTINEL: &[u8] = b"!";

type ParseJsonValueFn = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> *mut c_void;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OutgoingJsonOutcome {
   Unchanged,
   Modified(Vec<u8>),
   Blocked,
}

impl OutgoingJsonOutcome {
   fn from_opt(buf: Option<Vec<u8>>) -> Self {
      buf.map_or(Self::Unchanged, Self::Modified)
   }

   fn into_modified(self) -> Option<Vec<u8>> {
      match self {
         Self::Modified(bytes) => Some(bytes),
         Self::Unchanged | Self::Blocked => None,
      }
   }
}

unsafe fn dispatch_and_call_parse_json_value(
   orig: ParseJsonValueFn,
   sret: *mut c_void,
   ptr: *const u8,
   len: usize,
   mode: u8,
   dispatch_outgoing: impl FnOnce(&[u8]) -> OutgoingJsonOutcome,
   dispatch_forum_post: impl FnOnce(&[u8]) -> OutgoingJsonOutcome,
) -> *mut c_void {
   if mode == OUTGOING_MODE_NONE || ptr.is_null() || len == 0 {
      // SAFETY: Forwarding original host arguments to the trampoline.
      unsafe { orig(sret, ptr, len) };
      return sret;
   }
   let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: `ptr`/`len` is a valid non-null JSON slice borrowed from
      // Discord.
      let raw = unsafe { std::slice::from_raw_parts(ptr, len) };
      match mode {
         OUTGOING_MODE_FORUM_POST => dispatch_forum_post(raw),
         _ => dispatch_outgoing(raw),
      }
   }))
   .unwrap_or(OutgoingJsonOutcome::Unchanged);
   match outcome {
      // SAFETY: `buf` stays alive across `orig`; Discord parses it into its
      // own allocator.
      OutgoingJsonOutcome::Modified(ref buf) => unsafe { orig(sret, buf.as_ptr(), buf.len()) },
      // SAFETY: `b"!"` is static valid UTF-8 and intentionally fails
      // `serde_json::from_str::<Value>`, producing a Discord-owned
      // `Err(serde_json::Error)` in `sret` (verified on Discord Phoenix
      // `2.0.101686`). All three callers drop their JSON `String` and abort
      // without sending any REST request.
      OutgoingJsonOutcome::Blocked => unsafe {
         orig(
            sret,
            OUTGOING_BLOCK_SENTINEL.as_ptr(),
            OUTGOING_BLOCK_SENTINEL.len(),
         )
      },
      // SAFETY: Forwarding original host arguments to the trampoline.
      OutgoingJsonOutcome::Unchanged => unsafe { orig(sret, ptr, len) },
   };
   sret
}

thread_local! {
    static OUTGOING_JSON_MODE: Cell<u8> = const { Cell::new(OUTGOING_MODE_NONE) };
    static IN_EDIT_POLL: Cell<bool> = const { Cell::new(false) };
    /// Rewritten JSON of the last capturing `from_str_message` call on this thread (see `parse_rewritten_message`).
    static CAPTURE_SOURCE: Cell<Option<Vec<u8>>> = const { Cell::new(None) };
}

type FromStrMessageFn =
   unsafe extern "C" fn(*mut c_void, *const u8, usize, usize, usize, usize) -> *mut c_void;

/// Parses plugin-rewritten Message JSON and keeps the buffer alive as long as
/// Discord may read it.
///
/// A call with a capture key (`capture_key != 0`, the key "mentions") stores a
/// raw slice of the parsed JSON in the capture (6th argument). The caller
/// returns that slice with the Message (Windows 0xa4d6d50 -> sret+0x2B0, Mac
/// 0x9c664dc / 0x964b0b0) and the MESSAGE_CREATE handler reads it after this
/// detour returned: right away at 0xa4d6f40 and later at 0xae94d80 (Windows
/// handler 0xaed1520, Mac 0x95fb200). The handler is a synchronous function
/// from the gateway handler table and the only path that passes a key, so the
/// next capturing call on the same thread comes after it returned. One buffer
/// per thread is kept until then; calls without a key free it on return as
/// before.
///
/// # Safety
/// `orig` must be the `from_str_message` trampoline and the other arguments the
/// host's own ones.
unsafe fn parse_rewritten_message(
   orig: FromStrMessageFn,
   sret: *mut c_void,
   buf: Vec<u8>,
   capture_key: usize,
   capture_key_len: usize,
   capture: usize,
) {
   // SAFETY: `buf` stays alive across `orig`; Discord deserializes into its own
   // allocator.
   unsafe {
      orig(
         sret,
         buf.as_ptr(),
         buf.len(),
         capture_key,
         capture_key_len,
         capture,
      )
   };
   if capture_key != 0 {
      CAPTURE_SOURCE.with(|slot| drop(slot.replace(Some(buf))));
   }
}

#[cfg(test)]
pub(super) fn capture_source_ptr() -> Option<usize> {
   CAPTURE_SOURCE.with(|slot| {
      let held = slot.take();
      let ptr = held.as_ref().map(|b| b.as_ptr() as usize);
      slot.set(held);
      ptr
   })
}

struct ThreadFlagGuard {
   cell: &'static std::thread::LocalKey<Cell<bool>>,
   prev: bool,
}
impl ThreadFlagGuard {
   fn enter(cell: &'static std::thread::LocalKey<Cell<bool>>) -> Self {
      Self {
         cell,
         prev: cell.with(|c| c.replace(true)),
      }
   }
}
impl Drop for ThreadFlagGuard {
   fn drop(&mut self) {
      self.cell.with(|c| c.set(self.prev));
   }
}

struct ThreadModeGuard {
   cell: &'static std::thread::LocalKey<Cell<u8>>,
   prev: u8,
}
impl ThreadModeGuard {
   fn enter(cell: &'static std::thread::LocalKey<Cell<u8>>, mode: u8) -> Self {
      Self {
         cell,
         prev: cell.with(|c| c.replace(mode)),
      }
   }
}
impl Drop for ThreadModeGuard {
   fn drop(&mut self) {
      self.cell.with(|c| c.set(self.prev));
   }
}

pub(super) unsafe extern "C" fn detour_create_message_to_value(
   sret: *mut c_void,
   req: *const c_void,
) -> *mut c_void {
   let tramp = ORIG_CREATE_MSG_TO_VALUE.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_CREATE_MSG_TO_VALUE` was published by `attach_sret_into` for
   // `create_message_to_value`.
   let orig: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
      unsafe { std::mem::transmute(tramp) };
   let _guard = if ACTIVE_OUTGOING.load(Ordering::Relaxed) {
      Some(ThreadModeGuard::enter(
         &OUTGOING_JSON_MODE,
         OUTGOING_MODE_MESSAGE,
      ))
   } else {
      None
   };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(sret, req) };
   sret
}

pub(super) unsafe extern "C" fn detour_sched_message_to_value(
   sret: *mut c_void,
   req: *const c_void,
) -> *mut c_void {
   let tramp = ORIG_SCHED_MSG_TO_VALUE.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_SCHED_MSG_TO_VALUE` was published by `attach_sret_into` for
   // `sched_message_to_value`.
   let orig: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
      unsafe { std::mem::transmute(tramp) };
   let _guard = if ACTIVE_OUTGOING.load(Ordering::Relaxed) {
      Some(ThreadModeGuard::enter(
         &OUTGOING_JSON_MODE,
         OUTGOING_MODE_MESSAGE,
      ))
   } else {
      None
   };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(sret, req) };
   sret
}

pub(super) unsafe extern "C" fn detour_forum_post_to_value(
   sret: *mut c_void,
   req: *const c_void,
) -> *mut c_void {
   let tramp = ORIG_FORUM_POST_TO_VALUE.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_FORUM_POST_TO_VALUE` was published by `attach_sret_into` for
   // `forum_post_to_value`.
   let orig: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
      unsafe { std::mem::transmute(tramp) };
   let _guard = if ACTIVE_OUTGOING.load(Ordering::Relaxed) {
      Some(ThreadModeGuard::enter(
         &OUTGOING_JSON_MODE,
         OUTGOING_MODE_FORUM_POST,
      ))
   } else {
      None
   };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(sret, req) };
   sret
}

pub(super) unsafe extern "C" fn detour_parse_json_value(
   sret: *mut c_void,
   ptr: *const u8,
   len: usize,
) -> *mut c_void {
   let tramp = ORIG_PARSE_JSON_VALUE.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_PARSE_JSON_VALUE` was published by `attach_sret_into` for
   // `parse_json_value`.
   let orig: ParseJsonValueFn = unsafe { std::mem::transmute(tramp) };
   let mode = OUTGOING_JSON_MODE.with(Cell::get);
   // SAFETY: `orig` is the published trampoline and `(sret, ptr, len)` are the
   // host's own arguments.
   unsafe {
      dispatch_and_call_parse_json_value(
         orig,
         sret,
         ptr,
         len,
         mode,
         dispatch_outgoing_json_outcome,
         dispatch_forum_post_json_outcome,
      )
   }
}

// Forwards all 3 argument slots and the full 64-bit return register. Attached
// with `attach_sret_into`, so the slots are `(sret, future, cx)` for the
// `Poll<Result<...>>` poll on every target: the arm64 `x8` result pointer is
// moved into `a0` and back for the trampoline.
pub(super) unsafe extern "C" fn detour_edit_message_poll(
   a0: *mut c_void,
   a1: *mut c_void,
   a2: *mut c_void,
) -> usize {
   let tramp = ORIG_EDIT_MSG_POLL.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: `ORIG_EDIT_MSG_POLL` was published by `attach_sret_into` for
   // `edit_message_poll`.
   let orig: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> usize =
      unsafe { std::mem::transmute(tramp) };
   let _guard = if ACTIVE_EDIT.load(Ordering::Relaxed) {
      Some(ThreadFlagGuard::enter(&IN_EDIT_POLL))
   } else {
      None
   };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(a0, a1, a2) }
}

unsafe fn rewrite_edit_slice(ptr: *const u8, len: usize) -> Option<String> {
   if !IN_EDIT_POLL.with(Cell::get) || ptr.is_null() || len == 0 {
      return None;
   }
   panic::catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: `ptr`/`len` is a valid non-null UTF-8 slice borrowed from
      // Discord.
      let raw = unsafe { std::slice::from_raw_parts(ptr, len) };
      dispatch_edit_content(std::str::from_utf8(raw).ok()?)
   }))
   .ok()
   .flatten()
}

pub(super) unsafe extern "C" fn detour_json_str_to_value(
   sret: *mut c_void,
   ptr: *const u8,
   len: usize,
) -> *mut c_void {
   let tramp = ORIG_JSON_STR_TO_VALUE.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_JSON_STR_TO_VALUE` was published by `attach_sret_into` for
   // `json_str_to_value`.
   let orig: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> *mut c_void =
      unsafe { std::mem::transmute(tramp) };
   // SAFETY: `ptr`/`len` is borrowed from Discord for the duration of
   // `rewrite_edit_slice`.
   if let Some(ref buf) = unsafe { rewrite_edit_slice(ptr, len) } {
      // SAFETY: `buf` stays alive across `orig`; Discord copies into its own
      // allocator.
      unsafe { orig(sret, buf.as_ptr(), buf.len()) };
   } else {
      // SAFETY: Forwarding original host arguments to the trampoline unchanged.
      unsafe { orig(sret, ptr, len) };
   }
   sret
}

/// Indirect `&&str` (`(sret, *const (*const u8, usize))`) detour used on
/// `2.0.101686+`.
pub(super) unsafe extern "C" fn detour_json_str_to_value_indirect(
   sret: *mut c_void,
   str_ref: *const (*const u8, usize),
) -> *mut c_void {
   let tramp = ORIG_JSON_STR_TO_VALUE.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_JSON_STR_TO_VALUE` was published by `attach_sret_into` for
   // indirect `json_str_to_value`.
   let orig: unsafe extern "C" fn(*mut c_void, *const (*const u8, usize)) -> *mut c_void =
      unsafe { std::mem::transmute(tramp) };
   let rewritten = if !IN_EDIT_POLL.with(Cell::get) || str_ref.is_null() {
      None
   } else {
      // SAFETY: Inside active edit poll, `str_ref` is a non-null `&&str` fat
      // pointer borrowed from Discord.
      let (ptr, len) = unsafe { str_ref.read_unaligned() };
      // SAFETY: `(ptr, len)` was just read from Discord's live `&&str`
      // argument.
      unsafe { rewrite_edit_slice(ptr, len) }
   };
   if let Some(ref buf) = rewritten {
      let next_ref = (buf.as_ptr(), buf.len());
      // SAFETY: `buf` and `next_ref` stay alive across `orig`; Discord copies
      // into its allocator.
      unsafe { orig(sret, &raw const next_ref) };
   } else {
      // SAFETY: Forwarding original host arguments to the trampoline.
      unsafe { orig(sret, str_ref) };
   }
   sret
}

pub(super) unsafe extern "C" fn detour_from_str_message(
   sret: *mut c_void,
   ptr: *const u8,
   len: usize,
   a2: usize,
   a3: usize,
   a4: usize,
) -> *mut c_void {
   let tramp = ORIG_FROM_STR_MESSAGE.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_FROM_STR_MESSAGE` was published by `attach_sret_into` for
   // `from_str_message`.
   let orig: FromStrMessageFn = unsafe { std::mem::transmute(tramp) };

   let incoming_on = ACTIVE_INCOMING.load(Ordering::Relaxed);
   let spoilers_on =
      super::wave3_policy::is_policy_enabled(super::wave3_policy::POLICY_REVEAL_ALL_SPOILERS);
   let keep_deleted =
      super::wave3_policy::is_policy_enabled(super::wave3_policy::POLICY_KEEP_DELETED);
   if (!incoming_on && !spoilers_on && !keep_deleted) || ptr.is_null() || len < 24 {
      // SAFETY: Forwarding original host arguments to the trampoline.
      unsafe { orig(sret, ptr, len, a2, a3, a4) };
      return sret;
   }

   let rewritten = panic::catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: `ptr`/`len` is a valid non-null JSON slice borrowed from
      // Discord.
      let raw = unsafe { std::slice::from_raw_parts(ptr, len) };
      if spoilers_on {
         super::spoiler_reveal::record_message_json_bytes(raw);
      }
      if keep_deleted {
         super::keep_deleted::record_message(raw);
      }
      if incoming_on {
         dispatch_incoming_json(raw)
      } else {
         None
      }
   }))
   .ok()
   .flatten();

   if let Some(buf) = rewritten {
      // SAFETY: `orig` is the published trampoline and `a2..a4` are the host's
      // capture arguments.
      unsafe { parse_rewritten_message(orig, sret, buf, a2, a3, a4) };
   } else {
      // SAFETY: Forwarding original host arguments to the trampoline.
      unsafe { orig(sret, ptr, len, a2, a3, a4) };
   }
   sret
}

pub(super) unsafe extern "C" fn detour_trigger_typing(
   a0: *mut c_void,
   a1: usize,
   channel_id: u64,
   a3: usize,
   a4: usize,
   a5: usize,
) {
   let tramp = ORIG_TRIGGER_TYPING.load(Ordering::Acquire);
   if tramp == 0 {
      return;
   }
   if ACTIVE_TYPING.load(Ordering::Relaxed) {
      let suppress = panic::catch_unwind(|| {
         let cid = channel_id.to_string();
         crate::wasm_bridge::should_suppress_typing(&cid, None)
            || crate::plugins::notifications_state::should_suppress_typing(&cid, None)
      })
      .unwrap_or(false);
      if suppress {
         return;
      }
   }
   // SAFETY: `ORIG_TRIGGER_TYPING` was published by `attach_into` for
   // `trigger_typing`.
   let orig: unsafe extern "C" fn(*mut c_void, usize, u64, usize, usize, usize) =
      unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(a0, a1, channel_id, a3, a4, a5) };
}

fn dispatch_outgoing_json_with(
   raw: &[u8],
   fakenitro_rewrite: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
   has_other: bool,
   dispatch_msg: impl FnOnce(&mut serde_json::Value) -> crate::wasm_bridge::OutgoingDispatchOutcome,
) -> OutgoingJsonOutcome {
   use crate::wasm_bridge::OutgoingDispatchOutcome;

   let mut current: Option<Vec<u8>> = fakenitro_rewrite(raw);
   if !has_other {
      return OutgoingJsonOutcome::from_opt(current);
   }
   let slice = current.as_deref().unwrap_or(raw);
   let Ok(mut val) = serde_json::from_slice::<serde_json::Value>(slice) else {
      return OutgoingJsonOutcome::from_opt(current);
   };
   match dispatch_msg(&mut val) {
      OutgoingDispatchOutcome::Blocked => return OutgoingJsonOutcome::Blocked,
      OutgoingDispatchOutcome::Modified => {
         if let Ok(bytes) = serde_json::to_vec(&val) {
            current = Some(bytes);
         }
      },
      OutgoingDispatchOutcome::Unchanged => {},
   }
   OutgoingJsonOutcome::from_opt(current)
}

/// Runs `FakeNitro` + all enabled native/WASM outgoing-message plugins on `raw`
/// JSON bytes, preserving `Blocked` over earlier edits.
pub(crate) fn dispatch_outgoing_json_outcome(raw: &[u8]) -> OutgoingJsonOutcome {
   let translated = translate_sent(raw);
   let outcome = dispatch_outgoing_json_with(
      translated.as_deref().unwrap_or(raw),
      crate::fakenitro::rewrite_outgoing_bytes,
      crate::plugins::has_active_cap(HookCaps::OUTGOING_MESSAGE),
      crate::plugins::dispatch_outgoing_message_outcome,
   );
   match (outcome, translated) {
      (OutgoingJsonOutcome::Unchanged, Some(message)) => OutgoingJsonOutcome::Modified(message),
      (outcome, _) => outcome,
   }
}

/// Tests must not depend on the settings of this PC, nor ask a translator.
fn translate_sent(raw: &[u8]) -> Option<Vec<u8>> {
   if cfg!(test) {
      return None;
   }
   crate::gpui::translate_sent(raw)
}

/// Runs `FakeNitro` + all enabled native outgoing-message plugins on `raw` JSON
/// bytes. Parses JSON at most once across all enabled plugins.
#[cfg_attr(not(test), allow(dead_code))]
pub fn dispatch_outgoing_json(raw: &[u8]) -> Option<Vec<u8>> {
   dispatch_outgoing_json_outcome(raw).into_modified()
}

fn dispatch_forum_post_json_with(
   raw: &[u8],
   dispatch_inner: impl FnOnce(&[u8]) -> OutgoingJsonOutcome,
) -> OutgoingJsonOutcome {
   let Ok(mut outer) = serde_json::from_slice::<serde_json::Value>(raw) else {
      return OutgoingJsonOutcome::Unchanged;
   };
   let Some(inner_val) = outer.get("message").filter(|v| v.is_object()) else {
      return OutgoingJsonOutcome::Unchanged;
   };
   let Ok(inner_bytes) = serde_json::to_vec(inner_val) else {
      return OutgoingJsonOutcome::Unchanged;
   };
   let rewritten_bytes = match dispatch_inner(&inner_bytes) {
      OutgoingJsonOutcome::Blocked => return OutgoingJsonOutcome::Blocked,
      OutgoingJsonOutcome::Modified(b) => b,
      OutgoingJsonOutcome::Unchanged => return OutgoingJsonOutcome::Unchanged,
   };
   let Ok(rewritten_inner) = serde_json::from_slice::<serde_json::Value>(&rewritten_bytes) else {
      return OutgoingJsonOutcome::Unchanged;
   };
   if let Some(obj) = outer.as_object_mut() {
      obj.insert("message".to_owned(), rewritten_inner);
      return OutgoingJsonOutcome::from_opt(serde_json::to_vec(&outer).ok());
   }
   OutgoingJsonOutcome::Unchanged
}

/// Runs outgoing message plugins on the nested `"message"` object inside a
/// forum post payload, propagating `Blocked`.
pub(crate) fn dispatch_forum_post_json_outcome(raw: &[u8]) -> OutgoingJsonOutcome {
   dispatch_forum_post_json_with(raw, dispatch_outgoing_json_outcome)
}

/// Runs outgoing message plugins on the nested `"message"` object inside a
/// forum post payload.
#[allow(dead_code)]
pub fn dispatch_forum_post_json(raw: &[u8]) -> Option<Vec<u8>> {
   dispatch_forum_post_json_outcome(raw).into_modified()
}

/// Runs `FakeNitro` + all enabled native edit-message plugins on edited message
/// text.
pub fn dispatch_edit_content(text: &str) -> Option<String> {
   let mut buf = crate::fakenitro::rewrite_edit_text(text);
   if !crate::plugins::has_active_cap(HookCaps::EDIT_MESSAGE) {
      return buf;
   }
   let mut s = buf.take().unwrap_or_else(|| text.to_owned());
   let modified = crate::plugins::dispatch_edit_message(&mut s);
   if modified || s != text { Some(s) } else { None }
}

/// Runs `FakeNitro` + all enabled native incoming-message plugins on `raw`
/// Message JSON bytes.
pub fn dispatch_incoming_json(raw: &[u8]) -> Option<Vec<u8>> {
   let mut current: Option<Vec<u8>> = crate::fakenitro::rewrite_incoming_bytes(raw);
   if !crate::plugins::has_active_cap(HookCaps::INCOMING_MESSAGE) {
      return current;
   }
   let slice = current.as_deref().unwrap_or(raw);
   let Ok(mut val) = serde_json::from_slice::<serde_json::Value>(slice) else {
      return current;
   };
   let own = crate::plugins::signed_in_accounts();
   if run_keeping_own_text(&mut val, &own, crate::plugins::dispatch_incoming_message) {
      if let Ok(bytes) = serde_json::to_vec(&val) {
         current = Some(bytes);
      }
   }
   current
}

/// Runs the incoming plugins, then undoes their changes to text Discord can
/// send back.
///
/// The edit box of an own message is filled from the stored `content` (Windows
/// 0x6e6f36e -> 0x6cb4e39 -> 0x6c22990 -> 0xa4d0d70) and sent as it stands, so
/// plugins may change `content` only on messages known to come from another
/// user: the author is known and none of the signed-in accounts (`own`).
/// An unknown author, or no account known yet, keeps the original text. The
/// same applies to a `referenced_message` that was already in the payload.
/// `FakeNitro` runs before this and has its own inverse on the edit path.
fn run_keeping_own_text(
   msg: &mut serde_json::Value,
   own: &[u64],
   run: impl FnOnce(&mut serde_json::Value) -> bool,
) -> bool {
   let top = SentText::of(msg);
   let reply = msg
      .get("referenced_message")
      .filter(|r| r.is_object())
      .map(SentText::of);
   if !run(msg) {
      return false;
   }
   top.restore_unless_foreign(msg, own);
   if let (Some(saved), Some(r)) = (reply, msg.get_mut("referenced_message")) {
      saved.restore_unless_foreign(r, own);
   }
   true
}

struct SentText {
   author:  Option<u64>,
   content: Option<serde_json::Value>,
}

impl SentText {
   fn of(msg: &serde_json::Value) -> Self {
      let id = msg.get("author").and_then(|a| a.get("id"));
      Self {
         author:  id.and_then(|v| {
            v.as_str()
               .and_then(|s| s.parse().ok())
               .or_else(|| v.as_u64())
         }),
         content: msg.get("content").cloned(),
      }
   }

   fn restore_unless_foreign(self, msg: &mut serde_json::Value, own: &[u64]) {
      if self
         .author
         .is_some_and(|a| !own.is_empty() && !own.contains(&a))
      {
         return;
      }
      let Some(obj) = msg.as_object_mut() else {
         return;
      };
      match self.content {
         Some(c) => {
            obj.insert("content".to_owned(), c);
         },
         None => {
            obj.remove("content");
         },
      }
   }
}

#[cfg(test)]
#[path = "messages_tests.rs"]
mod tests;
