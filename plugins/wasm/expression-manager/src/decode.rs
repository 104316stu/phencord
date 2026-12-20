//! Bounded streaming JSON decoders, URL validator, and filename helpers for
//! `expressionManager`.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   Deserializer,
   de::{
      self,
      IgnoredAny,
      MapAccess,
      SeqAccess,
      Visitor,
   },
};

pub const MAX_EMOJIS_PER_GUILD: usize = 250;
pub const MAX_STICKERS_PER_GUILD: usize = 120;
const MAX_SCAN_ITEMS_PER_LIST: usize = 512;
const MAX_NAME_BYTES: usize = 64;
const MAX_TAGS_BYTES: usize = 800;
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

fn drain_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<(), A::Error> {
   while seq.next_element::<IgnoredAny>()?.is_some() {}
   Ok(())
}

fn drain_map<'de, A: MapAccess<'de>>(mut map: A) -> Result<(), A::Error> {
   while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
   Ok(())
}

fn deserialize_bounded_opt_str<'de, D: Deserializer<'de>, const MAX: usize>(
   d: D,
) -> Result<Option<String>, D::Error> {
   struct BoundedVisitor<const N: usize>;
   impl<'de, const N: usize> Visitor<'de> for BoundedVisitor<N> {
      type Value = Option<String>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a short string or null")
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
         let trimmed = truncate_utf8(v.trim(), N);
         Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()))
      }

      fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
         self.visit_str(&v)
      }

      fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
         drain_seq(seq)?;
         Ok(None)
      }

      fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
         drain_map(map)?;
         Ok(None)
      }
   }
   d.deserialize_any(BoundedVisitor::<MAX>)
}

fn deserialize_bounded_opt_name<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Option<String>, D::Error> {
   deserialize_bounded_opt_str::<D, MAX_NAME_BYTES>(d)
}

fn deserialize_bounded_opt_tags<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Option<String>, D::Error> {
   deserialize_bounded_opt_str::<D, MAX_TAGS_BYTES>(d)
}

fn deserialize_opt_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
   struct BoolVisitor;
   impl<'de> Visitor<'de> for BoolVisitor {
      type Value = bool;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a boolean or null")
      }

      fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
         Ok(v)
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
         Ok(false)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
         drain_seq(seq)?;
         Ok(false)
      }

      fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
         drain_map(map)?;
         Ok(false)
      }
   }
   d.deserialize_any(BoolVisitor)
}

fn deserialize_opt_u8<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
   struct FormatVisitor;
   impl<'de> Visitor<'de> for FormatVisitor {
      type Value = Option<u8>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a sticker format integer or null")
      }

      fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
         Ok(u8::try_from(v).ok())
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
         drain_seq(seq)?;
         Ok(None)
      }

      fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
         drain_map(map)?;
         Ok(None)
      }
   }
   d.deserialize_any(FormatVisitor)
}

#[derive(Debug, Default, Deserialize)]
struct EmojiEntry {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:       Option<String>,
   #[serde(default, deserialize_with = "deserialize_bounded_opt_name")]
   name:     Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_bool")]
   animated: bool,
}

#[derive(Debug, Default, Deserialize)]
struct StickerEntry {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:          Option<String>,
   #[serde(default, deserialize_with = "deserialize_bounded_opt_name")]
   name:        Option<String>,
   #[serde(default, deserialize_with = "deserialize_bounded_opt_tags")]
   tags:        Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_u8")]
   format_type: Option<u8>,
}

