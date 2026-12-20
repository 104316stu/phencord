use std::{
   cell::{
      Cell,
      RefCell,
   },
   ffi::c_void,
};

use serde_json::{
   Value,
   json,
};

use super::{
   OUTGOING_BLOCK_SENTINEL,
   OUTGOING_MODE_FORUM_POST,
   OUTGOING_MODE_MESSAGE,
   OUTGOING_MODE_NONE,
   OutgoingJsonOutcome,
   capture_source_ptr,
   dispatch_and_call_parse_json_value,
   dispatch_forum_post_json_with,
   dispatch_outgoing_json_with,
   parse_rewritten_message,
   run_keeping_own_text,
};
use crate::wasm_bridge::OutgoingDispatchOutcome;

thread_local! {
    static PARSED: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    static PARSED_BYTES: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "C" fn fake_parse_json_value(
   sret: *mut c_void,
   ptr: *const u8,
   len: usize,
) -> *mut c_void {
   PARSED.with(|p| p.set((ptr as usize, len)));
   let bytes = if ptr.is_null() || len == 0 {
      Vec::new()
   } else {
      // SAFETY: Test callers pass live slices or `OUTGOING_BLOCK_SENTINEL`.
      unsafe { std::slice::from_raw_parts(ptr, len).to_vec() }
   };
   PARSED_BYTES.with(|b| *b.borrow_mut() = bytes);
   sret
}

/// Stands in for Discord's parser: remembers which buffer it was handed (the
/// capture borrows from it).
unsafe extern "C" fn fake_parser(
   sret: *mut c_void,
   ptr: *const u8,
   len: usize,
   _key: usize,
   _key_len: usize,
   _capture: usize,
) -> *mut c_void {
   PARSED.with(|p| p.set((ptr as usize, len)));
   sret
}

fn parse(buf: &[u8], capture_key: usize) -> usize {
   // SAFETY: `fake_parser` only records the pointer it is given.
   unsafe {
      parse_rewritten_message(
         fake_parser,
         std::ptr::null_mut(),
         buf.to_vec(),
         capture_key,
         8,
         0,
      );
   }
   PARSED.with(|p| p.get().0)
}

#[test]
fn capturing_parse_keeps_the_rewritten_json_after_return() {
   let parsed = parse(br#"{"id":"1","mentions":[{"id":"2"}]}"#, 0x1000);
   assert_eq!(capture_source_ptr(), Some(parsed));
}

#[test]
fn parse_without_capture_key_does_not_replace_the_kept_json() {
   let captured = parse(br#"{"id":"1","mentions":[]}"#, 0x1000);
   let nested = parse(br#"{"id":"3"}"#, 0);
   assert_ne!(captured, nested);
   assert_eq!(capture_source_ptr(), Some(captured));
}

#[test]
fn next_capturing_parse_releases_the_previous_json() {
   let first = parse(br#"{"id":"1","mentions":[]}"#, 0x1000);
   let second = parse(br#"{"id":"2","mentions":[]}"#, 0x1000);
   assert_ne!(first, second);
   assert_eq!(capture_source_ptr(), Some(second));
}

fn decorate(msg: &mut Value) -> bool {
   msg["content"] = json!("added by a plugin");
   msg["embeds"] = json!([{ "title": "kept" }]);
   if let Some(r) = msg.get_mut("referenced_message").filter(|r| r.is_object()) {
      r["content"] = json!("reply changed");
   }
   true
}

#[test]
fn plugin_text_on_own_message_is_undone_but_other_changes_stay() {
   let mut msg = json!({ "id": "1", "author": { "id": "42" }, "content": "mine" });
   assert!(run_keeping_own_text(&mut msg, &[42], decorate));
   assert_eq!(msg["content"], "mine");
   assert_eq!(msg["embeds"][0]["title"], "kept");
}

#[test]
fn plugin_text_on_foreign_message_stays() {
   let mut msg = json!({ "id": "1", "author": { "id": "7" }, "content": "theirs" });
   assert!(run_keeping_own_text(&mut msg, &[42], decorate));
   assert_eq!(msg["content"], "added by a plugin");
}

#[test]
fn unknown_own_id_or_author_keeps_the_original_text() {
   let mut msg = json!({ "id": "1", "author": { "id": "7" }, "content": "x" });
   run_keeping_own_text(&mut msg, &[], decorate);
   assert_eq!(msg["content"], "x");
   let mut no_author = json!({ "id": "1", "content": "y" });
   run_keeping_own_text(&mut no_author, &[42], decorate);
   assert_eq!(no_author["content"], "y");
   let mut no_content = json!({ "id": "1", "author": { "id": "42" } });
   run_keeping_own_text(&mut no_content, &[42], decorate);
   assert!(no_content.get("content").is_none());
}

#[test]
fn messages_of_every_signed_in_account_keep_their_text() {
   // Two accounts are signed in: either may edit what it wrote, whichever
   // connection parsed it.
   let mut second = json!({ "id": "1", "author": { "id": "43" }, "content": "second account" });
   run_keeping_own_text(&mut second, &[42, 43], decorate);
   assert_eq!(second["content"], "second account");
   let mut other = json!({ "id": "2", "author": { "id": "7" }, "content": "theirs" });
   run_keeping_own_text(&mut other, &[42, 43], decorate);
   assert_eq!(other["content"], "added by a plugin");
}

#[test]
fn own_reply_target_text_is_undone_foreign_one_stays() {
   let mut msg = json!({
       "id": "1", "author": { "id": "7" }, "content": "a",
       "referenced_message": { "id": "0", "author": { "id": "42" }, "content": "my old text" }
   });
   run_keeping_own_text(&mut msg, &[42], decorate);
   assert_eq!(msg["referenced_message"]["content"], "my old text");
   msg["referenced_message"]["author"]["id"] = json!("8");
   run_keeping_own_text(&mut msg, &[42], decorate);
   assert_eq!(msg["referenced_message"]["content"], "reply changed");
}

#[test]
fn untouched_message_reports_no_change() {
   let mut msg = json!({ "id": "1", "author": { "id": "42" }, "content": "mine" });
   assert!(!run_keeping_own_text(&mut msg, &[42], |_| false));
}

#[test]
fn parse_json_detour_passes_bang_sentinel_when_outgoing_message_is_blocked() {
   let raw = br#"{"content":"/edituser test"}"#;
   let mut sret_slot = 0usize;
   let sret = (&raw mut sret_slot).cast::<c_void>();
   let forum_called = Cell::new(false);

   // SAFETY: `fake_parse_json_value` only records the slice and returns `sret`.
   let ret = unsafe {
      dispatch_and_call_parse_json_value(
         fake_parse_json_value,
         sret,
         raw.as_ptr(),
         raw.len(),
         OUTGOING_MODE_MESSAGE,
         |bytes| {
            assert_eq!(bytes, raw);
            OutgoingJsonOutcome::Blocked
         },
         |_| {
            forum_called.set(true);
            OutgoingJsonOutcome::Unchanged
         },
      )
   };

   assert_eq!(ret, sret);
   assert!(!forum_called.get());
   assert_eq!(PARSED.with(Cell::get).1, 1);
   assert_eq!(
      PARSED_BYTES.with(|b| b.borrow().clone()),
      OUTGOING_BLOCK_SENTINEL
   );
   assert_eq!(PARSED_BYTES.with(|b| b.borrow().clone()), b"!");
}

#[test]
fn parse_json_detour_passes_bang_sentinel_when_forum_post_is_blocked() {
   let raw = br#"{"name":"Topic","message":{"content":"/petpet"}}"#;
   let mut sret_slot = 0usize;
   let sret = (&raw mut sret_slot).cast::<c_void>();
   let msg_called = Cell::new(false);

   // SAFETY: `fake_parse_json_value` only records the slice and returns `sret`.
   let ret = unsafe {
      dispatch_and_call_parse_json_value(
         fake_parse_json_value,
         sret,
         raw.as_ptr(),
         raw.len(),
         OUTGOING_MODE_FORUM_POST,
         |_| {
            msg_called.set(true);
            OutgoingJsonOutcome::Unchanged
         },
         |bytes| {
            assert_eq!(bytes, raw);
            dispatch_forum_post_json_with(bytes, |inner| {
               let parsed: Value = serde_json::from_slice(inner).expect("inner json");
               assert_eq!(parsed["content"], "/petpet");
               OutgoingJsonOutcome::Blocked
            })
         },
      )
   };

   assert_eq!(ret, sret);
   assert!(!msg_called.get());
   assert_eq!(PARSED.with(Cell::get).1, 1);
   assert_eq!(PARSED_BYTES.with(|b| b.borrow().clone()), b"!");
}

#[test]
fn parse_json_detour_forwards_modified_unchanged_and_panic_fallback() {
   let raw = br#"{"content":"hello"}"#;
   let rewritten = br#"{"content":"clean"}"#.to_vec();
   let mut sret_slot = 0usize;
   let sret = (&raw mut sret_slot).cast::<c_void>();

   // Modified forwards rewritten bytes.
   // SAFETY: `fake_parse_json_value` only records the slice and returns `sret`.
   let _ = unsafe {
      dispatch_and_call_parse_json_value(
         fake_parse_json_value,
         sret,
         raw.as_ptr(),
         raw.len(),
         OUTGOING_MODE_MESSAGE,
         |_| OutgoingJsonOutcome::Modified(rewritten.clone()),
         |_| OutgoingJsonOutcome::Unchanged,
      )
   };
   assert_eq!(PARSED_BYTES.with(|b| b.borrow().clone()), rewritten);

   // Unchanged forwards original pointer and length.
   // SAFETY: `fake_parse_json_value` only records the slice and returns `sret`.
   let _ = unsafe {
      dispatch_and_call_parse_json_value(
         fake_parse_json_value,
         sret,
         raw.as_ptr(),
         raw.len(),
         OUTGOING_MODE_MESSAGE,
         |_| OutgoingJsonOutcome::Unchanged,
         |_| OutgoingJsonOutcome::Unchanged,
      )
   };
   assert_eq!(PARSED.with(Cell::get), (raw.as_ptr() as usize, raw.len()));

   // MODE_NONE skips both dispatchers and forwards original bytes.
   // SAFETY: `fake_parse_json_value` only records the slice and returns `sret`.
   let _ = unsafe {
      dispatch_and_call_parse_json_value(
         fake_parse_json_value,
         sret,
         raw.as_ptr(),
         raw.len(),
         OUTGOING_MODE_NONE,
         |_| panic!("must not dispatch when mode is NONE"),
         |_| panic!("must not dispatch forum post when mode is NONE"),
      )
   };
   assert_eq!(PARSED.with(Cell::get), (raw.as_ptr() as usize, raw.len()));

   // Panic in dispatcher fails open safely with original bytes.
   // SAFETY: `fake_parse_json_value` only records the slice and returns `sret`.
   let _ = unsafe {
      dispatch_and_call_parse_json_value(
         fake_parse_json_value,
         sret,
         raw.as_ptr(),
         raw.len(),
         OUTGOING_MODE_MESSAGE,
         |_| panic!("boom"),
         |_| OutgoingJsonOutcome::Unchanged,
      )
   };
   assert_eq!(PARSED.with(Cell::get), (raw.as_ptr() as usize, raw.len()));
}

#[test]
fn outgoing_block_overrides_earlier_fakenitro_and_forum_wrapper_rewrites() {
   let raw = br#"{"content":"nitro /edituser"}"#;
   let blocked = dispatch_outgoing_json_with(
      raw,
      |_| Some(br#"{"content":"rewritten /edituser"}"#.to_vec()),
      true,
      |val| {
         assert_eq!(val["content"], "rewritten /edituser");
         OutgoingDispatchOutcome::Blocked
      },
   );
   assert_eq!(blocked, OutgoingJsonOutcome::Blocked);

   let forum_raw = br#"{"name":"Thread","message":{"content":"hi"}}"#;
   let forum_mod = dispatch_forum_post_json_with(forum_raw, |_| {
      OutgoingJsonOutcome::Modified(br#"{"content":"edited"}"#.to_vec())
   });
   let OutgoingJsonOutcome::Modified(bytes) = forum_mod else {
      panic!("expected Modified forum payload");
   };
   let parsed: Value = serde_json::from_slice(&bytes).expect("forum json");
   assert_eq!(parsed["name"], "Thread");
   assert_eq!(parsed["message"]["content"], "edited");

   let missing_msg = br#"{"name":"Thread"}"#;
   assert_eq!(
      dispatch_forum_post_json_with(missing_msg, |_| OutgoingJsonOutcome::Blocked),
      OutgoingJsonOutcome::Unchanged
   );
}
