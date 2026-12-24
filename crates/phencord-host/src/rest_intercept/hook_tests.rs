//! Synthetic detour tests for `request_future_poll` / `request_future_drop`:
//! Poll #1 Ready, Pending -> Ready, ABA recycled future address, drop cleanup,
//! `HttpError` exclusion, `256 KiB` cap, UTF-8 filter, blacklist re-check, and
//! `SUPPRESS_REST_OBSERVE` TLS self-loop guard.

use std::sync::atomic::{
   AtomicU8,
   AtomicU16,
   AtomicUsize,
   Ordering,
};

use super::{
   drain_observed_events,
   filter::{
      ALL_CLASSES_MASK,
      MAX_INTERCEPT_BODY_BYTES,
      METHOD_GET_TAG,
      RestInterceptClass,
      classify_request,
   },
   hook::{
      detour_request_future_drop,
      detour_request_future_poll,
      set_test_trampolines,
      suppress_rest_observe,
   },
   set_subscribed_classes,
   state,
};

const TEST_STATE_OFF: usize = 0x100;
const POLL_PENDING_TAG: u64 = u64::MAX - 1;
const POLL_ERR_TAG: u64 = u64::MAX;
const GUILD_PATH: &str = "/guilds/1300000000000000003/profile";
const AUTH_PATH: &str = "/auth/sessions";

static FAKE_TAG: AtomicU8 = AtomicU8::new(0);
static FAKE_STATUS: AtomicU16 = AtomicU16::new(200);
static FAKE_BODY_PTR: AtomicUsize = AtomicUsize::new(0);
static FAKE_BODY_LEN: AtomicUsize = AtomicUsize::new(0);
static FAKE_NEXT_STATE: AtomicU8 = AtomicU8::new(3);
static FAKE_DROP_CALLS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C-unwind" fn fake_orig_poll(out: *mut u8, fut: *mut u8, _cx: usize) -> *mut u8 {
   let tag_val = match FAKE_TAG.load(Ordering::Acquire) {
      1 => POLL_PENDING_TAG,
      2 => POLL_ERR_TAG,
      _ => 0,
   };
   // SAFETY: Synthetic test buffers are `>= 0x110` bytes (`fut`) and `0x90`
   // bytes (`out`).
   unsafe {
      out.cast::<u64>().write_unaligned(tag_val);
      if tag_val == 0 {
         out.add(0x60)
            .cast::<u16>()
            .write_unaligned(FAKE_STATUS.load(Ordering::Acquire));
         out.add(0x70)
            .cast::<u64>()
            .write_unaligned(FAKE_BODY_PTR.load(Ordering::Acquire) as u64);
         out.add(0x78)
            .cast::<u64>()
            .write_unaligned(FAKE_BODY_LEN.load(Ordering::Acquire) as u64);
      }
      *fut.add(TEST_STATE_OFF) = FAKE_NEXT_STATE.load(Ordering::Acquire);
   }
   out
}

unsafe extern "C-unwind" fn fake_orig_drop(_fut: *mut u8) {
   FAKE_DROP_CALLS.fetch_add(1, Ordering::AcqRel);
}

fn make_future_with_method_bytes(state_byte: u8, method_bytes: [u8; 8], path: &str) -> Vec<u8> {
   let mut fut = vec![0u8; 0x120];
   fut[0x00..0x08].copy_from_slice(&method_bytes);
   fut[0x20..0x28].copy_from_slice(&(path.as_ptr() as u64).to_le_bytes());
   fut[0x28..0x30].copy_from_slice(&(path.len() as u64).to_le_bytes());
   fut[TEST_STATE_OFF] = state_byte;
   fut
}

fn make_future(state_byte: u8, method_tag: u8, path: &str) -> Vec<u8> {
   make_future_with_method_bytes(state_byte, [method_tag; 8], path)
}

fn setup() -> std::sync::MutexGuard<'static, ()> {
   let guard = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   state::reset_for_tests();
   FAKE_DROP_CALLS.store(0, Ordering::Release);
   FAKE_TAG.store(0, Ordering::Release);
   FAKE_STATUS.store(200, Ordering::Release);
   FAKE_NEXT_STATE.store(3, Ordering::Release);
   set_test_trampolines(
      fake_orig_poll as *const () as usize,
      fake_orig_drop as *const () as usize,
      TEST_STATE_OFF,
   );
   set_subscribed_classes(ALL_CLASSES_MASK);
   guard
}

