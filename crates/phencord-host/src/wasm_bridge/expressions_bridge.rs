//! Owner-gated WASM bridge routing `expressionManager` guild emoji/sticker
//! commands to [`crate::actions::expressions`] strictly outside `BRIDGE` locks.

#![forbid(unsafe_code)]

use std::{
   collections::VecDeque,
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_sdk::types::HostError;
#[cfg(not(test))] use serde_json::json;

#[cfg(not(test))]
use super::expressions_bridge_codec::{
   MAX_RAW_EMOJI_BYTES,
   encode_emoji_data_uri,
   summarize_expression_list,
};
#[cfg(test)]
pub(super) use super::expressions_bridge_codec::{
   encode_base64,
   encode_emoji_data_uri,
   is_valid_emoji_cdn_url,
   sniff_emoji_mime,
   summarize_expression_list,
};
use super::{
   expressions_bridge_codec::{
      ExpressionCommand,
      PreparedExpressionOp,
      prepare_command,
   },
   registry,
};
use crate::actions;
#[cfg(not(test))]
use crate::actions::{
   create_guild_emoji,
   send_expression_request,
};
#[cfg(not(test))]
use crate::plugins::api::actions::{
   RestError,
   RestResponse,
   ToastKind,
};

pub(super) const EXPRESSION_MANAGER_ID: &str = "expressionManager";
pub(super) const EXPRESSION_CMD_PANEL_ID: &str = "expression-manager-cmd";
#[cfg(not(test))]
pub(super) const EXPRESSION_STATE_PANEL_ID: &str = "expression-manager-state";

const MAX_PENDING_OPS: usize = 16;
const MAX_IN_FLIGHT_EXPR_OPS: usize = 4;
const EXPR_RATE_MAX_OPS: usize = 4;
const EXPR_RATE_WINDOW: Duration = Duration::from_secs(10);
const MAX_CMD_JSON_BYTES: usize = 32 * 1024;

struct ExprOpPermit;

impl ExprOpPermit {
   fn try_acquire() -> Option<Self> {
      let mut cur = IN_FLIGHT_EXPR_OPS.load(Ordering::Acquire);
      loop {
         if cur >= MAX_IN_FLIGHT_EXPR_OPS {
            return None;
         }
         match IN_FLIGHT_EXPR_OPS.compare_exchange_weak(
            cur,
            cur + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
         ) {
            Ok(_) => return Some(Self),
            Err(next) => cur = next,
         }
      }
   }
}

impl Drop for ExprOpPermit {
   fn drop(&mut self) {
      IN_FLIGHT_EXPR_OPS.fetch_sub(1, Ordering::AcqRel);
   }
}

struct QueuedExprOp {
   op:      PreparedExpressionOp,
   gen:     u64,
   _permit: ExprOpPermit,
}

static PENDING_OPS: Mutex<VecDeque<QueuedExprOp>> = Mutex::new(VecDeque::new());
static RATE_WINDOW: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());
static IN_FLIGHT_EXPR_OPS: AtomicUsize = AtomicUsize::new(0);
static REVOCATION_GEN: AtomicU64 = AtomicU64::new(0);
static OPS_DIRTY: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
static TEST_DISPATCHED_OPS: Mutex<Vec<PreparedExpressionOp>> = Mutex::new(Vec::new());

fn prune_rate_window(win: &mut VecDeque<Instant>, now: Instant) {
   while win
      .front()
      .is_some_and(|&ts| now.saturating_duration_since(ts) >= EXPR_RATE_WINDOW)
   {
      win.pop_front();
   }
}

fn rate_has_room(now: Instant) -> bool {
   let mut win = RATE_WINDOW.lock().unwrap_or_else(PoisonError::into_inner);
   prune_rate_window(&mut win, now);
   win.len() < EXPR_RATE_MAX_OPS
}

fn rate_try_record(now: Instant) -> bool {
   let mut win = RATE_WINDOW.lock().unwrap_or_else(PoisonError::into_inner);
   prune_rate_window(&mut win, now);
   if win.len() >= EXPR_RATE_MAX_OPS {
      return false;
   }
   win.push_back(now);
   true
}

#[cfg(not(test))]
fn is_live_gen(gen: u64) -> bool {
   gen == REVOCATION_GEN.load(Ordering::Acquire)
      && registry::is_plugin_active(EXPRESSION_MANAGER_ID)
}

