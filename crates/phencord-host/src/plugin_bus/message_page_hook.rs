//! Gives deleted messages back to Discord, see [`super::message_page`].
//!
//! Two functions are hooked while `POLICY_KEEP_DELETED` is on. The poll of the
//! request for a page knows which page it is; that is kept for the thread
//! while it runs. In it Discord reads the answer with the other function,
//! which gets the answer with the deleted messages in it instead.

use std::{
   cell::Cell,
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::atomic::{
      AtomicBool,
      AtomicUsize,
      Ordering,
   },
   time::{
      SystemTime,
      UNIX_EPOCH,
   },
};

use phencord_sigscan::{
   MessagePageSigs,
   PAGE_ANCHOR_OFF,
   PAGE_CHANNEL_OFF,
   PAGE_LIMIT_FROM_STATE,
   PAGE_PARSE_FAILED,
   PAGE_PART_OFF,
};

use super::{
   install_plugin_hooks::attach_once,
   message_page::{
      Merged,
      Page,
      Part,
      lines_of,
      merge,
   },
   retry::SyncOutcome,
   wave3_policy::{
      POLICY_KEEP_DELETED,
      is_policy_enabled,
   },
};
use crate::wasm_bridge::store_view;

const PLUGIN: &str = "keepDeleted";
/// Tells the plugin that it need not draw the messages of a channel itself.
const PAGE_EVENT: &str = "PHENCORD_MESSAGE_PAGE";
const DEFAULT_KEEP_HOURS: f64 = 24.0;
/// Longer answers are left alone.
const MAX_BODY: usize = 16 * 1024 * 1024;
/// States of the future in which its fields hold what was asked for.
const STATE_NEW: u8 = 0;
const STATE_WAITS: u8 = 3;

static ORIG_POLL: AtomicUsize = AtomicUsize::new(0);
static ORIG_PARSE: AtomicUsize = AtomicUsize::new(0);
static STATE_OFF: AtomicUsize = AtomicUsize::new(0);
static LOGGED_MISSING: AtomicBool = AtomicBool::new(false);
static LOGGED_SHAPE: AtomicBool = AtomicBool::new(false);
/// Discord could not read a page with deleted messages in it.
static BROKEN: AtomicBool = AtomicBool::new(false);
static LOGGED_OTHER: AtomicBool = AtomicBool::new(false);
/// How many pages came through, and how many messages were put into them.
static PAGES: AtomicUsize = AtomicUsize::new(0);
static ADDED: AtomicUsize = AtomicUsize::new(0);

thread_local! {
   /// The page whose request this thread polls.
   static PAGE: Cell<Option<Page>> = const { Cell::new(None) };
}

/// Sets [`PAGE`] back, also when Discord panics.
struct Polled(Option<Page>);

impl Drop for Polled {
   fn drop(&mut self) {
      PAGE.set(self.0);
   }
}

type PollFn = unsafe extern "C-unwind" fn(*mut c_void, *const u8, *mut c_void) -> *mut c_void;
type ParseFn = unsafe extern "C-unwind" fn(*mut c_void, *const StrRead) -> *mut c_void;

/// `serde_json::de::StrRead` with an unused scratch position in between.
#[repr(C)]
#[derive(Clone, Copy)]
struct StrRead {
   text:   *const u8,
   len:    usize,
   index:  usize,
   raw_at: usize,
   again:  *const u8,
   len2:   usize,
}

impl StrRead {
   const fn new(text: &str) -> Self {
      Self {
         text:   text.as_ptr(),
         len:    text.len(),
         index:  0,
         raw_at: 0,
         again:  text.as_ptr(),
         len2:   text.len(),
      }
   }

   fn is_unread(&self) -> bool {
      !self.text.is_null()
         && self.text == self.again
         && self.len == self.len2
         && self.index == 0
         && self.raw_at == 0
   }
}

