//! Standalone URL, header, host-allowlist, and rate-limit guards for Wave 3
//! public HTTPS fetch (`host-http`).

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   fmt,
   net::IpAddr,
   time::Duration,
};

use phencord_sdk::types::HostError;

use crate::{
   limits::TokenBucket,
   security_v2::{
      has_ctrl_or_bidi,
      is_public_hostname,
      parse_safe_url,
   },
};

pub const MAX_HTTP_HEADERS: usize = 8;
pub const MAX_HTTP_HEADER_NAME_BYTES: usize = 64;
pub const MAX_HTTP_HEADER_VALUE_BYTES: usize = 1_024;
/// Longer than other addresses may be: a translator gets the whole message in
/// it, with each letter of some languages as six.
pub const MAX_HTTP_URL_BYTES: usize = 24 * 1024;
pub const MAX_HTTP_REQUEST_BODY_BYTES: usize = 64 * 1024;
pub const MAX_HTTP_RESPONSE_BODY_BYTES: usize = 512 * 1024;
pub const MAX_HTTP_ERROR_BODY_BYTES: usize = 16 * 1024;
pub const MIN_HTTP_TIMEOUT_MS: u32 = 1_000;
pub const MAX_HTTP_TIMEOUT_MS: u32 = 10_000;
pub const DEFAULT_HTTP_TIMEOUT_MS: u32 = 10_000;

/// Per-plugin rate limit: `10 req/min` (`1 / 6 s`), burst `4`.
pub const HTTP_RATE_BURST: u32 = 4;
pub const HTTP_RATE_WINDOW_MS: u64 = 24_000;

/// Concurrency caps for in-flight HTTP requests.
pub const MAX_IN_FLIGHT_HTTP_PER_PLUGIN: usize = 2;
pub const MAX_IN_FLIGHT_HTTP_PER_HOST: usize = 2;
pub const MAX_IN_FLIGHT_HTTP_GLOBAL: usize = 8;

/// Method bitmask constants for [`HttpHostRule::allowed_methods`].
pub const HTTP_METHOD_GET: u8 = 1 << 0;
pub const HTTP_METHOD_POST: u8 = 1 << 1;
pub const HTTP_METHOD_PUT: u8 = 1 << 2;
pub const HTTP_METHOD_DELETE: u8 = 1 << 3;
pub const HTTP_METHODS_ALL: u8 =
   HTTP_METHOD_GET | HTTP_METHOD_POST | HTTP_METHOD_PUT | HTTP_METHOD_DELETE;

/// Discord domains that WASM `http-fetch` must never contact under any policy.
pub const BLOCKED_DISCORD_HOSTS: &[&str] = &[
   "discord.com",
   "discordapp.com",
   "discordapp.net",
   "discord.gg",
   "discord.media",
];

/// Exact request header names permitted on outbound public HTTPS fetches.
/// `authorization` is additionally gated by `allow_auth_header` on the target
/// rule.
const ALLOWED_REQUEST_HEADERS: &[&str] = &[
   "accept",
   "accept-language",
   "content-type",
   "user-agent",
   "authorization",
   "range",
];

/// Hard-forbidden request headers rejected case-insensitively before sending.
const FORBIDDEN_REQUEST_HEADERS: &[&str] = &[
   "cookie",
   "cookie2",
   "set-cookie",
   "host",
   "origin",
   "referer",
   "connection",
   "transfer-encoding",
   "content-length",
   "te",
   "trailer",
   "upgrade",
   "keep-alive",
   "proxy-authorization",
   "proxy-connection",
   "x-super-properties",
   "x-debug-options",
   "x-context-properties",
   "x-track",
];

/// Host-compiled allowlist rule for a built-in public API endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpHostRule {
   pub host:              &'static str,
   pub path_prefixes:     &'static [&'static str],
   pub allowed_methods:   u8,
   pub allow_auth_header: bool,
   pub max_resp_bytes:    usize,
}

/// User-configured public HTTPS host override (never bypasses SSRF or header
/// guards).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomHttpHostRule {
   pub host:              String,
   pub path_prefixes:     Vec<String>,
   pub allowed_methods:   u8,
   pub allow_auth_header: bool,
}