/// Validates and enqueues an owner-gated `expressionManager` command.
/// Never executes `actions::expressions` while `BRIDGE` may be held.
pub(super) fn enqueue_command(plugin_id: &str, json: &str) -> Result<(), HostError> {
   if plugin_id != EXPRESSION_MANAGER_ID {
      return Err(HostError::PermissionDenied);
   }
   if !registry::plugin_has_discord_rest_write_grant(plugin_id) {
      return Err(HostError::PermissionDenied);
   }
   if json.len() > MAX_CMD_JSON_BYTES {
      return Err(HostError::LimitExceeded);
   }
   let cmd: ExpressionCommand =
      serde_json::from_str(json).map_err(|_| HostError::InvalidArgument)?;
   let (op, required_gesture) = prepare_command(cmd)?;

   {
      let queue = PENDING_OPS.lock().unwrap_or_else(PoisonError::into_inner);
      if queue.len() >= MAX_PENDING_OPS {
         return Err(HostError::LimitExceeded);
      }
   }

   let now = Instant::now();
   let permit = ExprOpPermit::try_acquire().ok_or(HostError::LimitExceeded)?;
   if !rate_has_room(now) {
      return Err(HostError::LimitExceeded);
   }

   if let Some(token) = required_gesture {
      if !crate::native_input::keybinds::consume_gesture_token(plugin_id, token) {
         return Err(HostError::PermissionDenied);
      }
   }

   if !rate_try_record(now) {
      return Err(HostError::LimitExceeded);
   }
   let gen = REVOCATION_GEN.load(Ordering::Acquire);
   {
      let mut queue = PENDING_OPS.lock().unwrap_or_else(PoisonError::into_inner);
      if queue.len() >= MAX_PENDING_OPS {
         return Err(HostError::LimitExceeded);
      }
      queue.push_back(QueuedExprOp {
         op,
         gen,
         _permit: permit,
      });
   }
   OPS_DIRTY.store(true, Ordering::Release);
   Ok(())
}

/// Drops any pending un-flushed ops owned by `plugin_id` and invalidates
/// callbacks from earlier generations.
pub(super) fn revoke_plugin(plugin_id: &str) {
   if plugin_id != EXPRESSION_MANAGER_ID {
      return;
   }
   REVOCATION_GEN.fetch_add(1, Ordering::AcqRel);
   PENDING_OPS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   OPS_DIRTY.store(false, Ordering::Release);
   actions::drop_plugin_jobs(EXPRESSION_MANAGER_ID);
}

/// Executes queued `expressionManager` REST operations.
/// Callers must NOT hold `BRIDGE`.
pub(super) fn flush_deferred_ops() {
   if !OPS_DIRTY.swap(false, Ordering::AcqRel) {
      return;
   }
   let batch: Vec<QueuedExprOp> = PENDING_OPS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .drain(..)
      .collect();
   if batch.is_empty() {
      return;
   }

   let cur_gen = REVOCATION_GEN.load(Ordering::Acquire);
   #[cfg(test)]
   {
      TEST_DISPATCHED_OPS
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .extend(batch.into_iter().filter(|q| q.gen == cur_gen).map(|q| q.op));
   }
   #[cfg(not(test))]
   for q in batch {
      if q.gen == cur_gen {
         dispatch_live_op(q);
      }
   }
}

#[cfg(not(test))]
fn record_state_json(payload: serde_json::Value) {
   if let Ok(json_str) = serde_json::to_string(&payload) {
      if json_str.len() <= phencord_wasm_host::security_v2::MAX_PANEL_SNAPSHOT_BYTES {
         let _ = super::v2_policy_state::publish_panel_snapshot(
            EXPRESSION_MANAGER_ID,
            EXPRESSION_STATE_PANEL_ID,
            &json_str,
         );
      }
   }
}

#[cfg(not(test))]
fn on_expression_response(gen: u64, op_name: &'static str, res: Result<RestResponse, RestError>) {
   if !is_live_gen(gen) {
      return;
   }
   match res {
      Ok(resp) if (200..300).contains(&resp.status) => {
         let summary = if op_name == "list_guild_emojis" || op_name == "list_guild_stickers" {
            summarize_expression_list(op_name, &resp.body)
         } else {
            json!({ "op": op_name, "ok": true, "status": resp.status })
         };
         record_state_json(summary);
         let _ = actions::toast(
            &format!("Expression action succeeded ({op_name})"),
            ToastKind::Success,
         );
      },
      Ok(resp) => {
         record_state_json(json!({ "op": op_name, "ok": false, "status": resp.status }));
         let _ = actions::toast(
            &format!("Expression action failed: HTTP {}", resp.status),
            ToastKind::Error,
         );
      },
      Err(_) => {
         record_state_json(json!({ "op": op_name, "ok": false, "error": "request_failed" }));
         let _ = actions::toast("Expression action failed", ToastKind::Error);
      },
   }
}

