//! Lazy detours that have Discord read what a message said before
//! (`messageLogger`) as a part of its text, on Windows `x86_64` only. So the
//! old versions are text like any other: they can be selected and copied, and
//! have their markdown. Discord's own copy of the message stays as it is.
//!
//! - `edit_prepare_rva` and `edit_lower_rva` read a message for the chat. While
//!   they run, `edit_parse_rva` gets the text with the old versions in it. It
//!   compares the text with what it knows, so nothing of that is left behind.
//! - `edit_note_rva` adds what Discord writes for a time. The time of an old
//!   version keeps its tooltip but reads "(edited)".
//! - `edit_reuse_rvas` find the message as it was read before. They find
//!   nothing when its old versions changed since.

use std::{
   cell::RefCell,
   sync::{
      Arc,
      Once,
      atomic::{
         AtomicBool,
         AtomicUsize,
         Ordering,
      },
   },
};

use phencord_sigscan::{
   MAX_EDIT_ROWS,
   MESSAGE_ID_OFF,
   NOTE_BOX_OFF,
   NOTE_STYLE_SIZE,
   NOTE_TEXT_LEN_OFF,
   NOTE_TEXT_PTR_OFF,
   PARSE_ID_OFF,
   PARSE_KIND_OFF,
   Wave3HookSigs,
};

use super::{
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
};
use crate::gpui::old_edits::{
   self,
   MARK,
   NOTE,
   Versions,
};

static ORIG_REUSE: [AtomicUsize; MAX_EDIT_ROWS] = [const { AtomicUsize::new(0) }; MAX_EDIT_ROWS];
static ORIG_PREPARE: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOWER: AtomicUsize = AtomicUsize::new(0);
static ORIG_PARSE: AtomicUsize = AtomicUsize::new(0);
static ORIG_NOTE: AtomicUsize = AtomicUsize::new(0);
/// Whether all of them are attached; before that they change nothing.
static IS_LIVE: AtomicBool = AtomicBool::new(false);

type ReuseFn =
   unsafe extern "C-unwind" fn(usize, usize, usize, *const u8, usize, usize, usize) -> usize;
type PrepareFn = unsafe extern "C-unwind" fn(
   usize,
   *const u8,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
) -> usize;
type LowerFn = unsafe extern "C-unwind" fn(usize, *const u8, usize, usize) -> usize;
type ParseFn = unsafe extern "C-unwind" fn(usize, usize, *const u8, *const usize, usize) -> usize;
type NoteFn =
   unsafe extern "C-unwind" fn(*const u8, *const u8, usize, *const u8, *const u32) -> usize;

const REUSE_DETOURS: [ReuseFn; MAX_EDIT_ROWS] = [detour_reuse::<0>, detour_reuse::<1>];
/// Longer texts are left alone; Discord takes 4000 characters.
const MAX_TEXT_BYTES: usize = 64 * 1_024;
/// What `edit_note_rva` is told about a time: this, whether it is relative, the
/// time and its tooltip.
const NOTE_TIME: u32 = 10;
const MAX_DATE_BYTES: usize = 256;

