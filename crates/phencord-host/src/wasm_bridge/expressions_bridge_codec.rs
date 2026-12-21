//! Pure `#![forbid(unsafe_code)]` command validation, CDN URL checking,
//! base64/MIME encoding, and bounded state-summary helpers for
//! `expressions_bridge`.

#![forbid(unsafe_code)]

use phencord_sdk::types::HostError;
use serde::Deserialize;
use serde_json::json;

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

pub(super) const MAX_RAW_EMOJI_BYTES: usize = (512 * 1024 / 4) * 3;
const MAX_STATE_LIST_ITEMS: usize = 250;
const MAX_SUMMARY_NAME_BYTES: usize = 64;
const MAX_SUMMARY_TAGS_BYTES: usize = 800;
const ALLOWED_EMOJI_EXTS: &[&str] = &["png", "gif", "webp", "jpg", "jpeg"];
const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ExpressionCommand {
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
   if !crate::wasm_v2_io::is_valid_attachment_url(url)
      || url.contains('#')
      || url.bytes().any(|b| b <= 0x20 || b >= 0x7F)
   {
      return false;
   }
   let Some(rest) = url.strip_prefix("https://") else {
      return false;
   };
   let Some((authority, path_and_query)) = rest.split_once('/') else {
      return false;
   };
   if authority.contains('?') {
      return false;
   }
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

pub(super) fn prepare_command(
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

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
   if s.len() <= max_bytes {
      return s;
   }
   let mut end = max_bytes;
   while end > 0 && !s.is_char_boundary(end) {
      end -= 1;
   }
   &s[..end]
}

pub(super) fn summarize_expression_list(op_name: &str, body: &[u8]) -> serde_json::Value {
   let Ok(serde_json::Value::Array(items)) = serde_json::from_slice::<serde_json::Value>(body)
   else {
      return json!({ "op": op_name, "ok": true, "items": [] });
   };
   let max_bytes = phencord_wasm_host::security_v2::MAX_PANEL_SNAPSHOT_BYTES;
   let mut used_bytes = json!({ "op": op_name, "ok": true, "items": [] })
      .to_string()
      .len();
   let mut compact = Vec::new();
   for v in items.into_iter().take(MAX_STATE_LIST_ITEMS) {
      let Some(obj) = v.as_object() else {
         continue;
      };
      let Some(id) = obj.get("id").and_then(|x| x.as_str()) else {
         continue;
      };
      let raw_name = obj.get("name").and_then(|n| n.as_str()).unwrap_or("");
      let name = truncate_utf8(raw_name, MAX_SUMMARY_NAME_BYTES);
      let entry = if op_name == "list_guild_emojis" {
         let animated = obj
            .get("animated")
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
         json!({ "id": id, "name": name, "animated": animated })
      } else {
         let raw_tags = obj.get("tags").and_then(|t| t.as_str()).unwrap_or("");
         let tags = truncate_utf8(raw_tags, MAX_SUMMARY_TAGS_BYTES);
         let format_type = obj.get("format_type").and_then(|f| f.as_u64()).unwrap_or(1);
         json!({ "id": id, "name": name, "tags": tags, "format_type": format_type })
      };
      let entry_bytes = entry.to_string().len() + usize::from(!compact.is_empty());
      if used_bytes.saturating_add(entry_bytes) > max_bytes {
         break;
      }
      used_bytes += entry_bytes;
      compact.push(entry);
   }
   json!({ "op": op_name, "ok": true, "items": compact })
}
