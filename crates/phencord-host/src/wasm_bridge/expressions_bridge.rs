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
         Ordering,
      },
   },
};

use phencord_sdk::types::HostError;
use serde::Deserialize;
#[cfg(not(test))] use serde_json::json;

use super::registry;
#[cfg(not(test))]
use crate::actions::{
   self,
   send_expression_request,
};
use crate::actions::{
   ExpressionError,
   ExpressionRequest,
   create_guild_emoji,
   delete_guild_emoji,
   delete_guild_sticker,
   list_guild_emojis,
   list_guild_stickers,
   rename_guild_emoji,
   rename_guild_sticker,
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
const MAX_CMD_JSON_BYTES: usize = 32 * 1024;
const MAX_RAW_EMOJI_BYTES: usize = (512 * 1024 / 4) * 3;
#[cfg(not(test))]
const MAX_STATE_LIST_ITEMS: usize = 250;
const ALLOWED_EMOJI_EXTS: &[&str] = &["png", "gif", "webp", "jpg", "jpeg"];
const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum ExpressionCommand {
   ListGuildEmojis {
      guild_id: String,
   },
   CreateGuildEmoji {
      guild_id:       String,
      name:           String,
      #[serde(default)]
      image_data_uri: Option<String>,
      #[serde(default)]
      image_url:      Option<String>,
   },
   RenameGuildEmoji {
      guild_id: String,
      emoji_id: String,
      name:     String,
   },
   DeleteGuildEmoji {
      guild_id:      String,
      emoji_id:      String,
      gesture_token: u64,
   },
   ListGuildStickers {
      guild_id: String,
   },
   RenameGuildSticker {
      guild_id:   String,
      sticker_id: String,
      name:       String,
      tags:       String,
   },
   DeleteGuildSticker {
      guild_id:      String,
      sticker_id:    String,
      gesture_token: u64,
   },
}

/// Validated expression REST operation queued while `BRIDGE` may be held and
/// executed strictly after `BRIDGE` is released.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PreparedExpressionOp {
   Request {
      op_name: &'static str,
      req:     ExpressionRequest,
   },
   CloneEmojiFromUrl {
      guild_id:  String,
      name:      String,
      image_url: String,
   },
}

static PENDING_OPS: Mutex<VecDeque<PreparedExpressionOp>> = Mutex::new(VecDeque::new());
static OPS_DIRTY: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
static TEST_DISPATCHED_OPS: Mutex<Vec<PreparedExpressionOp>> = Mutex::new(Vec::new());

fn map_expr_err(err: ExpressionError) -> HostError {
   match err {
      ExpressionError::ImageTooLarge => HostError::LimitExceeded,
      ExpressionError::DisallowedPath => HostError::PermissionDenied,
      ExpressionError::InvalidSnowflake
      | ExpressionError::InvalidEmojiName
      | ExpressionError::InvalidImageDataUri
      | ExpressionError::InvalidStickerName
      | ExpressionError::InvalidStickerTags => HostError::InvalidArgument,
   }
}

/// Validates that `url` is a strict Discord CDN emoji URL (`https://`, exact
/// `cdn.discordapp.com` / `media.discordapp.net` host, `/emojis/<id>.<ext>`).
pub(super) fn is_valid_emoji_cdn_url(url: &str) -> bool {
   if !crate::wasm_v2_io::is_valid_attachment_url(url) || url.contains('#') {
      return false;
   }
   let Some(rest) = url.strip_prefix("https://") else {
      return false;
   };
   let Some((_, path_and_query)) = rest.split_once('/') else {
      return false;
   };
   let path = path_and_query.split('?').next().unwrap_or(path_and_query);
   if path.contains("..") {
      return false;
   }
   let Some(file) = path.strip_prefix("emojis/") else {
      return false;
   };
   if file.contains('/') {
      return false;
   }
   let Some((id_str, ext)) = file.rsplit_once('.') else {
      return false;
   };
   let ext_lower = ext.to_ascii_lowercase();
   if !ALLOWED_EMOJI_EXTS.contains(&ext_lower.as_str()) {
      return false;
   }
   phencord_wasm_host::security_v2_ops::is_valid_snowflake(id_str)
}

/// Detects raster image MIME type strictly from file magic bytes (never
/// trusting remote `Content-Type` headers).
pub(super) fn sniff_emoji_mime(bytes: &[u8]) -> Option<&'static str> {
   if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
      Some("image/png")
   } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
      Some("image/jpeg")
   } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
      Some("image/gif")
   } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
      Some("image/webp")
   } else {
      None
   }
}

