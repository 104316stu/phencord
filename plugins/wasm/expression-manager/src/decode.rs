//! Expression types, URL validator, and filename helpers for
//! `expressionManager`.

#![forbid(unsafe_code)]

pub use crate::decode_gateway::{
   parse_guild_delete,
   parse_guild_expressions,
   parse_ready_guild_expressions,
};

pub const MAX_EMOJIS_PER_GUILD: usize = 250;
pub const MAX_STICKERS_PER_GUILD: usize = 120;
const MAX_URL_BYTES: usize = 2_048;
pub const MAX_TOAST_BYTES: usize = 256;

const CDN_HOST: &str = "cdn.discordapp.com";
const MEDIA_HOST: &str = "media.discordapp.net";
const EMOJI_EXTS: &[&str] = &["png", "gif", "webp", "jpg", "jpeg"];
const STICKER_EXTS: &[&str] = &["png", "gif", "webp", "json"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpressionKind {
   Emoji,
   Sticker,
}

impl ExpressionKind {
   fn path_segment(self) -> &'static str {
      match self {
         Self::Emoji => "emojis",
         Self::Sticker => "stickers",
      }
   }

   fn filename_prefix(self) -> &'static str {
      match self {
         Self::Emoji => "emoji",
         Self::Sticker => "sticker",
      }
   }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpressionUrl {
   pub url:      String,
   pub kind:     ExpressionKind,
   pub id:       String,
   pub ext:      String,
   pub animated: bool,
}

impl ExpressionUrl {
   /// Returns a strictly sanitized filename hint accepted by
   /// `save_attachment_to_downloads`.
   pub fn download_filename_hint(&self) -> String {
      format!("{}_{}.{}", self.kind.filename_prefix(), self.id, self.ext)
   }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedExpression {
   pub kind:     ExpressionKind,
   pub id:       String,
   pub name:     Option<String>,
   pub tags:     Option<String>,
   pub ext:      &'static str,
   pub animated: bool,
}

impl CachedExpression {
   pub fn canonical_url(&self) -> ExpressionUrl {
      let url = format!(
         "https://{CDN_HOST}/{}/{}.{}",
         self.kind.path_segment(),
         self.id,
         self.ext
      );
      ExpressionUrl {
         url,
         kind: self.kind,
         id: self.id.clone(),
         ext: self.ext.to_owned(),
         animated: self.animated,
      }
   }
}

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero
/// `u64`).
pub fn validate_snowflake(raw: &str) -> Option<&str> {
   let trimmed = raw.trim();
   if !(17..=22).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   trimmed
      .parse::<u64>()
      .ok()
      .filter(|&n| n != 0)
      .map(|_| trimmed)
}

/// Truncates `text` cleanly to at most `max_bytes` on a UTF-8 char boundary.
pub fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
   if text.len() <= max_bytes {
      return text;
   }
   let mut end = max_bytes;
   while end > 0 && !text.is_char_boundary(end) {
      end -= 1;
   }
   &text[..end]
}

/// Strictly validates `https://cdn.discordapp.com/(emojis|stickers)/<snowflake>.<ext>[?<query>]`.
pub fn validate_expression_cdn_url(raw: &str) -> Option<ExpressionUrl> {
   if raw.is_empty() || raw.len() > MAX_URL_BYTES {
      return None;
   }
   if raw
      .bytes()
      .any(|b| b <= 0x20 || b == 0x7F || b == b'\\' || b == b'#')
   {
      return None;
   }
   let prefix = raw.get(..8)?;
   if !prefix.eq_ignore_ascii_case("https://") {
      return None;
   }
   let after_scheme = raw.get(8..)?;
   let (authority, rest) = after_scheme.split_once('/')?;
   if authority.contains('@') {
      return None;
   }
   let canonical_host = if authority.eq_ignore_ascii_case(CDN_HOST)
      || authority.eq_ignore_ascii_case("cdn.discordapp.com:443")
   {
      CDN_HOST
   } else if authority.eq_ignore_ascii_case(MEDIA_HOST)
      || authority.eq_ignore_ascii_case("media.discordapp.net:443")
   {
      MEDIA_HOST
   } else {
      return None;
   };
   let (path, query) = match rest.split_once('?') {
      Some((p, q)) => {
         if q.bytes().any(|b| !(0x21..=0x7E).contains(&b)) {
            return None;
         }
         (p, Some(q))
      },
      None => (rest, None),
   };
   if path.contains("..") {
      return None;
   }
   let (kind_seg, file_seg) = path.split_once('/')?;
   if file_seg.contains('/') {
      return None;
   }
   let (kind, allowed_exts) = match kind_seg {
      "emojis" => (ExpressionKind::Emoji, EMOJI_EXTS),
      "stickers" => (ExpressionKind::Sticker, STICKER_EXTS),
      _ => return None,
   };
   let (raw_id, raw_ext) = file_seg.rsplit_once('.')?;
   let id = validate_snowflake(raw_id)?;
   let ext = raw_ext.to_ascii_lowercase();
   if !allowed_exts.contains(&ext.as_str()) {
      return None;
   }
   let animated = ext == "gif"
      || query.is_some_and(|q| {
         q.split('&')
            .any(|pair| pair.eq_ignore_ascii_case("animated=true"))
      });
   let mut canonical = format!("https://{canonical_host}/{kind_seg}/{id}.{ext}");
   if let Some(q) = query {
      if !q.is_empty() {
         canonical.push('?');
         canonical.push_str(q);
      }
   }
   Some(ExpressionUrl {
      url: canonical,
      kind,
      id: id.to_owned(),
      ext,
      animated,
   })
}