fn deserialize_emojis<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<CachedExpression>, D::Error> {
   struct EmojisVisitor;
   impl<'de> Visitor<'de> for EmojisVisitor {
      type Value = Vec<CachedExpression>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("an array of guild emoji objects or null")
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         let mut scanned = 0usize;
         while out.len() < MAX_EMOJIS_PER_GUILD && scanned < MAX_SCAN_ITEMS_PER_LIST {
            let Some(maybe_entry) = seq.next_element::<Option<EmojiEntry>>()? else {
               return Ok(out);
            };
            scanned = scanned.saturating_add(1);
            let Some(entry) = maybe_entry else {
               continue;
            };
            if let Some(id) = entry
               .id
               .and_then(|s| validate_snowflake(&s).map(str::to_owned))
            {
               let ext = if entry.animated { "gif" } else { "webp" };
               out.push(CachedExpression {
                  kind: ExpressionKind::Emoji,
                  id,
                  name: entry.name,
                  tags: None,
                  ext,
                  animated: entry.animated,
               });
            }
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }
   d.deserialize_any(EmojisVisitor)
}

fn deserialize_stickers<'de, D: Deserializer<'de>>(
   d: D,
) -> Result<Vec<CachedExpression>, D::Error> {
   struct StickersVisitor;
   impl<'de> Visitor<'de> for StickersVisitor {
      type Value = Vec<CachedExpression>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("an array of guild sticker objects or null")
      }

      fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
         Ok(Vec::new())
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         d.deserialize_any(self)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
         let mut out = Vec::new();
         let mut scanned = 0usize;
         while out.len() < MAX_STICKERS_PER_GUILD && scanned < MAX_SCAN_ITEMS_PER_LIST {
            let Some(maybe_entry) = seq.next_element::<Option<StickerEntry>>()? else {
               return Ok(out);
            };
            scanned = scanned.saturating_add(1);
            let Some(entry) = maybe_entry else {
               continue;
            };
            if let Some(id) = entry
               .id
               .and_then(|s| validate_snowflake(&s).map(str::to_owned))
            {
               let (ext, animated) = match entry.format_type {
                  Some(3) => ("json", true),
                  Some(4) => ("gif", true),
                  _ => ("png", entry.format_type == Some(2)),
               };
               out.push(CachedExpression {
                  kind: ExpressionKind::Sticker,
                  id,
                  name: entry.name,
                  tags: entry.tags,
                  ext,
                  animated,
               });
            }
         }
         while seq.next_element::<IgnoredAny>()?.is_some() {}
         Ok(out)
      }
   }
   d.deserialize_any(StickersVisitor)
}

#[derive(Debug, Default, Deserialize)]
struct GuildProps {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawGuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:          Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_bool")]
   unavailable: bool,
   #[serde(default)]
   properties:  Option<GuildProps>,
   #[serde(default, deserialize_with = "deserialize_emojis")]
   emojis:      Vec<CachedExpression>,
   #[serde(default, deserialize_with = "deserialize_stickers")]
   stickers:    Vec<CachedExpression>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParsedGuildExpressions {
   pub guild_id:    String,
   pub expressions: Vec<CachedExpression>,
}

/// Parses `GUILD_CREATE` / `GUILD_UPDATE` payloads without building a JSON DOM.
pub fn parse_guild_expressions(raw: &str) -> Option<ParsedGuildExpressions> {
   let payload = serde_json::from_str::<RawGuildPayload>(raw).ok()?;
   if payload.unavailable {
      return None;
   }
   let guild_id = payload
      .id
      .or_else(|| payload.properties.and_then(|p| p.id))
      .and_then(|s| validate_snowflake(&s).map(str::to_owned))?;
   let mut expressions = payload.emojis;
   expressions.extend(payload.stickers);
   Some(ParsedGuildExpressions {
      guild_id,
      expressions,
   })
}

#[derive(Debug, Default, Deserialize)]
struct RawGuildDelete {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:          Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_bool")]
   unavailable: bool,
}

/// Parses `GUILD_DELETE`, returning `None` for temporary guild outages.
pub fn parse_guild_delete(raw: &str) -> Option<String> {
   let payload = serde_json::from_str::<RawGuildDelete>(raw).ok()?;
   if payload.unavailable {
      return None;
   }
   payload
      .id
      .and_then(|s| validate_snowflake(&s).map(str::to_owned))
}