/// Sends a scoped expression request only if `gen` is still live, and purges
/// queued plugin jobs if revocation raced with a successful enqueue.
pub(super) fn send_if_live<E>(
   gen: u64,
   is_live: impl Fn(u64) -> bool,
   send: impl FnOnce() -> Result<bool, E>,
   drop_jobs: impl FnOnce(),
) -> Option<Result<bool, E>> {
   if !is_live(gen) {
      return None;
   }
   let res = send();
   if matches!(res, Ok(true)) && !is_live(gen) {
      drop_jobs();
   }
   Some(res)
}

#[cfg(not(test))]
fn dispatch_live_op(queued: QueuedExprOp) {
   let QueuedExprOp { op, gen, _permit } = queued;
   if !is_live_gen(gen) {
      return;
   }
   match op {
      PreparedExpressionOp::Request { op_name, req } => {
         let Some(res) = send_if_live(
            gen,
            is_live_gen,
            || {
               actions::with_plugin_scope(EXPRESSION_MANAGER_ID, || {
                  send_expression_request(req, move |res| {
                     let _held = _permit;
                     on_expression_response(gen, op_name, res);
                  })
               })
            },
            || actions::drop_plugin_jobs(EXPRESSION_MANAGER_ID),
         ) else {
            return;
         };
         match res {
            Ok(true) => {},
            Ok(false) | Err(_) => {
               record_state_json(json!({ "op": op_name, "ok": false, "error": "unavailable" }));
               let _ = actions::toast("Expression action unavailable", ToastKind::Error);
            },
         }
      },
      PreparedExpressionOp::CloneEmojiFromUrl {
         guild_id,
         name,
         image_url,
      } => {
         let queued = crate::wasm_v2_io::fetch_bounded_cdn_bytes(
            EXPRESSION_MANAGER_ID,
            &image_url,
            MAX_RAW_EMOJI_BYTES,
            move |fetch_res| {
               if !is_live_gen(gen) {
                  return;
               }
               let Ok(payload) = fetch_res else {
                  record_state_json(
                     json!({ "op": "create_guild_emoji", "ok": false, "error": "fetch_failed" }),
                  );
                  let _ = actions::toast("Failed to download emoji image", ToastKind::Error);
                  return;
               };
               let data_uri = match encode_emoji_data_uri(&payload.bytes) {
                  Ok(uri) => uri,
                  Err(_) => {
                     record_state_json(
                        json!({ "op": "create_guild_emoji", "ok": false, "error": "invalid_image" }),
                     );
                     let _ = actions::toast(
                        "Emoji image rejected (invalid or too large)",
                        ToastKind::Error,
                     );
                     return;
                  },
               };
               let Ok(req) = create_guild_emoji(&guild_id, &name, &data_uri) else {
                  record_state_json(
                     json!({ "op": "create_guild_emoji", "ok": false, "error": "invalid_request" }),
                  );
                  return;
               };
               let Some(res) = send_if_live(
                  gen,
                  is_live_gen,
                  || {
                     actions::with_plugin_scope(EXPRESSION_MANAGER_ID, || {
                        send_expression_request(req, move |res| {
                           let _held = _permit;
                           on_expression_response(gen, "create_guild_emoji", res);
                        })
                     })
                  },
                  || actions::drop_plugin_jobs(EXPRESSION_MANAGER_ID),
               ) else {
                  return;
               };
               match res {
                  Ok(true) => {},
                  Ok(false) | Err(_) => {
                     record_state_json(
                        json!({ "op": "create_guild_emoji", "ok": false, "error": "unavailable" }),
                     );
                     let _ = actions::toast("Failed to clone emoji", ToastKind::Error);
                  },
               }
            },
         );
         if !queued {
            record_state_json(
               json!({ "op": "create_guild_emoji", "ok": false, "error": "fetch_unavailable" }),
            );
            let _ = actions::toast("Emoji clone unavailable on this build", ToastKind::Error);
         }
      },
   }
}

#[cfg(test)]
pub(super) fn take_dispatched_ops_for_tests() -> Vec<PreparedExpressionOp> {
   std::mem::take(
      &mut *TEST_DISPATCHED_OPS
         .lock()
         .unwrap_or_else(PoisonError::into_inner),
   )
}

#[cfg(test)]
pub(super) fn clear_rate_window_for_tests() {
   RATE_WINDOW
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
}

#[cfg(test)]
pub(super) fn in_flight_count_for_tests() -> usize {
   IN_FLIGHT_EXPR_OPS.load(Ordering::Acquire)
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   REVOCATION_GEN.fetch_add(1, Ordering::AcqRel);
   PENDING_OPS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   RATE_WINDOW
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   OPS_DIRTY.store(false, Ordering::Release);
   TEST_DISPATCHED_OPS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
}
