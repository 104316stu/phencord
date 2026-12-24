//! Safe URL validation, RFC 3986 percent-encoding, and reverse-image-search URL
//! builders.

#![forbid(unsafe_code)]

pub const MAX_IMAGE_URL_BYTES: usize = 2048;
pub const MAX_SEARCH_URL_BYTES: usize = 4096;

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
const IMAGE_EXTENSIONS: &[&str] = &[
   ".png", ".jpg", ".jpeg", ".webp", ".gif", ".avif", ".bmp", ".tiff", ".tif", ".svg",
];

/// The engines of the original plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchEngine {
   Google,
   Yandex,
   SauceNao,
   Iqdb,
   Bing,
   TinEye,
   ImgOps,
}

impl SearchEngine {
   /// In the order of the submenu.
   pub const ALL: &'static [Self] = &[
      Self::Google,
      Self::Yandex,
      Self::SauceNao,
      Self::Iqdb,
      Self::Bing,
      Self::TinEye,
      Self::ImgOps,
   ];

   pub const fn item_id(self) -> &'static str {
      match self {
         Self::Google => "search-image-Google",
         Self::Yandex => "search-image-Yandex",
         Self::SauceNao => "search-image-SauceNAO",
         Self::Iqdb => "search-image-IQDB",
         Self::Bing => "search-image-Bing",
         Self::TinEye => "search-image-TinEye",
         Self::ImgOps => "search-image-ImgOps",
      }
   }

   pub const fn display_name(self) -> &'static str {
      match self {
         Self::Google => "Google",
         Self::Yandex => "Yandex",
         Self::SauceNao => "SauceNAO",
         Self::Iqdb => "IQDB",
         Self::Bing => "Bing",
         Self::TinEye => "TinEye",
         Self::ImgOps => "ImgOps",
      }
   }

   pub const fn url_prefix(self) -> &'static str {
      match self {
         Self::Google => "https://lens.google.com/uploadbyurl?url=",
         Self::Yandex => "https://yandex.com/images/search?rpt=imageview&url=",
         Self::SauceNao => "https://saucenao.com/search.php?url=",
         Self::Iqdb => "https://iqdb.org/?url=",
         Self::Bing => "https://www.bing.com/images/search?view=detailv2&iss=sbi&q=imgurl:",
         Self::TinEye => "https://www.tineye.com/search?url=",
         Self::ImgOps => "https://imgops.com/start?url=",
      }
   }

   pub fn from_item_id(item_id: &str) -> Option<Self> {
      Self::ALL.iter().copied().find(|e| e.item_id() == item_id)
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

fn has_disallowed_char(s: &str) -> bool {
   s.bytes().any(|b| b <= 0x20 || b == 0x7F)
      || s.chars().any(|c| {
         matches!(
             c,
             '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
         )
      })
}

/// Accepts strictly `https://` URLs with a valid host, bounded length, and no
/// control, whitespace, or bidi override characters.
pub fn validate_https_url(raw: &str, max_bytes: usize) -> Option<&str> {
   if raw.len() <= "https://".len() || raw.len() > max_bytes {
      return None;
   }
   if has_disallowed_char(raw) {
      return None;
   }
   let rest = raw.strip_prefix("https://")?;
   let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
   if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
      return None;
   }
   let host = if let Some(ipv6) = authority.strip_prefix('[') {
      let end = ipv6.find(']')?;
      let inner = &ipv6[..end];
      if inner.is_empty() {
         return None;
      }
      inner
   } else {
      let h = authority.split(':').next().unwrap_or("");
      if h.is_empty() || h.starts_with('.') || h.ends_with('.') || h.contains("..") {
         return None;
      }
      h
   };
   if host.is_empty() {
      return None;
   }
   Some(raw)
}

/// RFC 3986 unreserved-byte percent encoder for URL query parameter values.
pub fn percent_encode_component(input: &str) -> String {
   let mut out = String::with_capacity(input.len().saturating_mul(2));
   for &b in input.as_bytes() {
      if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
         out.push(b as char);
      } else {
         out.push('%');
         out.push(HEX_UPPER[(b >> 4) as usize] as char);
         out.push(HEX_UPPER[(b & 0x0F) as usize] as char);
      }
   }
   out
}

/// Builds and re-validates a reverse image search URL for `engine`.
pub fn build_search_url(engine: SearchEngine, image_url: &str) -> Option<String> {
   let clean_image = validate_https_url(image_url, MAX_IMAGE_URL_BYTES)?;
   let encoded = percent_encode_component(clean_image);
   let url = format!("{}{encoded}", engine.url_prefix());
   validate_https_url(&url, MAX_SEARCH_URL_BYTES).map(str::to_owned)
}

/// Returns `true` when `content_type` starts with `image/` or the URL path ends
/// with a common image file extension (ignoring query string and fragment).
pub fn is_image_attachment(url: &str, content_type: Option<&str>) -> bool {
   if content_type.is_some_and(|ct| {
      let lower = ct.trim().to_ascii_lowercase();
      lower.starts_with("image/")
   }) {
      return true;
   }
   let Some(rest) = url.strip_prefix("https://") else {
      return false;
   };
   let after_auth = match rest.find('/') {
      Some(idx) => &rest[idx..],
      None => return false,
   };
   let path = after_auth
      .split(['?', '#'])
      .next()
      .unwrap_or("")
      .to_ascii_lowercase();
   IMAGE_EXTENSIONS.iter().any(|ext| path.ends_with(ext))
}