/// Resolved effective rule matched for a specific validated request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedHttpHostRule {
   pub allowed_methods:   u8,
   pub allow_auth_header: bool,
   pub max_resp_bytes:    usize,
}

/// Built-in exact lowercase public API hosts permitted for Wave 3 plugins.
const fn host_rule(
   host: &'static str,
   path_prefixes: &'static [&'static str],
   allowed_methods: u8,
   allow_auth_header: bool,
) -> HttpHostRule {
   HttpHostRule {
      host,
      path_prefixes,
      allowed_methods,
      allow_auth_header,
      max_resp_bytes: MAX_HTTP_RESPONSE_BODY_BYTES,
   }
}

pub const DEFAULT_PUBLIC_HTTP_HOSTS: &[HttpHostRule] = &[
   host_rule(
      "translate.googleapis.com",
      &["/translate_a/"],
      HTTP_METHOD_GET,
      false,
   ),
   host_rule(
      "translate-pa.googleapis.com",
      &["/v1/translate"],
      HTTP_METHOD_GET,
      false,
   ),
   host_rule("translate.kagi.com", &["/api/"], HTTP_METHOD_POST, true),
   host_rule(
      "api-free.deepl.com",
      &["/v2/translate"],
      HTTP_METHOD_POST,
      true,
   ),
   host_rule("api.deepl.com", &["/v2/translate"], HTTP_METHOD_POST, true),
   host_rule("sponsor.ajay.app", &["/api/"], HTTP_METHOD_GET, false),
   host_rule("dearrow-thumb.ajay.app", &["/api/"], HTTP_METHOD_GET, false),
   host_rule("pronoundb.org", &["/api/v2/"], HTTP_METHOD_GET, false),
   host_rule(
      "manti.vendicated.dev",
      &["/api/reviewdb/"],
      HTTP_METHODS_ALL,
      true,
   ),
   host_rule(
      "usrbg.is-hardly.online",
      &["/usrbg/v2/"],
      HTTP_METHOD_GET,
      false,
   ),
   host_rule(
      "decor.fieryflames.dev",
      &["/api/"],
      HTTP_METHOD_GET | HTTP_METHOD_PUT | HTTP_METHOD_DELETE,
      true,
   ),
   host_rule("cdn.decor.fieryflames.dev", &["/"], HTTP_METHOD_GET, false),
   host_rule("raw.githubusercontent.com", &["/"], HTTP_METHOD_GET, false),
   host_rule("unpkg.com", &["/"], HTTP_METHOD_GET, false),
   host_rule("cdn.jsdelivr.net", &["/"], HTTP_METHOD_GET, false),
   host_rule("tenor.googleapis.com", &["/v2/"], HTTP_METHOD_GET, false),
   host_rule("api.giphy.com", &["/v1/gifs/"], HTTP_METHOD_GET, false),
];

/// HTTP method supported by Wave 3 `host-http` (1-to-1 with
/// `wit/v3/host-http.wit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HttpFetchMethod {
   Get,
   Post,
   Put,
   Delete,
}

impl HttpFetchMethod {
   pub const fn bit(self) -> u8 {
      match self {
         Self::Get => HTTP_METHOD_GET,
         Self::Post => HTTP_METHOD_POST,
         Self::Put => HTTP_METHOD_PUT,
         Self::Delete => HTTP_METHOD_DELETE,
      }
   }

   pub const fn as_str(self) -> &'static str {
      match self {
         Self::Get => "GET",
         Self::Post => "POST",
         Self::Put => "PUT",
         Self::Delete => "DELETE",
      }
   }

   pub const fn allows_body(self) -> bool {
      matches!(self, Self::Post | Self::Put)
   }
}

/// Bounded HTTP header name/value pair with redacted `authorization` debug
/// output.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpHeader {
   pub name:  String,
   pub value: String,
}

