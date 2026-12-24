//! Isolated `unsafe` detours for Discord's `RequestFuture::poll` (`sret`) and
//! `RequestFuture::drop`, plus the `SUPPRESS_REST_OBSERVE` TLS self-loop guard.

use std::{
   cell::Cell,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_hook::{
   HookError,
   InlineHook,
};

use super::{
   filter::{
      self,
      ClassifiedRequest,
      MAX_INTERCEPT_BODY_BYTES,
      MAX_PATH_BYTES,
      ObservedRestEvent,
   },
   leaving,
   state,
};

type RequestFuturePollFn = unsafe extern "C-unwind" fn(*mut u8, *mut u8, usize) -> *mut u8;
type RequestFutureDropFn = unsafe extern "C-unwind" fn(*mut u8);

pub(super) static ORIG_REQUEST_FUTURE_POLL: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_REQUEST_FUTURE_DROP: AtomicUsize = AtomicUsize::new(0);
static STATE_OFF: AtomicUsize = AtomicUsize::new(0);

const POLL_PENDING_TAG: u64 = u64::MAX - 1;
const POLL_ERR_TAG: u64 = u64::MAX;
const MIN_VALID_PTR: usize = 0x10000;

// Verified `2.0.101686` initial `RequestFuture` field offsets (read ONLY when
// `*(fut + state_off) == 0`, before `orig_poll` mutates the generator state).
const FUT_METHOD_OFF: usize = 0x00;
const FUT_PATH_PTR_OFF: usize = 0x20;
const FUT_PATH_LEN_OFF: usize = 0x28;

// Verified `2.0.101686` / `2.0.101991` `Poll::Ready(Ok(Response))` layout
// written to `out`. `Response.body` is a non-`#[repr(C)]` `bytes::Bytes`
// (`vtable@+0x68, ptr@+0x70, len@+0x78, data@+0x80`), so responses are only
// observed read-only and never rewritten in-flight across allocators.
const OUT_TAG_OFF: usize = 0x00;
const OUT_RESP_STATUS_OFF: usize = 0x60;
const OUT_RESP_BODY_PTR_OFF: usize = 0x70;
const OUT_RESP_BODY_LEN_OFF: usize = 0x78;

thread_local! {
   static SUPPRESS_REST_OBSERVE: Cell<bool> = const { Cell::new(false) };
}

/// RAII guard preventing Phencord's own `actions::rest` polls from re-entering
/// REST observation on the current thread.
pub(crate) struct SuppressRestObserveGuard {
   prev: bool,
}

impl Drop for SuppressRestObserveGuard {
   fn drop(&mut self) {
      SUPPRESS_REST_OBSERVE.with(|flag| flag.set(self.prev));
   }
}

/// Suppresses `rest_intercept` observation on the current thread until the
/// returned guard drops.
pub(crate) fn suppress_rest_observe() -> SuppressRestObserveGuard {
   let prev = SUPPRESS_REST_OBSERVE.with(|flag| flag.replace(true));
   SuppressRestObserveGuard { prev }
}

#[inline]
fn is_suppressed() -> bool {
   SUPPRESS_REST_OBSERVE.with(Cell::get)
}

/// # Safety
/// `ptr.add(off)` must be readable for 8 bytes.
#[inline]
unsafe fn read_u64_le(ptr: *const u8, off: usize) -> u64 {
   // SAFETY: Caller guarantees `ptr.add(off)` is valid for an 8-byte read.
   unsafe {
      let mut bytes = [0u8; 8];
      std::ptr::copy_nonoverlapping(ptr.add(off), bytes.as_mut_ptr(), 8);
      u64::from_le_bytes(bytes)
   }
}

/// # Safety
/// `ptr.add(off)` must be readable for 2 bytes.
#[inline]
unsafe fn read_u16_le(ptr: *const u8, off: usize) -> u16 {
   // SAFETY: Caller guarantees `ptr.add(off)` is valid for a 2-byte read.
   unsafe {
      let mut bytes = [0u8; 2];
      std::ptr::copy_nonoverlapping(ptr.add(off), bytes.as_mut_ptr(), 2);
      u16::from_le_bytes(bytes)
   }
}

/// Returns `(was_poll1, classified)` so post-poll skips a redundant `IN_FLIGHT`
/// lookup when Poll #1 was already cleared and rejected.
///
/// # Safety
/// `fut` must point to a live `RequestFuture` on Poll #1 (`state == 0`).
unsafe fn pre_poll_classify(fut: *mut u8, fut_addr: usize) -> (bool, Option<ClassifiedRequest>) {
   let state_off = STATE_OFF.load(Ordering::Acquire);
   // SAFETY: `state_off` was validated by
   // `RestActionSigs::has_rest_intercept()` (`state_off == size - 8 < size`)
   // for this build's `RequestFuture`.
   let fut_state = unsafe { *fut.add(state_off) };
   if fut_state != 0 {
      return (false, None);
   }
   // Unconditionally clear any stale entry for `fut_addr` BEFORE classifying
   // the new request so recycled heap addresses can never misattribute bodies.
   if state::IN_FLIGHT_COUNT.load(Ordering::Acquire) > 0 {
      let _ = state::remove_in_flight(fut_addr);
   }
   let active_mask = state::SUBSCRIBED_CLASSES.load(Ordering::Acquire);
   if active_mask == 0 && !leaving::is_watched() {
      return (true, None);
   }
   // SAFETY: Because `fut_state == 0`, `fut` still contains the untouched
   // initial `RequestFuture` fields (`method@+0x00` 1-byte `u8` discriminant,
   // `path_ptr@+0x20`, `path_len@+0x28`). Reading only 1 byte avoids the 7
   // padding/broadcast bytes LLVM leaves in `+0x01..+0x07`.
   let (method_tag, path_ptr, path_len) = unsafe {
      (
         *fut.add(FUT_METHOD_OFF),
         read_u64_le(fut, FUT_PATH_PTR_OFF) as usize,
         read_u64_le(fut, FUT_PATH_LEN_OFF) as usize,
      )
   };
   if path_ptr < MIN_VALID_PTR || path_len == 0 || path_len > MAX_PATH_BYTES {
      return (true, None);
   }
   // SAFETY: `path_ptr` is non-null (`>= 0x10000`) and `path_len <=
   // MAX_PATH_BYTES` from Discord's live Poll #1 `RequestFuture` path slice.
   let path_bytes = unsafe { std::slice::from_raw_parts(path_ptr as *const u8, path_len) };
   if leaving::is_watched() {
      leaving::note(method_tag, path_bytes);
   }
   (
      true,
      filter::classify_request(method_tag, path_bytes, active_mask),
   )
}

/// # Safety
/// `out` must hold a live `Poll::Ready(Ok(Response))` written by `orig_poll`.
unsafe fn observe_response_readonly(out: *mut u8, meta: ClassifiedRequest) {
   // SAFETY: Caller verified `tag` is neither `POLL_PENDING_TAG` nor
   // `POLL_ERR_TAG`, and re-verified the subscriber bitmask and blacklist.
   let (status_code, body_ptr, body_len) = unsafe {
      (
         read_u16_le(out, OUT_RESP_STATUS_OFF),
         read_u64_le(out, OUT_RESP_BODY_PTR_OFF) as usize,
         read_u64_le(out, OUT_RESP_BODY_LEN_OFF) as usize,
      )
   };
   if body_len > MAX_INTERCEPT_BODY_BYTES {
      return;
   }
   let body_json = if body_len == 0 {
      String::new()
   } else if body_ptr < MIN_VALID_PTR {
      return;
   } else {
      // SAFETY: `body_ptr` backs the live `bytes::Bytes` payload of `Response`
      // before `orig_poll` returns ownership to Discord; bounded to 256 KiB and
      // never mutated.
      let raw = unsafe { std::slice::from_raw_parts(body_ptr as *const u8, body_len) }.to_vec();
      match String::from_utf8(raw) {
         Ok(s) => s,
         Err(_) => return,
      }
   };
   state::push_observed(ObservedRestEvent {
      class: meta.class,
      status_code,
      channel_id: meta.channel_id,
      guild_id: meta.guild_id,
      sanitized_path: meta.sanitized_path,
      body_json,
   });
   #[cfg(not(test))]
   {
      crate::wasm_v2_io::notify_rest_observed();
      crate::ui_tap::post_ui_thread();
   }
}

/// `RequestFuture::poll` `sret` detour (`(out, fut, cx) -> out`).
///
/// # Safety
/// Must only be invoked via `InlineHook::attach_sret_into` (or matching unit
/// test trampoline) with valid `out` and `fut` pointers.
pub(super) unsafe extern "C-unwind" fn detour_request_future_poll(
   out: *mut u8,
   fut: *mut u8,
   cx: usize,
) -> *mut u8 {
   let tramp = ORIG_REQUEST_FUTURE_POLL.load(Ordering::Acquire);
   if tramp == 0 {
      return out;
   }
   // SAFETY: `ORIG_REQUEST_FUTURE_POLL` was published before patching via
   // `attach_sret_into`.
   let orig: RequestFuturePollFn = unsafe { std::mem::transmute(tramp) };

   // Zero-overhead fast path when poisoned or no REST observers are active or
   // in flight.
   if state::POISONED.load(Ordering::Relaxed)
      || (state::SUBSCRIBED_CLASSES.load(Ordering::Relaxed) == 0
         && state::IN_FLIGHT_COUNT.load(Ordering::Relaxed) == 0
         && !leaving::is_watched())
   {
      // SAFETY: Forwarding unchanged arguments straight to the trampoline.
      return unsafe { orig(out, fut, cx) };
   }
   if fut.is_null() || out.is_null() || is_suppressed() {
      // SAFETY: Forwarding unchanged arguments straight to the trampoline.
      return unsafe { orig(out, fut, cx) };
   }

   let fut_addr = fut as usize;
   let (was_poll1, poll1_meta) = match panic::catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: `fut` is non-null and live for the duration of this poll call.
      unsafe { pre_poll_classify(fut, fut_addr) }
   })) {
      Ok(res) => res,
      Err(_) => {
         state::record_panic();
         (false, None)
      },
   };

   // Always invoke the original poll outside `catch_unwind`.
   // SAFETY: Forwarding unchanged arguments to Discord's `RequestFuture::poll`.
   let ret = unsafe { orig(out, fut, cx) };

   if panic::catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: `orig` just initialized `out` with `Poll<Result<Response,
      // HttpError>>`.
      let tag = unsafe { read_u64_le(out, OUT_TAG_OFF) };
      match tag {
         POLL_PENDING_TAG => {
            if let Some(meta) = poll1_meta {
               state::insert_in_flight(fut_addr, meta);
            }
         },
         POLL_ERR_TAG => {
            // Never inspect `HttpError` bodies; only clean up tracking state.
            if !was_poll1 && state::IN_FLIGHT_COUNT.load(Ordering::Acquire) > 0 {
               let _ = state::remove_in_flight(fut_addr);
            }
         },
         _ => {
            let meta = poll1_meta.or_else(|| {
               (!was_poll1 && state::IN_FLIGHT_COUNT.load(Ordering::Acquire) > 0)
                  .then(|| state::remove_in_flight(fut_addr))
                  .flatten()
            });
            if let Some(meta) = meta {
               // Re-verify subscription AND blacklist before reading a single
               // byte of `status`, `body_ptr`, or `body_len`.
               if (state::SUBSCRIBED_CLASSES.load(Ordering::Acquire) & meta.class.bit()) != 0
                  && !filter::is_blacklisted_path(&meta.sanitized_path)
               {
                  // SAFETY: `tag` indicates `Poll::Ready(Ok(Response))` and
                  // `out` remains live until we return.
                  unsafe { observe_response_readonly(out, meta) };
               }
            }
         },
      }
   }))
   .is_err()
   {
      state::record_panic();
   }

   ret
}