/// Attaches the hooks once the policy is on.
///
/// # Safety
/// `sigs` must come from the scanner for the module at `base_live`.
pub(super) unsafe fn sync_hook(
   base_live: usize,
   sigs: Option<&MessagePageSigs>,
   outcome: &mut SyncOutcome,
) {
   if !is_policy_enabled(POLICY_KEEP_DELETED) || ORIG_POLL.load(Ordering::Acquire) != 0 {
      return;
   }
   let Some(sigs) = sigs else {
      if !LOGGED_MISSING.swap(true, Ordering::Relaxed) {
         log::warn!("message_page: not found on this Discord build, keepDeleted draws by itself");
      }
      return;
   };
   STATE_OFF.store(sigs.state_off, Ordering::Release);
   // The one that reads the page comes last: without it the other does nothing.
   // SAFETY: Upheld by the caller; the scanner checked the code of both.
   let attached = unsafe {
      attach_once(
         base_live,
         Some(sigs.parse_rva),
         detour_parse as *const () as usize,
         &ORIG_PARSE,
         true,
         outcome,
      ) && attach_once(
         base_live,
         Some(sigs.poll_rva),
         detour_poll as *const () as usize,
         &ORIG_POLL,
         true,
         outcome,
      )
   };
   if attached {
      log::info!("message_page: attached, deleted messages go back into their pages");
   }
}

/// What the request of `future` asks for.
///
/// # Safety
/// `future` must point to a live request future as the scanner checked it.
unsafe fn page_of(future: *const u8, state_off: usize) -> Option<Page> {
   // SAFETY: Upheld by the caller; all fields are initialised in these states.
   let word = |off: usize| unsafe { future.add(off).cast::<u64>().read_unaligned() };
   // SAFETY: As above.
   let byte = |off: usize| unsafe { future.add(off).read() };
   if !matches!(byte(state_off), STATE_NEW | STATE_WAITS) {
      return None;
   }
   let anchor = word(PAGE_ANCHOR_OFF);
   let part = match word(PAGE_PART_OFF) {
      0 => Part::Latest,
      1 => Part::Before(anchor),
      2 => Part::After(anchor),
      3 => Part::Around,
      _ => return None,
   };
   let limit = usize::from(byte(state_off + PAGE_LIMIT_FROM_STATE));
   // One message is asked for where only that one is wanted.
   (limit > 1).then(|| {
      Page {
         channel: word(PAGE_CHANNEL_OFF),
         part,
         limit,
      }
   })
}

unsafe extern "C-unwind" fn detour_poll(
   out: *mut c_void,
   future: *const u8,
   cx: *mut c_void,
) -> *mut c_void {
   // SAFETY: `ORIG_POLL` holds the trampoline of a function with this ABI,
   // published before the hook becomes active.
   let orig: PollFn = unsafe { std::mem::transmute(ORIG_POLL.load(Ordering::Acquire)) };
   let page = (is_policy_enabled(POLICY_KEEP_DELETED) && !future.is_null())
      // SAFETY: Discord passes the future it polls.
      .then(|| unsafe { page_of(future, STATE_OFF.load(Ordering::Acquire)) })
      .flatten();
   let _polled = Polled(PAGE.replace(page));
   // SAFETY: Forwards the original arguments.
   unsafe { orig(out, future, cx) }
}

/// The answer with the deleted messages of the page in it; None if it is left
/// alone and the plugin has to draw them.
fn with_deleted(page: Page, body: &str) -> Option<Merged> {
   let hours = store_view::number_setting(PLUGIN, "keepHours").unwrap_or(DEFAULT_KEEP_HOURS);
   let now = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map_or(0, |d| d.as_secs());
   let oldest = now.saturating_sub((hours * 3_600.0) as u64);
   let lines = store_view::with_entries(PLUGIN, |entries| lines_of(entries, page.channel, oldest))?;
   let Some(merged) = merge(body, page, &lines) else {
      if !LOGGED_SHAPE.swap(true, Ordering::Relaxed) {
         log::warn!("message_page: an answer looks unexpected, left alone");
      }
      return None;
   };
   let added = merged.added.len();
   let pages = PAGES.fetch_add(1, Ordering::Relaxed) + 1;
   let all = ADDED.fetch_add(added, Ordering::Relaxed) + added;
   let part = match page.part {
      Part::Latest => "latest",
      Part::Before(_) => "before",
      Part::After(_) => "after",
      Part::Around => "around",
   };
   // The first ones show that it works, later only what was done.
   if added > 0 || pages <= 5 {
      log::info!(
         "message_page: page {pages} ({part}, limit {}): {} saved, {added} added, {all} in all",
         page.limit,
         lines.len()
      );
   }
   Some(merged)
}

