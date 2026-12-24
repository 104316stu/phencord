//! Pure-safe canonical path sanitizer, hard blacklist (checked first), and
//! strict allowlist classifier for read-only REST observation.

#![forbid(unsafe_code)]

use std::borrow::Cow;

/// Maximum request path byte length inspected on Poll #1.
pub(super) const MAX_PATH_BYTES: usize = 2048;
/// Maximum observed response body size (`256 KiB`). Oversized payloads are
/// skipped completely so partial/corrupt JSON is never forwarded.
pub(crate) const MAX_INTERCEPT_BODY_BYTES: usize = 256 * 1024;
/// `http::Method::Get` 1-byte discriminant in Discord Phoenix's
/// `RequestFuture`.
pub(super) const METHOD_GET_TAG: u8 = 1;

const BLACKLIST_FIRST_SEGMENTS: &[&str] = &[
   "auth",
   "mfa",
   "oauth2",
   "billing",
   "connections",
   "entitlements",
   "store",
   "remote-auth",
   "handoff",
   "sso",
   "saml",
   "webauthn",
   "science",
   "track",
   "metrics",
];

const BLACKLIST_ANY_SEGMENTS: &[&str] = &[
   "auth",
   "mfa",
   "oauth2",
   "billing",
   "connections",
   "entitlements",
   "tokens",
   "sessions",
   "remote-auth",
   "payment-sources",
   "subscriptions",
   "checkout",
   "passwords",
   "backup-codes",
   "totp",
   "sms",
   "phone",
   "email",
];

/// Allowlisted read-only REST response classes exposed to subscribers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum RestInterceptClass {
   ChannelMessages  = 0,
   MessageReactions = 1,
   GuildProfile     = 2,
   UserProfile      = 3,
}

impl RestInterceptClass {
   #[inline]
   pub(crate) const fn bit(self) -> u32 {
      1u32 << (self as u8)
   }
}

/// Bitmask covering all four [`RestInterceptClass`] variants.
pub(crate) const ALL_CLASSES_MASK: u32 = RestInterceptClass::ChannelMessages.bit()
   | RestInterceptClass::MessageReactions.bit()
   | RestInterceptClass::GuildProfile.bit()
   | RestInterceptClass::UserProfile.bit();

/// Owned metadata extracted on Poll #1 (`state == 0`) for an allowlisted
/// request. Contains no query strings, fragments, or headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClassifiedRequest {
   pub(crate) class:          RestInterceptClass,
   pub(crate) channel_id:     Option<u64>,
   pub(crate) guild_id:       Option<u64>,
   pub(crate) sanitized_path: String,
}

/// Owned read-only response event queued off Discord's Tokio reactor thread.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ObservedRestEvent {
   pub(crate) class:          RestInterceptClass,
   pub(crate) status_code:    u16,
   pub(crate) channel_id:     Option<u64>,
   pub(crate) guild_id:       Option<u64>,
   pub(crate) sanitized_path: String,
   pub(crate) body_json:      String,
}

/// Rejects percent-encoded path separators, traversal dots, and NUL bytes
/// (`%2f`, `%5c`, `%2e`, `%00`, case-insensitive).
fn has_encoded_traversal(raw_path: &str) -> bool {
   let bytes = raw_path.as_bytes();
   bytes.windows(3).any(|w| {
      w[0] == b'%'
         && matches!(
            (w[1].to_ascii_lowercase(), w[2].to_ascii_lowercase()),
            (b'2', b'f') | (b'5', b'c') | (b'2', b'e') | (b'0', b'0')
         )
   })
}

fn is_api_version_segment(seg: &str) -> bool {
   let bytes = seg.as_bytes();
   bytes.len() >= 2
      && bytes[0].eq_ignore_ascii_case(&b'v')
      && bytes[1..].iter().all(u8::is_ascii_digit)
}

/// Validates raw path bytes, strips `?query` and `#fragment`, rejects traversal
/// and encoded separators, and strips an optional leading `/api/v<digits>`.
pub(super) fn parse_and_normalize(path_bytes: &[u8]) -> Option<(Vec<&str>, Option<&str>)> {
   if path_bytes.is_empty() || path_bytes.len() > MAX_PATH_BYTES {
      return None;
   }
   if path_bytes
      .iter()
      .any(|&b| !(0x21..=0x7E).contains(&b) || b == b'\\')
   {
      return None;
   }
   let full = std::str::from_utf8(path_bytes).ok()?;
   let without_frag = full.split('#').next().unwrap_or(full);
   let (raw_path, query) = match without_frag.split_once('?') {
      Some((p, q)) => (p, Some(q)),
      None => (without_frag, None),
   };
   if !raw_path.starts_with('/') || raw_path.contains("//") || has_encoded_traversal(raw_path) {
      return None;
   }
   let mut segs: Vec<&str> = raw_path[1..].split('/').collect();
   if segs.iter().any(|&s| s == "." || s == "..") {
      return None;
   }
   if segs.len() >= 2 && segs[0].eq_ignore_ascii_case("api") && is_api_version_segment(segs[1]) {
      segs.drain(0..2);
   }
   if segs.is_empty() {
      return None;
   }
   Some((segs, query))
}

fn hex_val(b: u8) -> Option<u8> {
   match b {
      b'0'..=b'9' => Some(b - b'0'),
      b'a'..=b'f' => Some(b - b'a' + 10),
      b'A'..=b'F' => Some(b - b'A' + 10),
      _ => None,
   }
}