/// `RequestFuture::drop` detour clearing cancelled pending entries from
/// `IN_FLIGHT` before forwarding to Discord's drop glue.
///
/// # Safety
/// Must only be invoked via `InlineHook::attach_into` (or matching unit test
/// trampoline) with a valid `fut` pointer.
pub(super) unsafe extern "C-unwind" fn detour_request_future_drop(fut: *mut u8) {
   if !fut.is_null()
      && state::IN_FLIGHT_COUNT.load(Ordering::Acquire) > 0
      && panic::catch_unwind(AssertUnwindSafe(|| {
         let _ = state::remove_in_flight(fut as usize);
      }))
      .is_err()
   {
      state::record_panic();
   }
   let tramp = ORIG_REQUEST_FUTURE_DROP.load(Ordering::Acquire);
   if tramp == 0 {
      return;
   }
   // SAFETY: `ORIG_REQUEST_FUTURE_DROP` was published before patching via
   // `attach_into`.
   let orig: RequestFutureDropFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding unchanged `fut` pointer to Discord's drop glue.
   unsafe { orig(fut) };
}

/// Attaches `request_future_poll` (`attach_sret_into`) and
/// `request_future_drop` (`attach_into`). Returns `Ok(true)` when both hooks
/// are live, or `Ok(false)` when `poll` is live and `drop` hit
/// `HookError::UnsupportedInstruction` (falling back safely to Poll #1 ABA
/// cleanup + TTL).
pub(super) fn attach_hooks(
   poll_addr: usize,
   drop_addr: usize,
   state_off: usize,
) -> Result<bool, HookError> {
   STATE_OFF.store(state_off, Ordering::Release);
   if ORIG_REQUEST_FUTURE_POLL.load(Ordering::Acquire) == 0 {
      // SAFETY: `poll_addr` was validated by
      // `RestActionSigs::has_rest_intercept()` at bootstrap; `attach_sret_into`
      // publishes the trampoline before patching.
      let h = unsafe {
         InlineHook::attach_sret_into(
            poll_addr,
            detour_request_future_poll as *const () as usize,
            &ORIG_REQUEST_FUTURE_POLL,
         )
      }?;
      let _ = h.leak();
   }
   if ORIG_REQUEST_FUTURE_DROP.load(Ordering::Acquire) == 0 {
      // SAFETY: `drop_addr` was validated by
      // `RestActionSigs::has_rest_intercept()` at bootstrap; `attach_into`
      // publishes the trampoline before patching.
      match unsafe {
         InlineHook::attach_into(
            drop_addr,
            detour_request_future_drop as *const () as usize,
            &ORIG_REQUEST_FUTURE_DROP,
         )
      } {
         Ok(h) => {
            let _ = h.leak();
            return Ok(true);
         },
         Err(HookError::UnsupportedInstruction { .. }) => {
            log::warn!(
               "rest_intercept: request_future_drop unsupported instruction; relying on Poll #1 ABA cleanup + TTL"
            );
            return Ok(false);
         },
         Err(e) => return Err(e),
      }
   }
   Ok(true)
}

pub(super) fn is_poll_attached() -> bool {
   ORIG_REQUEST_FUTURE_POLL.load(Ordering::Acquire) != 0
}

#[cfg(test)]
pub(super) fn set_test_trampolines(poll_fn: usize, drop_fn: usize, state_off: usize) {
   ORIG_REQUEST_FUTURE_POLL.store(poll_fn, Ordering::Release);
   ORIG_REQUEST_FUTURE_DROP.store(drop_fn, Ordering::Release);
   STATE_OFF.store(state_off, Ordering::Release);
}