impl fmt::Debug for HttpHeader {
   fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      let shown = if self.name.eq_ignore_ascii_case("authorization") {
         "<redacted>"
      } else {
         &self.value
      };
      f.debug_struct("HttpHeader")
         .field("name", &self.name)
         .field("value", &shown)
         .finish()
   }
}

/// Outbound public HTTPS request (decoupled from WIT bindings).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpFetchRequest {
   pub method:     HttpFetchMethod,
   pub url:        String,
   pub headers:    Vec<HttpHeader>,
   pub body:       Option<Vec<u8>>,
   pub timeout_ms: Option<u32>,
}

/// Async result delivered off Discord's UI thread for a completed `http-fetch`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpFetchResponse {
   pub status:  u16,
   pub headers: Vec<HttpHeader>,
   pub body:    Vec<u8>,
   pub error:   Option<HostError>,
}

impl HttpFetchResponse {
   /// Builds a transport/policy/timeout error response (`status = 0`, empty
   /// body).
   pub const fn transport_error(err: HostError) -> Self {
      Self {
         status:  0,
         headers: Vec::new(),
         body:    Vec::new(),
         error:   Some(err),
      }
   }
}

/// Canonicalized request produced by [`validate_http_request`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedHttpRequest {
   pub method:         HttpFetchMethod,
   pub url:            String,
   pub host:           String,
   pub headers:        Vec<HttpHeader>,
   pub body:           Option<Vec<u8>>,
   pub timeout:        Duration,
   pub max_resp_bytes: usize,
}

/// Builds a fresh per-plugin HTTP token bucket (`10 req/min`, burst `4`).
pub fn new_http_rate_limiter() -> TokenBucket {
   TokenBucket::new(HTTP_RATE_BURST, HTTP_RATE_WINDOW_MS)
}

/// Returns `true` for Discord domains and any of their subdomains.
pub fn is_blocked_discord_host(raw_host: &str) -> bool {
   let host = raw_host.trim_end_matches('.').to_ascii_lowercase();
   BLOCKED_DISCORD_HOSTS.iter().any(|blocked| {
      host == *blocked
         || host
            .strip_suffix(blocked)
            .is_some_and(|prefix| prefix.ends_with('.'))
   })
}