/// Standard RFC 4648 base64 encoder with `=` padding.
pub(super) fn encode_base64(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b0 = chunk[0];
      let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
      let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };
      out.push(B64_TABLE[(b0 >> 2) as usize] as char);
      out.push(B64_TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
      if chunk.len() > 1 {
         out.push(B64_TABLE[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char);
      } else {
         out.push('=');
      }
      if chunk.len() > 2 {
         out.push(B64_TABLE[(b2 & 0x3F) as usize] as char);
      } else {
         out.push('=');
      }
   }
   out
}

/// Encodes validated raster image bytes into a bounded
/// `data:image/...;base64,...` URI suitable for [`create_guild_emoji`].
pub(super) fn encode_emoji_data_uri(bytes: &[u8]) -> Result<String, ExpressionError> {
   if bytes.len() > MAX_RAW_EMOJI_BYTES {
      return Err(ExpressionError::ImageTooLarge);
   }
   let mime = sniff_emoji_mime(bytes).ok_or(ExpressionError::InvalidImageDataUri)?;
   let encoded = encode_base64(bytes);
   Ok(format!("data:{mime};base64,{encoded}"))
}

fn prepare_command(
   cmd: ExpressionCommand,
) -> Result<(PreparedExpressionOp, Option<u64>), HostError> {
   match cmd {
      ExpressionCommand::ListGuildEmojis { guild_id } => {
         let req = list_guild_emojis(&guild_id).map_err(map_expr_err)?;
         Ok((
            PreparedExpressionOp::Request {
               op_name: "list_guild_emojis",
               req,
            },
            None,
         ))
      },
      ExpressionCommand::CreateGuildEmoji {
         guild_id,
         name,
         image_data_uri,
         image_url,
      } => {
         match (image_data_uri, image_url) {
            (Some(data_uri), None) => {
               let req = create_guild_emoji(&guild_id, &name, &data_uri).map_err(map_expr_err)?;
               Ok((
                  PreparedExpressionOp::Request {
                     op_name: "create_guild_emoji",
                     req,
                  },
                  None,
               ))
            },
            (None, Some(url)) => {
               if !is_valid_emoji_cdn_url(&url) {
                  return Err(HostError::InvalidArgument);
               }
               // Reuse `create_guild_emoji` to validate `guild_id`, `name`,
               // and route blacklist identically before enqueuing the CDN
               // fetch.
               let _ = create_guild_emoji(&guild_id, &name, "data:image/png;base64,AA==")
                  .map_err(map_expr_err)?;
               Ok((
                  PreparedExpressionOp::CloneEmojiFromUrl {
                     guild_id,
                     name,
                     image_url: url,
                  },
                  None,
               ))
            },
            _ => Err(HostError::InvalidArgument),
         }
      },
      ExpressionCommand::RenameGuildEmoji {
         guild_id,
         emoji_id,
         name,
      } => {
         let req = rename_guild_emoji(&guild_id, &emoji_id, &name).map_err(map_expr_err)?;
         Ok((
            PreparedExpressionOp::Request {
               op_name: "rename_guild_emoji",
               req,
            },
            None,
         ))
      },
      ExpressionCommand::DeleteGuildEmoji {
         guild_id,
         emoji_id,
         gesture_token,
      } => {
         if gesture_token == 0 {
            return Err(HostError::PermissionDenied);
         }
         let req = delete_guild_emoji(&guild_id, &emoji_id).map_err(map_expr_err)?;
         Ok((
            PreparedExpressionOp::Request {
               op_name: "delete_guild_emoji",
               req,
            },
            Some(gesture_token),
         ))
      },
      ExpressionCommand::ListGuildStickers { guild_id } => {
         let req = list_guild_stickers(&guild_id).map_err(map_expr_err)?;
         Ok((
            PreparedExpressionOp::Request {
               op_name: "list_guild_stickers",
               req,
            },
            None,
         ))
      },
      ExpressionCommand::RenameGuildSticker {
         guild_id,
         sticker_id,
         name,
         tags,
      } => {
         let req =
            rename_guild_sticker(&guild_id, &sticker_id, &name, &tags).map_err(map_expr_err)?;
         Ok((
            PreparedExpressionOp::Request {
               op_name: "rename_guild_sticker",
               req,
            },
            None,
         ))
      },
      ExpressionCommand::DeleteGuildSticker {
         guild_id,
         sticker_id,
         gesture_token,
      } => {
         if gesture_token == 0 {
            return Err(HostError::PermissionDenied);
         }
         let req = delete_guild_sticker(&guild_id, &sticker_id).map_err(map_expr_err)?;
         Ok((
            PreparedExpressionOp::Request {
               op_name: "delete_guild_sticker",
               req,
            },
            Some(gesture_token),
         ))
      },
   }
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

   if let Some(token) = required_gesture {
      if !crate::native_input::keybinds::consume_gesture_token(plugin_id, token) {
         return Err(HostError::PermissionDenied);
      }
   }

   {
      let mut queue = PENDING_OPS.lock().unwrap_or_else(PoisonError::into_inner);
      if queue.len() >= MAX_PENDING_OPS {
         return Err(HostError::LimitExceeded);
      }
      queue.push_back(op);
   }
   OPS_DIRTY.store(true, Ordering::Release);
   Ok(())
}

