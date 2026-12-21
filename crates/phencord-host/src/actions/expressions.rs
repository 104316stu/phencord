//! Pure-safe, strictly validated guild emoji and sticker REST request builders
//! for `expressionManager`, wired into [`super::rest`].
//!
//! Covers the Discord Phoenix routes verified in `2.0.101686`:
//! - `GET /guilds/{guild_id}/emojis`
//! - `POST /guilds/{guild_id}/emojis`
//! - `PATCH /guilds/{guild_id}/emojis/{emoji_id}`
//! - `DELETE /guilds/{guild_id}/emojis/{emoji_id}`
//! - `GET /guilds/{guild_id}/stickers`
//! - `PATCH /guilds/{guild_id}/stickers/{sticker_id}`
//! - `DELETE /guilds/{guild_id}/stickers/{sticker_id}`
//!
//! Sticker creation (`POST /guilds/{guild_id}/stickers`) requires
//! `multipart/form-data`, which `actions::rest` does not currently encode.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), allow(dead_code))]

use phencord_wasm_host::security_v2_ops::is_valid_snowflake;
use serde_json::{
   Value,
   json,
};

use super::rest_decode::validate_rest_path;
use crate::plugins::api::actions::{
   Method,
   RestError,
   RestResponse,
};

pub(super) const MIN_EMOJI_NAME_LEN: usize = 2;
pub(super) const MAX_EMOJI_NAME_LEN: usize = 32;
pub(super) const MAX_EMOJI_BASE64_BYTES: usize = 512 * 1024;
pub(super) const MIN_STICKER_NAME_CHARS: usize = 2;
pub(super) const MAX_STICKER_NAME_CHARS: usize = 30;
pub(super) const MAX_STICKER_NAME_BYTES: usize = 120;
pub(super) const MIN_STICKER_TAGS_CHARS: usize = 1;
pub(super) const MAX_STICKER_TAGS_CHARS: usize = 200;
pub(super) const MAX_STICKER_TAGS_BYTES: usize = 800;

const ALLOWED_IMAGE_DATA_URI_PREFIXES: &[&str] = &[
   "data:image/png;base64,",
   "data:image/jpeg;base64,",
   "data:image/gif;base64,",
   "data:image/webp;base64,",
];

/// Validated guild expression REST request ready for
/// [`send_expression_request`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExpressionRequest {
   pub(crate) method: Method,
   pub(crate) path:   String,
   pub(crate) body:   Option<Value>,
}

/// Validation failure returned by the guild expression request builders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExpressionError {
   InvalidSnowflake,
   InvalidEmojiName,
   InvalidImageDataUri,
   ImageTooLarge,
   InvalidStickerName,
   InvalidStickerTags,
   DisallowedPath,
}

fn validate_snowflake(id: &str) -> Result<(), ExpressionError> {
   if is_valid_snowflake(id) {
      Ok(())
   } else {
      Err(ExpressionError::InvalidSnowflake)
   }
}

fn validate_emoji_name(name: &str) -> Result<(), ExpressionError> {
   if !(MIN_EMOJI_NAME_LEN..=MAX_EMOJI_NAME_LEN).contains(&name.len())
      || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
   {
      return Err(ExpressionError::InvalidEmojiName);
   }
   Ok(())
}

fn is_valid_base64(payload: &str) -> bool {
   let bytes = payload.as_bytes();
   if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
      return false;
   }
   let pad_len = if bytes.ends_with(b"==") {
      2
   } else if bytes.ends_with(b"=") {
      1
   } else {
      0
   };
   let data = &bytes[..bytes.len() - pad_len];
   data
      .iter()
      .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
}

fn validate_image_data_uri(uri: &str) -> Result<(), ExpressionError> {
   let Some(payload) = ALLOWED_IMAGE_DATA_URI_PREFIXES
      .iter()
      .find_map(|prefix| uri.strip_prefix(prefix))
   else {
      return Err(ExpressionError::InvalidImageDataUri);
   };
   if payload.len() > MAX_EMOJI_BASE64_BYTES {
      return Err(ExpressionError::ImageTooLarge);
   }
   if !is_valid_base64(payload) {
      return Err(ExpressionError::InvalidImageDataUri);
   }
   Ok(())
}

fn has_ctrl_or_bidi(s: &str) -> bool {
   s.chars().any(|ch| {
      let code = ch as u32;
      code <= 0x1F
         || (0x7F..=0x9F).contains(&code)
         || matches!(code, 0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069)
   })
}

fn validate_bounded_text(
   text: &str,
   min_chars: usize,
   max_chars: usize,
   max_bytes: usize,
   err: ExpressionError,
) -> Result<(), ExpressionError> {
   if text.len() > max_bytes || text.trim().is_empty() || text.trim() != text {
      return Err(err);
   }
   if has_ctrl_or_bidi(text) {
      return Err(err);
   }
   let char_count = text.chars().count();
   if !(min_chars..=max_chars).contains(&char_count) {
      return Err(err);
   }
   Ok(())
}