fn is_http_token_byte(b: u8) -> bool {
   b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

fn is_forbidden_header_name(lower: &str) -> bool {
   FORBIDDEN_REQUEST_HEADERS.contains(&lower)
      || lower.starts_with("proxy-")
      || lower.starts_with("sec-")
      || lower.starts_with("x-discord-")
}

/// Rejects path traversal tokens (literal or percent-encoded) on the URL path.
fn has_unsafe_path_encoding(path: &str) -> bool {
   if !path.starts_with('/') || path.contains("..") {
      return true;
   }
   let lower = path.to_ascii_lowercase();
   lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c")
}

fn extract_path(raw: &str) -> &str {
   let Some((_, after_scheme)) = raw.split_once("://") else {
      return "";
   };
   let rest = match after_scheme.find(['/', '?']) {
      Some(idx) => &after_scheme[idx..],
      None => "/",
   };
   if let Some(q) = rest.find('?') {
      if q == 0 { "/" } else { &rest[..q] }
   } else {
      rest
   }
}

/// Parses and validates `https://` syntax, port `443`, no IP literal, no
/// fragment/whitespace/userinfo, and non-blocked public DNS host.
fn validate_http_url_base(raw: &str) -> Result<(String, String), HostError> {
   if raw.contains('#') || raw.chars().any(char::is_whitespace) {
      return Err(HostError::InvalidArgument);
   }
   let parsed = parse_safe_url(raw, MAX_HTTP_URL_BYTES)?;
   if parsed.scheme != "https" || parsed.has_userinfo {
      return Err(HostError::InvalidArgument);
   }
   if matches!(parsed.port, Some(p) if p != 443) {
      return Err(HostError::InvalidArgument);
   }
   let Some(raw_host) = parsed.host else {
      return Err(HostError::InvalidArgument);
   };
   if raw_host.ends_with('.') || raw_host.parse::<IpAddr>().is_ok() {
      return Err(HostError::InvalidArgument);
   }
   let host = raw_host.to_ascii_lowercase();
   if is_blocked_discord_host(&host) || !is_public_hostname(&host) {
      return Err(HostError::InvalidArgument);
   }
   let path = extract_path(raw);
   if has_unsafe_path_encoding(path) {
      return Err(HostError::InvalidArgument);
   }
   Ok((host, path.to_owned()))
}

/// Validates a user-configured custom public HTTPS host override rule.
pub fn validate_custom_http_host_rule(rule: &CustomHttpHostRule) -> Result<(), HostError> {
   let host = rule.host.as_str();
   if host.is_empty()
      || host != host.to_ascii_lowercase()
      || host.ends_with('.')
      || host.contains('*')
      || host.contains('/')
      || host.contains(':')
      || host.parse::<IpAddr>().is_ok()
      || is_blocked_discord_host(host)
      || !is_public_hostname(host)
   {
      return Err(HostError::InvalidArgument);
   }
   if rule.allowed_methods == 0 || (rule.allowed_methods & !HTTP_METHODS_ALL) != 0 {
      return Err(HostError::InvalidArgument);
   }
   for prefix in &rule.path_prefixes {
      if has_unsafe_path_encoding(prefix) {
         return Err(HostError::InvalidArgument);
      }
   }
   Ok(())
}

/// Matches an exact lowercase host and path against built-in and valid custom
/// rules.
pub fn resolve_http_host_rule(
   host: &str,
   path: &str,
   custom_rules: &[CustomHttpHostRule],
) -> Option<ResolvedHttpHostRule> {
   if is_blocked_discord_host(host) {
      return None;
   }
   if let Some(rule) = DEFAULT_PUBLIC_HTTP_HOSTS.iter().find(|r| r.host == host) {
      if rule.path_prefixes.is_empty() || rule.path_prefixes.iter().any(|p| path.starts_with(p)) {
         return Some(ResolvedHttpHostRule {
            allowed_methods:   rule.allowed_methods,
            allow_auth_header: rule.allow_auth_header,
            max_resp_bytes:    rule.max_resp_bytes,
         });
      }
      return None;
   }
   for rule in custom_rules {
      if rule.host == host && validate_custom_http_host_rule(rule).is_ok() {
         if rule.path_prefixes.is_empty() || rule.path_prefixes.iter().any(|p| path.starts_with(p))
         {
            return Some(ResolvedHttpHostRule {
               allowed_methods:   rule.allowed_methods,
               allow_auth_header: rule.allow_auth_header,
               max_resp_bytes:    MAX_HTTP_RESPONSE_BODY_BYTES,
            });
         }
         return None;
      }
   }
   None
}

/// Pure host check matching `host-http::is-allowed-http-url`.
pub fn is_allowed_http_url(raw: &str, custom_rules: &[CustomHttpHostRule]) -> bool {
   let Ok((host, path)) = validate_http_url_base(raw) else {
      return false;
   };
   resolve_http_host_rule(&host, &path, custom_rules).is_some()
}

fn decode_b64url_value(b: u8) -> Option<u8> {
   match b {
      b'A'..=b'Z' => Some(b - b'A'),
      b'a'..=b'z' => Some(b - b'a' + 26),
      b'0'..=b'9' => Some(b - b'0' + 52),
      b'-' | b'+' => Some(62),
      b'_' | b'/' => Some(63),
      _ => None,
   }
}

/// Decodes unpadded base64url bytes strictly up to `out` capacity.
fn decode_b64url_prefix(input: &str) -> Option<Vec<u8>> {
   let raw = input.trim_end_matches('=').as_bytes();
   if raw.len() < 4 || raw.len() % 4 == 1 {
      return None;
   }
   let mut out = Vec::with_capacity((raw.len() * 3) / 4);
   for chunk in raw.chunks(4) {
      let a = decode_b64url_value(chunk[0])?;
      let b = decode_b64url_value(chunk[1])?;
      out.push((a << 2) | (b >> 4));
      if chunk.len() >= 3 {
         let c = decode_b64url_value(chunk[2])?;
         out.push((b << 4) | (c >> 2));
         if chunk.len() == 4 {
            let d = decode_b64url_value(chunk[3])?;
            out.push((c << 6) | d);
         }
      }
   }
   Some(out)
}

/// Defense-in-depth check blocking Discord user/bot/MFA token shapes on
/// non-Discord hosts.
pub fn looks_like_discord_token(raw_value: &str) -> bool {
   let trimmed = raw_value.trim();
   let candidate = trimmed
      .strip_prefix("Bot ")
      .or_else(|| trimmed.strip_prefix("bot "))
      .or_else(|| trimmed.strip_prefix("Bearer "))
      .or_else(|| trimmed.strip_prefix("bearer "))
      .unwrap_or(trimmed)
      .trim();
   if candidate.starts_with("mfa.") && candidate.len() >= 40 {
      return true;
   }
   let mut parts = candidate.split('.');
   let (Some(p1), Some(p2), Some(p3), None) =
      (parts.next(), parts.next(), parts.next(), parts.next())
   else {
      return false;
   };
   if !(20..=32).contains(&p1.len()) || !(4..=12).contains(&p2.len()) || p3.len() < 20 {
      return false;
   }
   let valid_chars = |s: &str| {
      s.bytes()
         .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'='))
   };
   if !valid_chars(p1) || !valid_chars(p2) || !valid_chars(p3) {
      return false;
   }
   decode_b64url_prefix(p1).is_some_and(|decoded| {
      (15..=22).contains(&decoded.len()) && decoded.iter().all(u8::is_ascii_digit)
   })
}