/// Attaches the detours once there are old versions.
///
/// # Safety
/// `sigs` must be the scan of the Discord loaded at `base_live`.
#[cfg_attr(
   not(all(target_os = "windows", target_arch = "x86_64")),
   allow(unused_variables)
)]
pub(super) unsafe fn sync_old_edit_hooks(
   base_live: usize,
   sigs: &Wave3HookSigs,
   attach_all: bool,
   outcome: &mut SyncOutcome,
   summary: &mut Wave3InstallSummary,
) {
   #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
   {
      if !(attach_all || old_edits::is_any()) || IS_LIVE.load(Ordering::Acquire) {
         return;
      }
      let rows = &sigs.edit_reuse_rvas;
      if !(1..=MAX_EDIT_ROWS).contains(&rows.len()) {
         static ONCE: Once = Once::new();
         ONCE.call_once(|| {
            log::warn!(
               "old edits: this Discord reads messages in an unknown way, old versions are drawn \
                above them and cannot be selected"
            );
         });
         return;
      }
      let targets = [
         (
            sigs.edit_prepare_rva,
            detour_prepare as *const () as usize,
            &ORIG_PREPARE,
         ),
         (
            sigs.edit_lower_rva,
            detour_lower as *const () as usize,
            &ORIG_LOWER,
         ),
         (
            sigs.edit_parse_rva,
            detour_parse as *const () as usize,
            &ORIG_PARSE,
         ),
         (
            sigs.edit_note_rva,
            detour_note as *const () as usize,
            &ORIG_NOTE,
         ),
      ];
      let rows = rows.iter().enumerate().map(|(at, &rva)| {
         (
            Some(rva),
            REUSE_DETOURS[at] as *const () as usize,
            &ORIG_REUSE[at],
         )
      });
      let mut all = true;
      for (rva, detour, slot) in targets.into_iter().chain(rows) {
         // SAFETY: The scan finds these only together and by what they do. The
         // detours take as many arguments as Discord gives them, or one more
         // that is only passed on.
         unsafe {
            attach_if_needed(summary, true, base_live, rva, detour, slot, false, outcome);
         }
         all &= slot.load(Ordering::Acquire) != 0;
      }
      if all && !IS_LIVE.swap(true, Ordering::AcqRel) {
         log::info!("old edits: Discord reads old versions as a part of their message");
         crate::ui_tap::request_refresh();
      }
   }
}

/// The message Discord is reading for the chat.
struct Reading {
   id:       u64,
   versions: Arc<Versions>,
   /// They are in the text that was read.
   is_used:  bool,
}

thread_local! {
   static READING: RefCell<Option<Reading>> = const { RefCell::new(None) };
}

/// Puts back what was being read, also when Discord panics.
struct Restore(Option<Reading>);

impl Drop for Restore {
   fn drop(&mut self) {
      READING.replace(self.0.take());
   }
}