#[test]
fn poll1_pending_then_poll2_ready_observes_once_and_ignores_http_error() {
   let _g = setup();
   let body = b"{\"ok\":true}";
   FAKE_BODY_PTR.store(body.as_ptr() as usize, Ordering::Release);
   FAKE_BODY_LEN.store(body.len(), Ordering::Release);

   let mut fut = make_future(0, METHOD_GET_TAG, GUILD_PATH);
   let mut out = [0u8; 0x90];

   // Poll #1 returns Pending -> tracked in IN_FLIGHT.
   FAKE_TAG.store(1, Ordering::Release);
   FAKE_NEXT_STATE.store(3, Ordering::Release);
   // SAFETY: Synthetic buffers live across detour call.
   let ret = unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
   assert_eq!(ret, out.as_mut_ptr());
   assert_eq!(state::in_flight_len(), 1);
   assert!(drain_observed_events().is_empty());

   // Corrupt initial fields on Poll #2 to prove state != 0 never re-reads them.
   fut[0x20..0x30].fill(0xAA);
   FAKE_TAG.store(0, Ordering::Release);
   // SAFETY: Synthetic buffers live across detour call.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
   assert_eq!(state::in_flight_len(), 0);
   let events = drain_observed_events();
   assert_eq!(events.len(), 1);
   assert_eq!(events[0].class, RestInterceptClass::GuildProfile);
   assert_eq!(events[0].status_code, 200);
   assert_eq!(events[0].body_json, "{\"ok\":true}");

   // Poll #1 Pending followed by Poll #2 HttpError frees slot and emits
   // nothing.
   let mut err_fut = make_future(0, METHOD_GET_TAG, GUILD_PATH);
   FAKE_TAG.store(1, Ordering::Release);
   // SAFETY: Synthetic buffers live across detour call.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), err_fut.as_mut_ptr(), 0) };
   assert_eq!(state::in_flight_len(), 1);
   FAKE_TAG.store(2, Ordering::Release);
   // SAFETY: Synthetic buffers live across detour call.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), err_fut.as_mut_ptr(), 0) };
   assert_eq!(state::in_flight_len(), 0);
   assert!(drain_observed_events().is_empty());
   state::reset_for_tests();
}

#[test]
fn cancelled_pending_future_frees_in_flight_slot_and_aba_reuse_never_leaks_auth() {
   let _g = setup();
   let secret = b"{\"token\":\"MUST_NOT_LEAK\"}";
   FAKE_BODY_PTR.store(secret.as_ptr() as usize, Ordering::Release);
   FAKE_BODY_LEN.store(secret.len(), Ordering::Release);

   let mut fut = make_future(0, METHOD_GET_TAG, GUILD_PATH);
   let mut out = [0u8; 0x90];

   // Cancelled future removed by `detour_request_future_drop`.
   FAKE_TAG.store(1, Ordering::Release);
   // SAFETY: Synthetic buffers live across detour calls.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
   assert_eq!(state::in_flight_len(), 1);
   // SAFETY: Synthetic buffer is live.
   unsafe { detour_request_future_drop(fut.as_mut_ptr()) };
   assert_eq!(state::in_flight_len(), 0);
   assert_eq!(FAKE_DROP_CALLS.load(Ordering::Acquire), 1);

   // ABA case: stale entry remains at `fut_addr`, then the heap slot is reused
   // for `/auth/sessions` without drop firing first.
   let guild_meta =
      classify_request(METHOD_GET_TAG, GUILD_PATH.as_bytes(), ALL_CLASSES_MASK).unwrap();
   state::insert_in_flight(fut.as_mut_ptr() as usize, guild_meta);
   let mut auth_fut = make_future(0, METHOD_GET_TAG, AUTH_PATH);
   // Copy `auth_fut` into the SAME `fut` address.
   fut.copy_from_slice(&auth_fut);
   auth_fut.clear();
   FAKE_TAG.store(0, Ordering::Release);
   // SAFETY: `fut` holds a valid Poll #1 `/auth/sessions` future.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
   assert_eq!(state::in_flight_len(), 0);
   assert!(drain_observed_events().is_empty());
   state::reset_for_tests();
}

