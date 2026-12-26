//! Owner-gated pure-safe Wave 4 host bridges called strictly outside `BRIDGE`
//! locks (`betterUploadButton` and `messageClickActions`).

#![forbid(unsafe_code)]

use std::sync::{
   Mutex,
   PoisonError,
};

use phencord_sdk::{
   types::HostError,
   types_v2_ui::{
      DispatchPhase,
      MouseButton,
      UiMouseEvent,
      UiMouseVerdict,
   },
};
use phencord_wasm_host::security_v2_ops::is_valid_snowflake;
use serde::Deserialize;

use super::{
   registry::{
      plugin_has_message_actions_grant,
      plugin_has_ui_mouse_grant,
   },
   v2_backend_wave3,
};

pub(super) const BETTER_UPLOAD_BUTTON_ID: &str = "betterUploadButton";
pub(super) const ANCHOR_COMPOSER_ATTACH: &str = "composer-attach";
pub(super) const ACTION_UPLOAD_LEFT: &str = "better-upload-button-upload";

pub(super) const MESSAGE_CLICK_ACTIONS_ID: &str = "messageClickActions";
pub(super) const CHAT_OP_PANEL_ID: &str = "message-click-chat-op";
const MAX_CHAT_OP_JSON_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingChatOp {
   Edit {
      channel_id: u64,
      message_id: u64,
   },
   Reply {
      channel_id: u64,
      message_id: u64,
      author_id:  Option<u64>,
      mention:    bool,
   },
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum WireChatOp {
   Edit {
      channel_id: String,
      message_id: String,
   },
   Reply {
      channel_id: String,
      message_id: String,
      #[serde(default)]
      author_id:  Option<String>,
      #[serde(default = "default_true")]
      mention:    bool,
   },
}

const fn default_true() -> bool {
   true
}

static PENDING_CHAT_OP: Mutex<Option<PendingChatOp>> = Mutex::new(None);
#[cfg(test)]
static TEST_FALLBACK_MENTIONS: Mutex<Option<Vec<(u64, u64)>>> = Mutex::new(None);

fn parse_nonzero_snowflake(raw: &str) -> Result<u64, HostError> {
   if !is_valid_snowflake(raw) {
      return Err(HostError::InvalidArgument);
   }
   raw.parse::<u64>()
      .ok()
      .filter(|&id| id != 0)
      .ok_or(HostError::InvalidArgument)
}

/// Invokes `actions::upload_file::trigger_upload_file()` when
/// `betterUploadButton` handles a capture left-click on `"composer-attach"` and
/// requests propagation stop. Must be called strictly outside `BRIDGE` locks.
///
/// Returns `Some(triggered)` when the owner-gated upload path ran (letting
/// propagation continue if native upload dispatch is unavailable so the click
/// is never silently swallowed), or `None` for all other plugins/events.
pub(super) fn after_ui_mouse_action(
   plugin_id: &str,
   ev: &UiMouseEvent,
   verdict: UiMouseVerdict,
) -> Option<bool> {
   if plugin_id != BETTER_UPLOAD_BUTTON_ID
      || !plugin_has_ui_mouse_grant(plugin_id)
      || !verdict.stop_propagation
      || ev.action_id != ACTION_UPLOAD_LEFT
      || ev.button != MouseButton::Left
      || ev.phase != DispatchPhase::Capture
      || ev.target_id.as_deref() != Some(ANCHOR_COMPOSER_ATTACH)
   {
      return None;
   }
   Some(crate::actions::with_plugin_scope(
      BETTER_UPLOAD_BUTTON_ID,
      crate::actions::upload_file::trigger_upload_file,
   ))
}

/// Intercepts click-scoped `ChatPaneOps` edit/reply requests sent by
/// `messageClickActions` over `publish_panel_snapshot` without modifying
/// `wit/`. Validates owner, `GrantV2::MessageActions`, active click scope,
/// payload bounds, and snowflakes; queues the op to flush strictly outside
/// `BRIDGE` locks.
pub(super) fn intercept_chat_op(
   plugin_id: &str,
   panel_id: &str,
   snapshot_json: &str,
) -> Option<Result<(), HostError>> {
   if panel_id != CHAT_OP_PANEL_ID {
      return None;
   }
   if plugin_id != MESSAGE_CLICK_ACTIONS_ID || !plugin_has_message_actions_grant(plugin_id) {
      return Some(Err(HostError::PermissionDenied));
   }
   // The plugin has a way of its own where Discord cannot be asked.
   if !crate::actions::chat_ops::is_available() {
      return Some(Err(HostError::Unavailable));
   }
   if !v2_backend_wave3::in_mouse_action_scope() {
      return Some(Err(HostError::PermissionDenied));
   }
   if snapshot_json.len() > MAX_CHAT_OP_JSON_BYTES {
      return Some(Err(HostError::LimitExceeded));
   }
   let parsed: WireChatOp = match serde_json::from_str(snapshot_json) {
      Ok(v) => v,
      Err(_) => return Some(Err(HostError::InvalidArgument)),
   };
   let op = match parsed {
      WireChatOp::Edit {
         channel_id,
         message_id,
      } => {
         let (Ok(ch), Ok(mid)) = (
            parse_nonzero_snowflake(&channel_id),
            parse_nonzero_snowflake(&message_id),
         ) else {
            return Some(Err(HostError::InvalidArgument));
         };
         PendingChatOp::Edit {
            channel_id: ch,
            message_id: mid,
         }
      },
      WireChatOp::Reply {
         channel_id,
         message_id,
         author_id,
         mention,
      } => {
         let (Ok(ch), Ok(mid)) = (
            parse_nonzero_snowflake(&channel_id),
            parse_nonzero_snowflake(&message_id),
         ) else {
            return Some(Err(HostError::InvalidArgument));
         };
         let aid = match author_id {
            Some(ref s) => {
               match parse_nonzero_snowflake(s) {
                  Ok(id) => Some(id),
                  Err(err) => return Some(Err(err)),
               }
            },
            None => None,
         };
         PendingChatOp::Reply {
            channel_id: ch,
            message_id: mid,
            author_id: aid,
            mention,
         }
      },
   };
   *PENDING_CHAT_OP
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = Some(op);
   Some(Ok(()))
}

/// Flushes a queued `messageClickActions` edit/reply op strictly outside
/// `BRIDGE` locks. When native `ChatPaneOps::Reply` fails closed and an
/// `author_id` was supplied, falls back gracefully to
/// `actions::composer_mention`.
pub(super) fn flush_deferred_chat_ops() {
   let op = PENDING_CHAT_OP
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .take();
   let Some(op) = op else {
      return;
   };
   crate::actions::with_plugin_scope(MESSAGE_CLICK_ACTIONS_ID, || {
      match op {
         PendingChatOp::Edit {
            channel_id,
            message_id,
         } => {
            let _ = crate::actions::chat_ops::start_edit(channel_id, message_id);
         },
         PendingChatOp::Reply {
            channel_id,
            message_id,
            author_id,
            mention,
         } => {
            if !crate::actions::chat_ops::start_reply(channel_id, message_id, author_id, mention) {
               if let Some(aid) = author_id {
                  #[cfg(test)]
                  {
                     let mut guard = TEST_FALLBACK_MENTIONS
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                     if let Some(log) = guard.as_mut() {
                        log.push((channel_id, aid));
                        return;
                     }
                  }
                  let _ = crate::actions::composer_mention(channel_id, aid);
               }
            }
         },
      }
   });
}

/// Drops any queued chat op and UI-thread action jobs owned by
/// `messageClickActions` or `betterUploadButton` when revoked (e.g. after
/// trapping inside `on_ui_mouse_action`) so deferred side effects never execute
/// for a revoked plugin.
pub(super) fn revoke_plugin(plugin_id: &str) {
   if plugin_id == MESSAGE_CLICK_ACTIONS_ID {
      *PENDING_CHAT_OP
         .lock()
         .unwrap_or_else(PoisonError::into_inner) = None;
      crate::actions::drop_plugin_jobs(MESSAGE_CLICK_ACTIONS_ID);
   } else if plugin_id == BETTER_UPLOAD_BUTTON_ID {
      crate::actions::drop_plugin_jobs(BETTER_UPLOAD_BUTTON_ID);
   }
}

#[cfg(test)]
pub(super) fn enable_fallback_capture_for_tests(enable: bool) {
   *TEST_FALLBACK_MENTIONS
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = enable.then(Vec::new);
}

#[cfg(test)]
pub(super) fn take_fallback_mentions_for_tests() -> Vec<(u64, u64)> {
   TEST_FALLBACK_MENTIONS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .as_mut()
      .map(std::mem::take)
      .unwrap_or_default()
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   *PENDING_CHAT_OP
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = None;
   enable_fallback_capture_for_tests(false);
}