/// Discord has read the page.
fn was_read(channel: u64, added: &[u64]) {
   super::keep_deleted::remember(added);
   let data = serde_json::json!({ "channel_id": channel.to_string() });
   crate::wasm_bridge::dispatch_gateway_event(PAGE_EVENT, &data);
}

/// Lets Discord read `body`. None if it cannot; `out` may be written again
/// then.
///
/// # Safety
/// `orig` must be the function the scanner found, `out` a slot for its result.
unsafe fn read_instead(orig: ParseFn, out: *mut c_void, body: &str) -> Option<*mut c_void> {
   let read = StrRead::new(body);
   // SAFETY: Same shape as the reader of Discord. The result owns all it holds:
   // the answer itself is freed right after this call, too.
   let result = unsafe { orig(out, &raw const read) };
   // SAFETY: `orig` has written the result to `out`.
   let head = unsafe { out.cast::<u64>().read_unaligned() };
   (head != PAGE_PARSE_FAILED).then_some(result)
}

unsafe extern "C-unwind" fn detour_parse(out: *mut c_void, read: *const StrRead) -> *mut c_void {
   // SAFETY: `ORIG_PARSE` holds the trampoline of a function with this ABI,
   // published before the hook becomes active.
   let orig: ParseFn = unsafe { std::mem::transmute(ORIG_PARSE.load(Ordering::Acquire)) };
   let page = PAGE.take();
   if page.is_none()
      && is_policy_enabled(POLICY_KEEP_DELETED)
      && !LOGGED_OTHER.swap(true, Ordering::Relaxed)
   {
      log::info!("message_page: messages were read outside of a page, left alone");
   }
   let page = page.filter(|_| !BROKEN.load(Ordering::Relaxed));
   let merged = page.and_then(|page| {
      panic::catch_unwind(AssertUnwindSafe(|| {
         // SAFETY: Discord passes a reader that outlives this call.
         let read = unsafe { read.as_ref() }?;
         if !read.is_unread() || read.len > MAX_BODY {
            if !LOGGED_SHAPE.swap(true, Ordering::Relaxed) {
               log::warn!("message_page: an answer looks unexpected, left alone");
            }
            return None;
         }
         // SAFETY: The checked reader borrows this text for the call.
         let body = unsafe { std::slice::from_raw_parts(read.text, read.len) };
         with_deleted(page, std::str::from_utf8(body).ok()?)
      }))
      .ok()
      .flatten()
   });
   if let Some(merged) = merged.as_ref().filter(|merged| !merged.added.is_empty()) {
      // SAFETY: `out` is the slot Discord passes for the result.
      if let Some(result) = unsafe { read_instead(orig, out, &merged.body) } {
         let _ = panic::catch_unwind(|| was_read(page.map_or(0, |p| p.channel), &merged.added));
         return result;
      }
      // Read once more without them. Only the box of the error is lost.
      BROKEN.store(true, Ordering::Relaxed);
      log::error!("message_page: Discord could not read a page with deleted messages, now off");
   }
   // SAFETY: Forwards the original arguments.
   let result = unsafe { orig(out, read) };
   if let Some(page) = page.filter(|_| merged.is_some_and(|merged| merged.added.is_empty())) {
      let _ = panic::catch_unwind(|| was_read(page.channel, &[]));
   }
   result
}

#[cfg(test)]
mod tests {
   use super::*;

   const STATE: usize = 0x312;

