//! Settings and URL/text helpers for ReviewDB.

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::Settings;

pub use crate::parse::parse_reviews_response;

pub const REVIEWDB_API_BASE: &str = "https://manti.vendicated.dev/api/reviewdb";
pub const REVIEWDB_OAUTH_URL: &str = "https://discord.com/api/oauth2/authorize?client_id=915703782174754865&redirect_uri=https%3A%2F%2Fmanti.vendicated.dev%2Fapi%2Freviewdb%2Fauth&response_type=code&scope=identify";
pub const MAX_CACHE_ENTRIES: usize = 128;
pub const MAX_REVIEWS_STORED: usize = 20;
pub const MAX_COMMENT_BYTES: usize = 200;
pub const MAX_TOOLTIP_BYTES: usize = 256;

/// Exact 6 catalog settings from `plugins/catalog/entries_c.rs`.
/// `authorize` is redacted in `Debug` and never logged or persisted to KV
/// store.
#[derive(Clone, PartialEq, Eq, Settings)]
pub struct ReviewDbSettings {
   #[setting(
      key = "authorize",
      label = "Authorize",
      description = "",
      default = "",
      placeholder = "ReviewDB authorization token",
      requires_restart = false
   )]
   pub authorize:          String,
   #[setting(
      key = "notifyReviews",
      label = "Notify Reviews",
      description = "Notify about new reviews on startup",
      default = true,
      requires_restart = false
   )]
   pub notify_reviews:     bool,
   #[setting(
      key = "showWarning",
      label = "Show Warning",
      description = "Display warning to be respectful at the top of the reviews list",
      default = true,
      requires_restart = false
   )]
   pub show_warning:       bool,
   #[setting(
      key = "hideTimestamps",
      label = "Hide Timestamps",
      description = "Hide timestamps on reviews",
      default = false,
      requires_restart = false
   )]
   pub hide_timestamps:    bool,
   #[setting(
      key = "hideBlockedUsers",
      label = "Hide Blocked Users",
      description = "Hide reviews from blocked users",
      default = true,
      requires_restart = false
   )]
   pub hide_blocked_users: bool,
   #[setting(
      key = "buttons",
      label = "Buttons",
      description = "",
      default = "",
      placeholder = "ReviewDB profile action",
      requires_restart = false
   )]
   pub buttons:            String,
}

impl fmt::Debug for ReviewDbSettings {
   fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.debug_struct("ReviewDbSettings")
         .field(
            "authorize",
            if self.authorize.is_empty() {
               &""
            } else {
               &"<redacted>"
            },
         )
         .field("notify_reviews", &self.notify_reviews)
         .field("show_warning", &self.show_warning)
         .field("hide_timestamps", &self.hide_timestamps)
         .field("hide_blocked_users", &self.hide_blocked_users)
         .field("buttons", &self.buttons)
         .finish()
   }
}

/// Returns `true` strictly for Discord snowflakes (`17..=22` ASCII digits,
/// non-zero `u64`).
pub fn is_snowflake(s: &str) -> bool {
   (17..=22).contains(&s.len())
      && s.bytes().all(|b| b.is_ascii_digit())
      && s.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Strips ASCII/C1 control chars and Unicode BiDi overrides.
pub fn sanitize_text(raw: &str) -> String {
   raw.chars()
      .filter(|&ch| {
         let code = ch as u32;
         code > 0x1F
            && !(0x7F..=0x9F).contains(&code)
            && !matches!(
                code,
                0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
            )
      })
      .collect()
}

/// Truncates `s` on a UTF-8 char boundary to at most `max_bytes`.
pub fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
   if s.len() <= max_bytes {
      return s.to_owned();
   }
   let mut end = max_bytes;
   while end > 0 && !s.is_char_boundary(end) {
      end -= 1;
   }
   s[..end].to_owned()
}

/// Sanitizes and clamps a tooltip strictly to `<= 256` UTF-8 bytes.
pub fn clamp_tooltip(raw: &str) -> String {
   truncate_utf8_bytes(sanitize_text(raw).trim(), MAX_TOOLTIP_BYTES)
}

/// Validates a ReviewDB authorization header token against control/BiDi
/// characters.
pub fn validate_auth_token(raw: &str) -> Option<String> {
   let trimmed = raw.trim();
   if trimmed.is_empty() || trimmed.len() > 512 {
      return None;
   }
   if sanitize_text(trimmed) != trimmed {
      return None;
   }
   Some(trimmed.to_owned())
}

/// Builds the ReviewDB user reviews endpoint URL.
pub fn user_reviews_url(user_id: &str) -> Option<String> {
   is_snowflake(user_id).then(|| format!("{REVIEWDB_API_BASE}/users/{user_id}/reviews"))
}

/// Single parsed review entry (bounded).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewItem {
   pub sender_id:   Option<String>,
   pub sender_name: String,
   pub comment:     String,
   pub timestamp:   Option<u64>,
   pub is_blocked:  bool,
   pub is_system:   bool,
}

/// Parsed ReviewDB response summary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewList {
   pub review_count: usize,
   pub reviews:      Vec<ReviewItem>,
}