fn validate_path_allowed(path: &str) -> Result<(), ExpressionError> {
   if validate_rest_path(path) && !crate::rest_intercept::is_blacklisted_path(path) {
      Ok(())
   } else {
      Err(ExpressionError::DisallowedPath)
   }
}

fn finalize_request(
   method: Method,
   path: String,
   body: Option<Value>,
) -> Result<ExpressionRequest, ExpressionError> {
   validate_path_allowed(&path)?;
   Ok(ExpressionRequest { method, path, body })
}

/// Builds `GET /guilds/{guild_id}/emojis`.
pub(crate) fn list_guild_emojis(guild_id: &str) -> Result<ExpressionRequest, ExpressionError> {
   validate_snowflake(guild_id)?;
   finalize_request(Method::Get, format!("/guilds/{guild_id}/emojis"), None)
}

/// Builds `POST /guilds/{guild_id}/emojis` with strict emoji name
/// (`[A-Za-z0-9_]{2,32}`), allowlisted raster image data URI
/// (`data:image/{png,jpeg,gif,webp};base64,...`), and a `512 KiB` base64 cap.
pub(crate) fn create_guild_emoji(
   guild_id: &str,
   name: &str,
   image_data_uri: &str,
) -> Result<ExpressionRequest, ExpressionError> {
   validate_snowflake(guild_id)?;
   validate_emoji_name(name)?;
   validate_image_data_uri(image_data_uri)?;
   let body = json!({
      "name": name,
      "image": image_data_uri,
   });
   finalize_request(
      Method::Post,
      format!("/guilds/{guild_id}/emojis"),
      Some(body),
   )
}

/// Builds `PATCH /guilds/{guild_id}/emojis/{emoji_id}`.
pub(crate) fn rename_guild_emoji(
   guild_id: &str,
   emoji_id: &str,
   name: &str,
) -> Result<ExpressionRequest, ExpressionError> {
   validate_snowflake(guild_id)?;
   validate_snowflake(emoji_id)?;
   validate_emoji_name(name)?;
   let body = json!({ "name": name });
   finalize_request(
      Method::Patch,
      format!("/guilds/{guild_id}/emojis/{emoji_id}"),
      Some(body),
   )
}

/// Builds `DELETE /guilds/{guild_id}/emojis/{emoji_id}`.
pub(crate) fn delete_guild_emoji(
   guild_id: &str,
   emoji_id: &str,
) -> Result<ExpressionRequest, ExpressionError> {
   validate_snowflake(guild_id)?;
   validate_snowflake(emoji_id)?;
   finalize_request(
      Method::Delete,
      format!("/guilds/{guild_id}/emojis/{emoji_id}"),
      None,
   )
}

/// Builds `GET /guilds/{guild_id}/stickers`.
pub(crate) fn list_guild_stickers(guild_id: &str) -> Result<ExpressionRequest, ExpressionError> {
   validate_snowflake(guild_id)?;
   finalize_request(Method::Get, format!("/guilds/{guild_id}/stickers"), None)
}

/// Builds `PATCH /guilds/{guild_id}/stickers/{sticker_id}`.
pub(crate) fn rename_guild_sticker(
   guild_id: &str,
   sticker_id: &str,
   name: &str,
   tags: &str,
) -> Result<ExpressionRequest, ExpressionError> {
   validate_snowflake(guild_id)?;
   validate_snowflake(sticker_id)?;
   validate_bounded_text(
      name,
      MIN_STICKER_NAME_CHARS,
      MAX_STICKER_NAME_CHARS,
      MAX_STICKER_NAME_BYTES,
      ExpressionError::InvalidStickerName,
   )?;
   validate_bounded_text(
      tags,
      MIN_STICKER_TAGS_CHARS,
      MAX_STICKER_TAGS_CHARS,
      MAX_STICKER_TAGS_BYTES,
      ExpressionError::InvalidStickerTags,
   )?;
   let body = json!({
      "name": name,
      "tags": tags,
   });
   finalize_request(
      Method::Patch,
      format!("/guilds/{guild_id}/stickers/{sticker_id}"),
      Some(body),
   )
}

/// Builds `DELETE /guilds/{guild_id}/stickers/{sticker_id}`.
pub(crate) fn delete_guild_sticker(
   guild_id: &str,
   sticker_id: &str,
) -> Result<ExpressionRequest, ExpressionError> {
   validate_snowflake(guild_id)?;
   validate_snowflake(sticker_id)?;
   finalize_request(
      Method::Delete,
      format!("/guilds/{guild_id}/stickers/{sticker_id}"),
      None,
   )
}

/// Re-checks `req.path` hygiene and blacklist, then dispatches `req` through
/// [`super::rest`]. Returns `Ok(true)` iff queued on Discord's UI thread.
pub(crate) fn send_expression_request(
   req: ExpressionRequest,
   cb: impl FnOnce(Result<RestResponse, RestError>) + Send + 'static,
) -> Result<bool, ExpressionError> {
   validate_path_allowed(&req.path)?;
   Ok(super::rest::rest(req.method, &req.path, req.body, cb))
}