/// Drops any pending un-flushed ops owned by `plugin_id`.
pub(super) fn revoke_plugin(plugin_id: &str) {
   if plugin_id != EXPRESSION_MANAGER_ID {
      return;
   }
   PENDING_OPS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   OPS_DIRTY.store(false, Ordering::Release);
}

/// Executes queued `expressionManager` REST operations.
/// Callers must NOT hold `BRIDGE`.
pub(super) fn flush_deferred_ops() {
   if !OPS_DIRTY.swap(false, Ordering::AcqRel) {
      return;
   }
   let batch: Vec<PreparedExpressionOp> = PENDING_OPS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .drain(..)
      .collect();
   if batch.is_empty() {
      return;
   }

   #[cfg(test)]
   {
      TEST_DISPATCHED_OPS
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .extend(batch);
   }
   #[cfg(not(test))]
   for op in batch {
      dispatch_live_op(op);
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
fn summarize_expression_list(op_name: &str, body: &[u8]) -> serde_json::Value {
   let Ok(serde_json::Value::Array(items)) = serde_json::from_slice::<serde_json::Value>(body)
   else {
      return json!({ "op": op_name, "ok": true, "items": [] });
   };
   let compact: Vec<serde_json::Value> = items
      .into_iter()
      .take(MAX_STATE_LIST_ITEMS)
      .filter_map(|v| {
         let obj = v.as_object()?;
         let id = obj.get("id")?.as_str()?;
         let name = obj.get("name").and_then(|n| n.as_str()).unwrap_or("");
         if op_name == "list_guild_emojis" {
            let animated = obj
               .get("animated")
               .and_then(|b| b.as_bool())
               .unwrap_or(false);
            Some(json!({ "id": id, "name": name, "animated": animated }))
         } else {
            let tags = obj.get("tags").and_then(|t| t.as_str()).unwrap_or("");
            let format_type = obj.get("format_type").and_then(|f| f.as_u64()).unwrap_or(1);
            Some(json!({ "id": id, "name": name, "tags": tags, "format_type": format_type }))
         }
      })
      .collect();
   json!({ "op": op_name, "ok": true, "items": compact })
}

#[cfg(not(test))]
fn on_expression_response(op_name: &'static str, res: Result<RestResponse, RestError>) {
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

#[cfg(not(test))]
fn dispatch_live_op(op: PreparedExpressionOp) {
   match op {
      PreparedExpressionOp::Request { op_name, req } => {
         match send_expression_request(req, move |res| on_expression_response(op_name, res)) {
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
         let queued = actions::fetch_attachment(&image_url, move |fetch_res| {
            if !registry::is_plugin_active(EXPRESSION_MANAGER_ID) {
               return;
            }
            let Ok((_fname, bytes)) = fetch_res else {
               record_state_json(
                  json!({ "op": "create_guild_emoji", "ok": false, "error": "fetch_failed" }),
               );
               let _ = actions::toast("Failed to download emoji image", ToastKind::Error);
               return;
            };
            let data_uri = match encode_emoji_data_uri(&bytes) {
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
            match send_expression_request(req, move |res| {
               on_expression_response("create_guild_emoji", res);
            }) {
               Ok(true) => {},
               Ok(false) | Err(_) => {
                  record_state_json(
                     json!({ "op": "create_guild_emoji", "ok": false, "error": "unavailable" }),
                  );
                  let _ = actions::toast("Failed to clone emoji", ToastKind::Error);
               },
            }
         });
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
pub(super) fn reset_for_tests() {
   PENDING_OPS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
   OPS_DIRTY.store(false, Ordering::Release);
   TEST_DISPATCHED_OPS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
}