fn validate_headers(
   headers: &[HttpHeader],
   allow_auth_header: bool,
) -> Result<Vec<HttpHeader>, HostError> {
   if headers.len() > MAX_HTTP_HEADERS {
      return Err(HostError::LimitExceeded);
   }
   let mut seen = BTreeSet::new();
   let mut out = Vec::with_capacity(headers.len());
   for header in headers {
      if header.name.is_empty() || !header.name.bytes().all(is_http_token_byte) {
         return Err(HostError::InvalidArgument);
      }
      if header.name.len() > MAX_HTTP_HEADER_NAME_BYTES {
         return Err(HostError::LimitExceeded);
      }
      if header.value.len() > MAX_HTTP_HEADER_VALUE_BYTES {
         return Err(HostError::LimitExceeded);
      }
      if has_ctrl_or_bidi(&header.value) {
         return Err(HostError::InvalidArgument);
      }
      let lower = header.name.to_ascii_lowercase();
      if is_forbidden_header_name(&lower) || !ALLOWED_REQUEST_HEADERS.contains(&lower.as_str()) {
         return Err(HostError::InvalidArgument);
      }
      if lower == "authorization" {
         if !allow_auth_header {
            return Err(HostError::PermissionDenied);
         }
         if looks_like_discord_token(&header.value) {
            return Err(HostError::InvalidArgument);
         }
      }
      if !seen.insert(lower.clone()) {
         return Err(HostError::InvalidArgument);
      }
      out.push(HttpHeader {
         name:  lower,
         value: header.value.clone(),
      });
   }
   Ok(out)
}

/// Validates an [`HttpFetchRequest`] against URL, SSRF, Discord-domain,
/// allowlist, method, header, body, and timeout invariants.
pub fn validate_http_request(
   req: &HttpFetchRequest,
   custom_rules: &[CustomHttpHostRule],
) -> Result<ValidatedHttpRequest, HostError> {
   let (host, path) = validate_http_url_base(&req.url)?;
   let rule =
      resolve_http_host_rule(&host, &path, custom_rules).ok_or(HostError::InvalidArgument)?;
   if (rule.allowed_methods & req.method.bit()) == 0 {
      return Err(HostError::InvalidArgument);
   }
   if !req.method.allows_body() && req.body.is_some() {
      return Err(HostError::InvalidArgument);
   }
   if let Some(ref body) = req.body {
      if body.len() > MAX_HTTP_REQUEST_BODY_BYTES {
         return Err(HostError::LimitExceeded);
      }
   }
   let headers = validate_headers(&req.headers, rule.allow_auth_header)?;
   let timeout_ms = req
      .timeout_ms
      .unwrap_or(DEFAULT_HTTP_TIMEOUT_MS)
      .clamp(MIN_HTTP_TIMEOUT_MS, MAX_HTTP_TIMEOUT_MS);
   Ok(ValidatedHttpRequest {
      method: req.method,
      url: req.url.clone(),
      host,
      headers,
      body: req.body.clone(),
      timeout: Duration::from_millis(u64::from(timeout_ms)),
      max_resp_bytes: rule.max_resp_bytes.min(MAX_HTTP_RESPONSE_BODY_BYTES),
   })
}