/// Runs `read`, which reads `message`. Also returns the old versions if they
/// got into its text, and the id of the message, 0 if this is not in use.
///
/// # Safety
/// `message` must be null or a live message.
unsafe fn reading<R>(message: *const u8, read: impl FnOnce() -> R) -> (R, Option<Reading>, u64) {
   if message.is_null() || !IS_LIVE.load(Ordering::Acquire) {
      return (read(), None, 0);
   }
   // SAFETY: the scan saw Discord compare the id there.
   let id = unsafe { message.add(MESSAGE_ID_OFF).cast::<u64>().read_unaligned() };
   let now = old_edits::shown(id).map(|versions| {
      Reading {
         id,
         versions,
         is_used: false,
      }
   });
   let restore = Restore(READING.replace(now));
   let result = read();
   let done = READING.take().filter(|done| done.is_used);
   drop(restore);
   (result, done, id)
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn detour_prepare(
   out: usize,
   message: *const u8,
   shared: usize,
   a3: usize,
   a4: usize,
   a5: usize,
   a6: usize,
   a7: usize,
   a8: usize,
   a9: usize,
   a10: usize,
   a11: usize,
   a12: usize,
   a13: usize,
   a14: usize,
) -> usize {
   // SAFETY: Published before the function was patched.
   let orig: PrepareFn = unsafe { std::mem::transmute(ORIG_PREPARE.load(Ordering::Acquire)) };
   // SAFETY: Discord's own arguments; `message` is live during the call.
   let (result, done, id) = unsafe {
      reading(message, || {
         orig(
            out, message, shared, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14,
         )
      })
   };
   if id != 0 {
      old_edits::was_read(id, done.as_ref().map(|done| &done.versions));
   }
   result
}

unsafe extern "C-unwind" fn detour_lower(
   row: usize,
   message: *const u8,
   a2: usize,
   a3: usize,
) -> usize {
   // SAFETY: Published before the function was patched.
   let orig: LowerFn = unsafe { std::mem::transmute(ORIG_LOWER.load(Ordering::Acquire)) };
   // SAFETY: Discord's own arguments; `message` is live during the call.
   let (result, done, id) = unsafe { reading(message, || orig(row, message, a2, a3)) };
   // Some rows only get their text here. If not this one, `detour_prepare`
   // told already.
   if let Some(done) = done {
      old_edits::was_read(id, Some(&done.versions));
   }
   result
}

/// The text with the old versions of the message being read, if it is that of
/// `key`.
///
/// # Safety
/// `key` and `text` must be live arguments of `edit_parse_rva`.
unsafe fn with_versions(key: *const u8, text: *const usize) -> Option<String> {
   READING.with_borrow_mut(|reading| {
      let reading = reading.as_mut()?;
      // SAFETY: the scan saw Discord write both there. The text is either an
      // address with a length, or null and the address of an `Arc<str>`, whose
      // text begins behind its two counts.
      let bytes = unsafe {
         let kind = key.add(PARSE_KIND_OFF).cast::<u32>().read_unaligned();
         let id = key.add(PARSE_ID_OFF).cast::<u64>().read_unaligned();
         if kind != 0 || id != reading.id {
            return None;
         }
         let (ptr, len) = match (*text, *text.add(1)) {
            (0, 0) => return None,
            (0, shared) => {
               let shared = shared as *const usize;
               ((*shared).checked_add(0x10)?, *shared.add(1))
            },
            whole => whole,
         };
         if len > MAX_TEXT_BYTES {
            return None;
         }
         std::slice::from_raw_parts(ptr as *const u8, len)
      };
      let now = std::str::from_utf8(bytes).ok()?;
      reading.is_used = true;
      Some(old_edits::join(&reading.versions, now))
   })
}

unsafe extern "C-unwind" fn detour_parse(
   out: usize,
   cache: usize,
   key: *const u8,
   text: *const usize,
   flag: usize,
) -> usize {
   // SAFETY: Published before the function was patched.
   let orig: ParseFn = unsafe { std::mem::transmute(ORIG_PARSE.load(Ordering::Acquire)) };
   if !key.is_null() && !text.is_null() {
      // SAFETY: Discord's own arguments.
      if let Some(joined) = unsafe { with_versions(key, text) } {
         static FIRST: Once = Once::new();
         FIRST.call_once(|| log::info!("old edits: put old versions into the text of a message"));
         let whole = [joined.as_ptr() as usize, joined.len()];
         // SAFETY: Discord copies a text that is given as an address and a
         // length, so this one may go after the call.
         return unsafe { orig(out, cache, key, whole.as_ptr(), flag) };
      }
   }
   // SAFETY: Discord's own arguments.
   unsafe { orig(out, cache, key, text, flag) }
}

/// Logs once, without any of the text, that a time came with no mark before it.
/// That is fine for a time somebody wrote, else Discord changed the mark.
///
/// # Safety
/// `all` must be the live first argument of `edit_note_rva`.
unsafe fn note_other_time(all: *const u8) {
   static ONCE: Once = Once::new();
   if ONCE.is_completed() || READING.with_borrow(Option::is_none) {
      return;
   }
   // SAFETY: as in `ends_with_mark`.
   let text = unsafe {
      let ptr = all.add(NOTE_TEXT_PTR_OFF).cast::<*const u8>().read();
      let len = all.add(NOTE_TEXT_LEN_OFF).cast::<usize>().read();
      std::str::from_utf8(std::slice::from_raw_parts(ptr, len))
   };
   if let Ok(text) = text {
      // The mark would be 3, 2 and 3 bytes, from the end.
      let widths: Vec<usize> = text.chars().rev().take(3).map(char::len_utf8).collect();
      ONCE.call_once(|| {
         log::info!(
            "old edits: a time without a mark, after {} bytes that end with characters of \
             {widths:?} bytes",
            text.len()
         );
      });
   }
}

/// Whether the text that `edit_note_rva` adds to ends with the mark of an old
/// version of the message being read.
///
/// # Safety
/// `all` must be its live first argument.
unsafe fn ends_with_mark(all: *const u8) -> bool {
   if READING.with_borrow(Option::is_none) {
      return false;
   }
   // SAFETY: a `String`, as the scan saw Discord read its length there.
   unsafe {
      let ptr = all.add(NOTE_TEXT_PTR_OFF).cast::<*const u8>().read();
      let len = all.add(NOTE_TEXT_LEN_OFF).cast::<usize>().read();
      len >= MARK.len()
         && std::slice::from_raw_parts(ptr.add(len - MARK.len()), MARK.len()) == MARK.as_bytes()
   }
}

/// Learns how Discord writes times from what it wrote for an old version.
/// Returns whether that is the time of one.
///
/// # Safety
/// `text` must be null or have `len` live bytes.
unsafe fn learn_date(text: *const u8, len: usize) -> bool {
   if text.is_null() || len > MAX_DATE_BYTES {
      return false;
   }
   let versions = READING.with_borrow(|reading| {
      reading
         .as_ref()
         .map(|reading| Arc::clone(&reading.versions))
   });
   // SAFETY: per the contract.
   let text = std::str::from_utf8(unsafe { std::slice::from_raw_parts(text, len) });
   match (versions, text) {
      (Some(versions), Ok(text)) => old_edits::learn_date(&versions, text),
      _ => false,
   }
}

unsafe extern "C-unwind" fn detour_note(
   all: *const u8,
   text: *const u8,
   len: usize,
   style: *const u8,
   about: *const u32,
) -> usize {
   // SAFETY: Published before the function was patched.
   let orig: NoteFn = unsafe { std::mem::transmute(ORIG_NOTE.load(Ordering::Acquire)) };
   let is_known = !all.is_null() && !style.is_null() && !about.is_null();
   // SAFETY: Discord's own arguments.
   if is_known && unsafe { ends_with_mark(all) } {
      // SAFETY: `about` begins with what it is.
      let kind = unsafe { *about };
      static FIRST: Once = Once::new();
      FIRST.call_once(|| log::info!("old edits: Discord noted {kind} at the mark of a version"));
      // SAFETY: Discord's own text is live during the call.
      let is_time = unsafe { learn_date(text, len) };
      if is_time || kind == NOTE_TIME {
         let mut plain = [0_u64; NOTE_STYLE_SIZE / 8];
         let bytes = plain.as_mut_ptr().cast::<u8>();
         // SAFETY: a style has this size and nothing in it that is dropped, as
         // Discord copies it from piece to piece. Discord copies the text too.
         return unsafe {
            std::ptr::copy_nonoverlapping(style, bytes, NOTE_STYLE_SIZE);
            bytes.add(NOTE_BOX_OFF).write(0);
            orig(all, NOTE.as_ptr(), NOTE.len(), bytes, about)
         };
      }
   }
   // SAFETY: Discord's own arguments; `about` begins with what it is.
   unsafe {
      if is_known && *about == NOTE_TIME && !ends_with_mark(all) {
         note_other_time(all);
      }
      orig(all, text, len, style, about)
   }
}

unsafe extern "C-unwind" fn detour_reuse<const AT: usize>(
   before: usize,
   a1: usize,
   a2: usize,
   message: *const u8,
   a4: usize,
   a5: usize,
   a6: usize,
) -> usize {
   if IS_LIVE.load(Ordering::Acquire) && !message.is_null() {
      // SAFETY: the scan saw Discord compare the id there.
      let id = unsafe { message.add(MESSAGE_ID_OFF).cast::<u64>().read_unaligned() };
      if old_edits::is_stale(id) {
         static FIRST: Once = Once::new();
         FIRST.call_once(|| log::info!("old edits: had Discord read a message again"));
         // As Discord answers for another message than before.
         return 0;
      }
   }
   // SAFETY: Published before the function was patched.
   let orig: ReuseFn = unsafe { std::mem::transmute(ORIG_REUSE[AT].load(Ordering::Acquire)) };
   // SAFETY: Discord's own arguments.
   unsafe { orig(before, a1, a2, message, a4, a5, a6) }
}

#[cfg(all(test, target_os = "windows", target_arch = "x86_64"))]
mod tests {
   use std::sync::PoisonError;

   use super::*;

   const ID: u64 = 77;

   fn versions() -> Versions {
      Versions {
         old:    vec!["before".to_owned()],
         since:  vec![None, Some(5)],
         now:    String::new(),
         inline: true,
      }
   }

   fn message() -> Vec<u8> {
      let mut message = vec![0_u8; 0x2B0];
      message[MESSAGE_ID_OFF..MESSAGE_ID_OFF + 8].copy_from_slice(&ID.to_ne_bytes());
      message
   }

   fn key(kind: u32, id: u64) -> Vec<u8> {
      let mut key = vec![0_u8; 0x70];
      key[PARSE_KIND_OFF..PARSE_KIND_OFF + 4].copy_from_slice(&kind.to_ne_bytes());
      key[PARSE_ID_OFF..PARSE_ID_OFF + 8].copy_from_slice(&id.to_ne_bytes());
      key
   }

   #[test]
   fn only_the_text_of_the_message_being_read_is_changed() {
      let _lock = old_edits::TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      old_edits::clear();
      old_edits::set(ID, versions());
      IS_LIVE.store(true, Ordering::Release);
      let message = message();
      // As `Arc<str>`: two counts, then the text.
      let mut shared = vec![0_u8; 0x10];
      shared.extend_from_slice(b"now");
      let content = [shared.as_ptr() as usize, 3];
      let by_arc = [0, content.as_ptr() as usize];
      let by_address = [content[0] + 0x10, 3];
      let wanted = format!("before{MARK}<t:5:F>\nnow");

      // SAFETY: all of them are laid out as Discord does it.
      unsafe {
         assert_eq!(with_versions(key(0, ID).as_ptr(), by_arc.as_ptr()), None);
         let (found, done, id) = reading(message.as_ptr(), || {
            [
               with_versions(key(0, ID).as_ptr(), by_arc.as_ptr()),
               with_versions(key(0, ID).as_ptr(), by_address.as_ptr()),
               with_versions(key(0, 5).as_ptr(), by_arc.as_ptr()),
               with_versions(key(1, ID).as_ptr(), by_arc.as_ptr()),
            ]
         });
         assert_eq!(found, [Some(wanted.clone()), Some(wanted), None, None]);
         assert!(done.is_some() && id == ID);
         assert_eq!(with_versions(key(0, ID).as_ptr(), by_arc.as_ptr()), None);

         let (_, unused, _) = reading(message.as_ptr(), || ());
         assert!(unused.is_none(), "it has no text");
      }
      IS_LIVE.store(false, Ordering::Release);
      old_edits::clear();
   }

   #[test]
   fn finds_the_mark_at_the_end_of_a_text() {
      let _lock = old_edits::TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let has_mark = |text: &str| {
         let all = [text.len(), text.as_ptr() as usize, text.len()];
         // SAFETY: a `String` as Discord has it.
         unsafe { ends_with_mark(all.as_ptr().cast()) }
      };
      let marked = format!("a {MARK}");
      assert!(!has_mark(&marked), "nothing is being read");
      let restore = Restore(READING.replace(Some(Reading {
         id:       ID,
         versions: Arc::new(versions()),
         is_used:  true,
      })));
      assert!(has_mark(&marked));
      assert!(!has_mark("a") && !has_mark("") && !has_mark(&format!("{MARK}b")));
      drop(restore);
      assert!(READING.with_borrow(Option::is_none));
   }
}