#[test]
fn skips_oversized_invalid_utf8_and_suppressed_self_loops_and_blacklist_recheck() {
   let _g = setup();
   let mut out = [0u8; 0x90];

   // 256 KiB + 1 payload is skipped completely (never copies or forwards).
   let huge = vec![b'x'; MAX_INTERCEPT_BODY_BYTES + 1];
   FAKE_BODY_PTR.store(huge.as_ptr() as usize, Ordering::Release);
   FAKE_BODY_LEN.store(huge.len(), Ordering::Release);
   let mut fut = make_future(0, METHOD_GET_TAG, GUILD_PATH);
   // SAFETY: Synthetic buffers live across detour call.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
   assert!(drain_observed_events().is_empty());

   // Exact 256 KiB valid UTF-8 payload succeeds.
   let exact = vec![b'a'; MAX_INTERCEPT_BODY_BYTES];
   FAKE_BODY_PTR.store(exact.as_ptr() as usize, Ordering::Release);
   FAKE_BODY_LEN.store(exact.len(), Ordering::Release);
   fut[TEST_STATE_OFF] = 0;
   // SAFETY: Synthetic buffers live across detour call.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
   let ok = drain_observed_events();
   assert_eq!(ok.len(), 1);
   assert_eq!(ok[0].body_json.len(), MAX_INTERCEPT_BODY_BYTES);

   // Non-UTF-8 body dropped silently.
   let bad_utf8 = [0xFFu8, 0xFE, 0xFD];
   FAKE_BODY_PTR.store(bad_utf8.as_ptr() as usize, Ordering::Release);
   FAKE_BODY_LEN.store(bad_utf8.len(), Ordering::Release);
   fut[TEST_STATE_OFF] = 0;
   // SAFETY: Synthetic buffers live across detour call.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
   assert!(drain_observed_events().is_empty());

   // `SUPPRESS_REST_OBSERVE` TLS guard suppresses self-requests and restores on
   // drop.
   let small = b"{}";
   FAKE_BODY_PTR.store(small.as_ptr() as usize, Ordering::Release);
   FAKE_BODY_LEN.store(small.len(), Ordering::Release);
   {
      let _suppress = suppress_rest_observe();
      fut[TEST_STATE_OFF] = 0;
      // SAFETY: Synthetic buffers live across detour call.
      unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
      assert!(drain_observed_events().is_empty());
   }
   fut[TEST_STATE_OFF] = 0;
   // SAFETY: Synthetic buffers live across detour call.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
   assert_eq!(drain_observed_events().len(), 1);

   // Post-poll blacklist re-check blocks even a corrupted IN_FLIGHT entry
   // before reading `body_ptr` (set to invalid `0x10`!).
   FAKE_BODY_PTR.store(0x10, Ordering::Release);
   FAKE_BODY_LEN.store(16, Ordering::Release);
   state::insert_in_flight(
      fut.as_mut_ptr() as usize,
      super::filter::ClassifiedRequest {
         class:          RestInterceptClass::GuildProfile,
         channel_id:     None,
         guild_id:       Some(1_300_000_000_000_000_003),
         sanitized_path: "/auth/sessions".to_owned(),
      },
   );
   fut[TEST_STATE_OFF] = 3;
   // SAFETY: Blacklist re-check short-circuits before reading `out +
   // 0x60..0x80`.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
   assert!(drain_observed_events().is_empty());
   state::reset_for_tests();
}

#[test]
fn reads_method_discriminant_as_single_byte_ignoring_padding_bytes() {
   let _g = setup();
   let body = b"{\"ok\":true}";
   FAKE_BODY_PTR.store(body.as_ptr() as usize, Ordering::Release);
   FAKE_BODY_LEN.store(body.len(), Ordering::Release);
   let mut out = [0u8; 0x90];

   // Broadcast 64-bit GET discriminant (`0x0101_0101_0101_0101`) from LLVM
   // `mov xN, #0x101010101010101` must be accepted.
   let mut fut_broadcast = make_future_with_method_bytes(0, [0x01; 8], GUILD_PATH);
   // SAFETY: Synthetic buffers live across detour call.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), fut_broadcast.as_mut_ptr(), 0) };
   assert_eq!(drain_observed_events().len(), 1);

   // `strb` caller leaving arbitrary garbage in bytes `+0x01..+0x07` must still
   // be accepted as GET.
   let mut fut_garbage = make_future_with_method_bytes(
      0,
      [0x01, 0xDE, 0xAD, 0xBE, 0xEF, 0xFF, 0x42, 0x99],
      GUILD_PATH,
   );
   // SAFETY: Synthetic buffers live across detour call.
   unsafe { detour_request_future_poll(out.as_mut_ptr(), fut_garbage.as_mut_ptr(), 0) };
   assert_eq!(drain_observed_events().len(), 1);

   // Non-GET (`POST` tag 0x02) must be rejected both zero-padded and broadcast.
   for method_bytes in [[0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00], [0x02; 8]] {
      let mut fut_post = make_future_with_method_bytes(0, method_bytes, GUILD_PATH);
      // SAFETY: Synthetic buffers live across detour call.
      unsafe { detour_request_future_poll(out.as_mut_ptr(), fut_post.as_mut_ptr(), 0) };
      assert!(drain_observed_events().is_empty());
      assert_eq!(state::in_flight_len(), 0);
   }
   state::reset_for_tests();
}

#[test]
fn leaving_is_noted_without_a_subscriber() {
   use super::leaving::{
      self,
      METHOD_DELETE_TAG,
   };
   const ID: u64 = 1_300_000_000_000_000_099;

   let _g = setup();
   set_subscribed_classes(0);
   let path = format!("/users/@me/guilds/{ID}");
   let mut out = vec![0u8; 0x90];
   let mut send = || {
      let mut fut = make_future(0, METHOD_DELETE_TAG, &path);
      // SAFETY: both buffers are as large as the trampolines need.
      unsafe { detour_request_future_poll(out.as_mut_ptr(), fut.as_mut_ptr(), 0) };
      leaving::was_left(ID)
   };
   assert!(!send(), "nobody asked");
   leaving::watch(true);
   assert!(send());
   leaving::watch(false);
   assert_eq!(state::in_flight_len(), 0);
   assert!(drain_observed_events().is_empty());
}