#[cfg(test)]
mod tests {
   use std::net::Ipv6Addr;

   use super::*;
   use crate::security_v2::is_blocked_ipv6;

   fn req(method: HttpFetchMethod, url: &str) -> HttpFetchRequest {
      HttpFetchRequest {
         method,
         url: url.to_owned(),
         headers: Vec::new(),
         body: None,
         timeout_ms: None,
      }
   }

   #[test]
   fn ipv6_hardened_ranges_block_special_purpose_and_allow_global_unicast() {
      for blocked in [
         "2001::1",
         "2001:0:ffff::1",
         "2001:db8::1",
         "2001:db8:abcd::42",
         "2001:2::1",
         "2001:2:0:ffff::1",
         "100::1",
         "0100::ffff:ffff:ffff:ffff",
         "2001:20::1",
         "2001:2f:ffff::1",
      ] {
         let ip: Ipv6Addr = blocked.parse().unwrap();
         assert!(is_blocked_ipv6(ip), "expected blocked IPv6: {blocked}");
      }
      for allowed in ["2001:4860:4860::8888", "2606:4700:4700::1111", "2001:30::1"] {
         let ip: Ipv6Addr = allowed.parse().unwrap();
         assert!(!is_blocked_ipv6(ip), "expected allowed IPv6: {allowed}");
      }
   }

   #[test]
   fn url_validation_blocks_non_https_ip_literals_discord_and_syntax_bypasses() {
      for bad in [
         "",
         "http://pronoundb.org/api/v2/lookup",
         "https://pronoundb.org:8443/api/v2/lookup",
         "https://user:pass@pronoundb.org/api/v2/lookup",
         "https://pronoundb.org/api/v2/lookup#frag",
         "https://pronoundb.org/api/v2/lookup with space",
         "https://pronoundb.org./api/v2/lookup",
         "https://pronoundb.org/api/v2/../admin",
         "https://pronoundb.org/api/v2/%2e%2e/admin",
         "https://pronoundb.org/api/v2/foo%2fbar",
         "https://1.1.1.1/api/v2/lookup",
         "https://[2606:4700:4700::1111]/api/v2/lookup",
         "https://localhost/api/",
         "https://api.local/api/",
         "https://svc.internal/api/",
         "https://sub.localhost/api/",
         "https://discord.com/api/v9/users/@me",
         "https://ptb.discord.com/api/v9/users/@me",
         "https://discordapp.com/api/v9/users/@me",
         "https://cdn.discordapp.com/attachments/1/2/a.png",
         "https://media.discordapp.net/attachments/1/2/a.png",
         "https://discord.gg/abc",
         "https://discord.media/test",
         "https://evil.example.com/api/",
         "https://translate.googleapis.com/other/path",
      ] {
         assert!(!is_allowed_http_url(bad, &[]), "must reject {bad}");
      }

      for good in [
         "https://translate.googleapis.com/translate_a/single?client=gtx",
         "https://translate-pa.googleapis.com/v1/translate?params.client=gtx",
         "https://translate.kagi.com/api/translate",
         "https://api-free.deepl.com/v2/translate",
         "https://api.deepl.com/v2/translate",
         "https://sponsor.ajay.app/api/branding?videoID=abc",
         "https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID=abc",
         "https://pronoundb.org/api/v2/lookup?ids=123",
         "https://manti.vendicated.dev/api/reviewdb/users/123/reviews",
         "https://usrbg.is-hardly.online/usrbg/v2/110000000000000001",
         "https://decor.fieryflames.dev/api/users",
         "https://cdn.decor.fieryflames.dev/hash.png",
         "https://raw.githubusercontent.com/org/repo/main/data.json",
         "https://unpkg.com/pkg@1.0.0/index.json",
         "https://cdn.jsdelivr.net/npm/pkg@1.0.0/index.json",
         "https://tenor.googleapis.com/v2/search?q=cat",
         "https://api.giphy.com/v1/gifs/search?q=cat",
      ] {
         assert!(is_allowed_http_url(good, &[]), "must allow {good}");
      }

      let overlong = format!(
         "https://pronoundb.org/api/v2/{}",
         "a".repeat(MAX_HTTP_URL_BYTES)
      );
      assert_eq!(
         validate_http_request(&req(HttpFetchMethod::Get, &overlong), &[]),
         Err(HostError::LimitExceeded)
      );
   }