   fn future(part: u64, state: u8, limit: u8) -> Vec<u8> {
      let mut future = vec![0; 0x320];
      future[..8].copy_from_slice(&part.to_le_bytes());
      future[PAGE_ANCHOR_OFF..][..8].copy_from_slice(&42_u64.to_le_bytes());
      future[PAGE_CHANNEL_OFF..][..8].copy_from_slice(&900_u64.to_le_bytes());
      future[STATE] = state;
      future[STATE + 1] = limit;
      future
   }

   #[test]
   fn the_page_is_read_from_the_future() {
      let read = |part, state, limit| {
         let future = future(part, state, limit);
         // SAFETY: The buffer is longer than all offsets.
         unsafe { page_of(future.as_ptr(), STATE) }
      };
      let page = |part, limit| {
         Some(Page {
            channel: 900,
            part,
            limit,
         })
      };
      assert_eq!(read(0, 0, 50), page(Part::Latest, 50));
      assert_eq!(read(1, 3, 50), page(Part::Before(42), 50));
      assert_eq!(read(2, 3, 100), page(Part::After(42), 100));
      assert_eq!(read(3, 0, 50), page(Part::Around, 50));
      assert_eq!(read(3, 0, 1), None, "only one message is wanted");
      assert_eq!(read(0, 1, 50), None, "done");
      assert_eq!(read(4, 0, 50), None);
   }

   #[test]
   fn a_page_discord_cannot_read_is_noticed() {
      unsafe extern "C-unwind" fn parse(out: *mut c_void, read: *const StrRead) -> *mut c_void {
         // SAFETY: The test passes both.
         unsafe {
            let is_page = (*read).len > 2;
            let head = if is_page { 1 } else { PAGE_PARSE_FAILED };
            out.cast::<u64>().write(head);
         }
         out
      }
      let mut out = 0_u64;
      // SAFETY: `out` is live and has room for what `parse` writes.
      let mut is_read =
         |body| unsafe { read_instead(parse, (&raw mut out).cast(), body) }.is_some();
      assert!(is_read("[{}]"));
      assert!(!is_read("[]"));
   }

   #[test]
   fn the_parser_gets_a_reader_like_discords() {
      unsafe extern "C-unwind" fn parse(out: *mut c_void, read: *const StrRead) -> *mut c_void {
         // SAFETY: The test passes both.
         unsafe { out.cast::<StrRead>().write(*read) };
         out
      }
      unsafe extern "C-unwind" fn poll(
         out: *mut c_void,
         _: *const u8,
         _: *mut c_void,
      ) -> *mut c_void {
         let seen = out.cast::<Option<Page>>();
         // SAFETY: The test passes a live slot.
         unsafe { seen.write(PAGE.get()) };
         out
      }
      use crate::plugin_bus::wave3_policy::set_policy_state;
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      ORIG_PARSE.store(parse as *const () as usize, Ordering::Release);
      ORIG_POLL.store(poll as *const () as usize, Ordering::Release);
      STATE_OFF.store(STATE, Ordering::Release);

      let read = StrRead::new("[]");
      let mut out = StrRead::new("");
      PAGE.set(None);
      // SAFETY: Both pointers are live for the call.
      unsafe { detour_parse((&raw mut out).cast(), &raw const read) };
      assert!(out.is_unread() && out.text == read.text, "not a page");

      let future = future(0, 0, 50);
      let mut seen = None;
      let mut call = || {
         // SAFETY: All pointers are live for the call.
         unsafe {
            detour_poll(
               (&raw mut seen).cast(),
               future.as_ptr(),
               std::ptr::null_mut(),
            )
         };
         seen.map(|page: Page| page.channel)
      };
      set_policy_state(POLICY_KEEP_DELETED, 200, 0);
      assert_eq!(call(), Some(900));
      assert_eq!(PAGE.get(), None, "only while it is polled");
      set_policy_state(0, 200, 0);
      assert_eq!(call(), None, "off");
      ORIG_PARSE.store(0, Ordering::Release);
      ORIG_POLL.store(0, Ordering::Release);
   }
}