/// Percent-decodes a single path segment strictly (valid hex, valid UTF-8, no
/// decoded `/`, `\`, NUL, `.`, or `..`).
fn decode_percent_segment(seg: &str) -> Option<Cow<'_, str>> {
   let bytes = seg.as_bytes();
   if !bytes.contains(&b'%') {
      return Some(Cow::Borrowed(seg));
   }
   let mut out = Vec::with_capacity(bytes.len());
   let mut i = 0;
   while i < bytes.len() {
      if bytes[i] == b'%' {
         let hi = *bytes.get(i + 1)?;
         let lo = *bytes.get(i + 2)?;
         let decoded = (hex_val(hi)? << 4) | hex_val(lo)?;
         if matches!(decoded, b'/' | b'\\' | b'\0') {
            return None;
         }
         out.push(decoded);
         i += 3;
      } else {
         out.push(bytes[i]);
         i += 1;
      }
   }
   let s = String::from_utf8(out).ok()?;
   if s == "." || s == ".." {
      return None;
   }
   Some(Cow::Owned(s))
}

fn is_blacklisted_segments(segs: &[&str]) -> bool {
   let mut decoded = Vec::with_capacity(segs.len());
   for &seg in segs {
      let Some(d) = decode_percent_segment(seg) else {
         return true;
      };
      decoded.push(d);
   }
   let view = if decoded.len() >= 2 && decoded[0].eq_ignore_ascii_case("api") {
      &decoded[1..]
   } else {
      decoded.as_slice()
   };
   let Some(first) = view.first() else {
      return true;
   };
   if BLACKLIST_FIRST_SEGMENTS
      .iter()
      .any(|b| first.eq_ignore_ascii_case(b))
   {
      return true;
   }
   if view.len() >= 2 && first.eq_ignore_ascii_case("users") && view[1].eq_ignore_ascii_case("@me")
   {
      return true;
   }
   if view.len() >= 3
      && first.eq_ignore_ascii_case("applications")
      && view[2].eq_ignore_ascii_case("tokens")
   {
      return true;
   }
   view.iter().any(|seg| {
      BLACKLIST_ANY_SEGMENTS
         .iter()
         .any(|b| seg.eq_ignore_ascii_case(b))
   })
}

/// Fail-closed blacklist check evaluated on raw or sanitized paths. Malformed,
/// empty, traversal, or sensitive paths all return `true`.
pub(crate) fn is_blacklisted_path(path: &str) -> bool {
   let Some((segs, _)) = parse_and_normalize(path.as_bytes()) else {
      return true;
   };
   is_blacklisted_segments(&segs)
}

/// Strict Discord snowflake validator: `17..=22` ASCII digits parsing as a
/// non-zero `u64`.
pub(super) fn parse_snowflake(s: &str) -> Option<u64> {
   if !(17..=22).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   s.parse::<u64>().ok().filter(|&n| n > 0)
}

fn extract_query_snowflake(query: &str, key: &str) -> Option<u64> {
   for pair in query.split('&') {
      if let Some((k, v)) = pair.split_once('=') {
         if k == key {
            return parse_snowflake(v);
         }
      }
   }
   None
}

/// Classifies a Poll #1 request strictly enforcing:
/// 1. `Method::Get` (`tag == 1`) and non-empty `active_mask`,
/// 2. Byte hygiene, traversal/encoded-separator rejection, and `/api/v<digits>`
///    normalization,
/// 3. Hard blacklist FIRST (never tracks or reads sensitive routes),
/// 4. Strict allowlist SECOND (exact path shapes + snowflake validation),
/// 5. Active subscriber bitmask check THIRD.
pub(super) fn classify_request(
   method_tag: u8,
   path_bytes: &[u8],
   active_mask: u32,
) -> Option<ClassifiedRequest> {
   if method_tag != METHOD_GET_TAG || (active_mask & ALL_CLASSES_MASK) == 0 {
      return None;
   }
   let (segs, query) = parse_and_normalize(path_bytes)?;
   if is_blacklisted_segments(&segs) {
      return None;
   }

   let (class, channel_id, guild_id) = match segs.as_slice() {
      ["channels", ch, "messages"] => {
         (
            RestInterceptClass::ChannelMessages,
            Some(parse_snowflake(ch)?),
            None,
         )
      },
      ["channels", ch, "messages", msg] => {
         let ch_id = parse_snowflake(ch)?;
         let _ = parse_snowflake(msg)?;
         (RestInterceptClass::ChannelMessages, Some(ch_id), None)
      },
      ["channels", ch, "messages", msg, "reactions", emoji] => {
         let ch_id = parse_snowflake(ch)?;
         let _ = parse_snowflake(msg)?;
         if emoji.is_empty() || emoji.len() > 128 {
            return None;
         }
         (RestInterceptClass::MessageReactions, Some(ch_id), None)
      },
      ["guilds", g] | ["guilds", g, "profile"] | ["guilds", g, "preview"] => {
         (
            RestInterceptClass::GuildProfile,
            None,
            Some(parse_snowflake(g)?),
         )
      },
      ["users", u, "profile"] => {
         let _ = parse_snowflake(u)?;
         let guild_id = query.and_then(|q| extract_query_snowflake(q, "guild_id"));
         (RestInterceptClass::UserProfile, None, guild_id)
      },
      _ => return None,
   };

   if (active_mask & class.bit()) == 0 {
      return None;
   }
   let sanitized_path = format!("/{}", segs.join("/"));
   Some(ClassifiedRequest {
      class,
      channel_id,
      guild_id,
      sanitized_path,
   })
}