   #[test]
   fn a_plugin_may_ask_for_a_part_of_a_file() {
      let url = "https://usrbg.is-hardly.online/usrbg/v2/110000000000000001";
      let mut part = req(HttpFetchMethod::Get, url);
      part.headers.push(HttpHeader {
         name:  "Range".to_owned(),
         value: "bytes=0-0".to_owned(),
      });
      let sent = validate_http_request(&part, &[]).expect("allowed").headers;
      assert_eq!((&*sent[0].name, &*sent[0].value), ("range", "bytes=0-0"));
   }

   #[test]
   fn headers_body_methods_auth_and_discord_tokens_validate_strictly() {
      for bad_header in [
         "cookie",
         "Cookie",
         "host",
         "proxy-authorization",
         "Proxy-Connection",
         "proxy-custom",
         "x-super-properties",
         "X-Discord-Locale",
         "x-discord-timezone",
         "origin",
         "referer",
         "connection",
         "transfer-encoding",
         "content-length",
         "te",
         "upgrade",
         "sec-fetch-site",
         "x-unknown-header",
      ] {
         let mut r = req(HttpFetchMethod::Get, "https://pronoundb.org/api/v2/lookup");
         r.headers.push(HttpHeader {
            name:  bad_header.to_owned(),
            value: "v".to_owned(),
         });
         assert!(
            validate_http_request(&r, &[]).is_err(),
            "must reject header {bad_header}"
         );
      }

      // CRLF injection rejected.
      let mut crlf = req(HttpFetchMethod::Get, "https://pronoundb.org/api/v2/lookup");
      crlf.headers.push(HttpHeader {
         name:  "accept".to_owned(),
         value: "application/json\r\nX-Injected: 1".to_owned(),
      });
      assert_eq!(
         validate_http_request(&crlf, &[]),
         Err(HostError::InvalidArgument)
      );

      // Header count cap (8).
      let mut too_many = req(HttpFetchMethod::Get, "https://pronoundb.org/api/v2/lookup");
      too_many.headers = (0..9)
         .map(|i| {
            HttpHeader {
               name:  format!("accept-{i}"),
               value: "x".to_owned(),
            }
         })
         .collect();
      assert_eq!(
         validate_http_request(&too_many, &[]),
         Err(HostError::LimitExceeded)
      );

      // Authorization forbidden on unauthenticated host, allowed on DeepL with
      // DeepL-Auth-Key.
      let mut no_auth = req(HttpFetchMethod::Get, "https://pronoundb.org/api/v2/lookup");
      no_auth.headers.push(HttpHeader {
         name:  "Authorization".to_owned(),
         value: "DeepL-Auth-Key abc:fx".to_owned(),
      });
      assert_eq!(
         validate_http_request(&no_auth, &[]),
         Err(HostError::PermissionDenied)
      );

      let mut deepl = req(
         HttpFetchMethod::Post,
         "https://api-free.deepl.com/v2/translate",
      );
      deepl.headers.push(HttpHeader {
         name:  "Authorization".to_owned(),
         value: "DeepL-Auth-Key 12345678-1234-1234-1234-1234567890ab:fx".to_owned(),
      });
      deepl.body = Some(br#"{"text":["hi"],"target_lang":"EN"}"#.to_vec());
      let ok = validate_http_request(&deepl, &[]).unwrap();
      assert_eq!(ok.headers[0].name, "authorization");
      assert!(!format!("{ok:?}").contains("12345678-1234"));
      assert!(format!("{ok:?}").contains("<redacted>"));

      // Discord user token shape rejected even on allow_auth_header hosts.
      // base64("123456789012345678") = "MTIzNDU2Nzg5MDEyMzQ1Njc4"
      let fake_discord_tok = format!(
         "{}.{}.{}",
         "MTIzNDU2Nzg5MDEyMzQ1Njc4", "GaBcDe", "abcdefghijklmnopqrstuvwxyz1234"
      );
      assert!(looks_like_discord_token(&fake_discord_tok));
      assert!(looks_like_discord_token(&format!("Bot {fake_discord_tok}")));
      assert!(looks_like_discord_token(&format!("mfa.{}", "a".repeat(60))));
      assert!(!looks_like_discord_token("DeepL-Auth-Key abcdef:fx"));
      let mut leak = req(HttpFetchMethod::Post, "https://api.deepl.com/v2/translate");
      leak.headers.push(HttpHeader {
         name:  "authorization".to_owned(),
         value: format!("Bearer {fake_discord_tok}"),
      });
      assert_eq!(
         validate_http_request(&leak, &[]),
         Err(HostError::InvalidArgument)
      );

      // Body rejected on GET/DELETE and capped at 64 KiB on POST.
      let mut get_body = req(HttpFetchMethod::Get, "https://pronoundb.org/api/v2/lookup");
      get_body.body = Some(vec![1]);
      assert_eq!(
         validate_http_request(&get_body, &[]),
         Err(HostError::InvalidArgument)
      );

      let mut big_post = req(
         HttpFetchMethod::Post,
         "https://api-free.deepl.com/v2/translate",
      );
      big_post.body = Some(vec![b'a'; MAX_HTTP_REQUEST_BODY_BYTES + 1]);
      assert_eq!(
         validate_http_request(&big_post, &[]),
         Err(HostError::LimitExceeded)
      );

      let mut max_post = req(
         HttpFetchMethod::Post,
         "https://api-free.deepl.com/v2/translate",
      );
      max_post.body = Some(vec![b'a'; MAX_HTTP_REQUEST_BODY_BYTES]);
      assert!(validate_http_request(&max_post, &[]).is_ok());

      // Custom rule never overrides Discord domain ban or IP literals.
      let evil_custom = CustomHttpHostRule {
         host:              "discord.com".to_owned(),
         path_prefixes:     Vec::new(),
         allowed_methods:   HTTP_METHODS_ALL,
         allow_auth_header: true,
      };
      assert!(validate_custom_http_host_rule(&evil_custom).is_err());
      assert!(!is_allowed_http_url(
         "https://discord.com/api/v9/users/@me",
         &[evil_custom]
      ));

      let libre = CustomHttpHostRule {
         host:              "libretranslate.example.org".to_owned(),
         path_prefixes:     vec!["/translate".to_owned()],
         allowed_methods:   HTTP_METHOD_POST,
         allow_auth_header: false,
      };
      assert!(validate_custom_http_host_rule(&libre).is_ok());
      assert!(is_allowed_http_url(
         "https://libretranslate.example.org/translate",
         std::slice::from_ref(&libre)
      ));
      assert!(!is_allowed_http_url(
         "https://libretranslate.example.org/other",
         &[libre]
      ));

      // TokenBucket: 10 req/min (1 / 6 s), burst 4.
      let mut bucket = new_http_rate_limiter();
      for _ in 0..4 {
         assert!(bucket.try_acquire(0));
      }
      assert!(!bucket.try_acquire(0));
      assert!(!bucket.try_acquire(5_999));
      assert!(bucket.try_acquire(6_000));
      assert!(!bucket.try_acquire(6_000));
      assert!(bucket.try_acquire(24_000));
   }
}
