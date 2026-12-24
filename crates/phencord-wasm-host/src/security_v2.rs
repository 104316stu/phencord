//! ABI v2 URL scheme, SSRF, Discord CDN attachment, and confirm-policy security
//! guards.

#![forbid(unsafe_code)]

use std::net::{
   Ipv4Addr,
   Ipv6Addr,
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      HostError,
   },
   types_v2::{
      UrlConfirmPolicy,
      UrlConfirmPrompt,
      UrlVerdict,
   },
   types_v2_rest::StoreSnapshotEntry,
};

use crate::limits::{
   BUDGET_EVENT,
   CallBudget,
};

/// Budget for `guest-urls::evaluate-open-url`, menus, mouse, and composer
/// callbacks.
pub const BUDGET_V2_EVENT: CallBudget = CallBudget {
   fuel:        500_000,
   epoch_ticks: 5,
};
/// Budget for `guest-async::on-rest-response` (matches Blueprint Section 3.3).
pub const BUDGET_V2_REST: CallBudget = CallBudget {
   fuel:        2_000_000,
   epoch_ticks: 15,
};
/// Budget for rest-intercept, attachment, store-read, and timer callbacks.
pub const BUDGET_V2_ASYNC: CallBudget = CallBudget {
   fuel:        1_000_000,
   epoch_ticks: 10,
};
/// Budget for large `READY` / `GUILD_CREATE` gateway payloads decoded in
/// Pulley64.
pub const BUDGET_GATEWAY_READY: CallBudget = CallBudget {
   fuel:        20_000_000,
   epoch_ticks: 30,
};
/// Budget for attachment and public HTTPS response callbacks (matches
/// `BUDGET_GATEWAY_READY`).
pub const BUDGET_V2_ATTACHMENT: CallBudget = CallBudget {
   fuel:        20_000_000,
   epoch_ticks: 30,
};
/// Budget for frame-bound `guest-ui-tap::{on-ui,on-ui-text}` callbacks.
pub const BUDGET_UI_FRAME: CallBudget = CallBudget {
   fuel:        250_000,
   epoch_ticks: 2,
};

/// Budget for `event`: every plugin that takes it parses all of its payload.
/// `GUILD_DELETE` is short, and has plugins go over everything they know.
pub fn gateway_event_budget(event: &GatewayEvent) -> CallBudget {
   let base = match event.name.as_str() {
      "READY" | "READY_SUPPLEMENTAL" | "GUILD_CREATE" | "GUILD_DELETE" => BUDGET_GATEWAY_READY,
      _ => BUDGET_EVENT,
   };
   base.reading(event.payload_json.len())
}

/// Budget for `guest-async::on-store-response`: the plugin parses every
/// snapshot.
pub fn store_response_budget(res: Result<&[StoreSnapshotEntry], HostError>) -> CallBudget {
   let snapshots = res.unwrap_or_default().iter();
   let bytes = snapshots
      .filter_map(|entry| entry.snapshot_json.as_deref())
      .map(str::len)
      .sum();
   BUDGET_V2_ASYNC.reading(bytes)
}

pub const MAX_URL_BYTES: usize = 2_048;
pub const MAX_LISTENBRAINZ_URL_BYTES: usize = 256;
pub const MAX_TRUSTED_DOMAINS: usize = 128;
pub const MAX_ATTACHMENT_BYTES: usize = 512 * 1024;
pub const MAX_REST_INTERCEPT_BODY_BYTES: usize = 256 * 1024;
pub const MAX_COMPOSER_INSERT_BYTES: usize = 4 * 1024;
pub const MAX_CLIPBOARD_BYTES: usize = 256 * 1024;
pub const MAX_PANEL_SNAPSHOT_BYTES: usize = 32 * 1024;
pub const MAX_PANELS: usize = 4;
pub const MAX_STORE_READ_BATCH: usize = 16;
pub const MAX_IN_FLIGHT_REQUESTS: usize = 8;

/// Immutable host-compiled allowlist of non-HTTPS external application schemes.
pub const ALLOWED_APP_SCHEMES: &[&str] = &[
   "spotify",
   "steam",
   "epicgames",
   "com.epicgames.launcher",
   "tidal",
   "itunes",
   "itmss",
   "applemusic",
   "vscode",
   "vscodium",
   "obsidian",
   "notion",
   "figma",
   "linear",
   "zoommtg",
   "tg",
   "mailto",
];

/// Hard-blocked schemes that can never be rewritten, trusted, or launched.
pub const BLOCKED_URL_SCHEMES: &[&str] = &[
   "file",
   "javascript",
   "data",
   "vbscript",
   "smb",
   "shell",
   "ms-msdt",
   "search-ms",
   "applescript",
];

/// Exact Discord CDN hostnames permitted for `host-rest::fetch-attachment`.
pub const ALLOWED_ATTACHMENT_HOSTS: &[&str] = &["cdn.discordapp.com", "media.discordapp.net"];

/// Parsed ASCII scheme, optional host, and optional port extracted from a URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUrl<'a> {
   pub scheme:       String,
   pub host:         Option<&'a str>,
   pub port:         Option<u16>,
   pub has_userinfo: bool,
}

/// Validates and parses an absolute URL, rejecting control chars, UNC paths,
/// and overlong strings.
pub fn parse_safe_url(raw: &str, max_bytes: usize) -> Result<ParsedUrl<'_>, HostError> {
   if raw.is_empty() || raw.len() > max_bytes {
      return Err(if raw.is_empty() {
         HostError::InvalidArgument
      } else {
         HostError::LimitExceeded
      });
   }
   if raw.bytes().any(|b| b <= 0x1F || b == 0x7F) || raw.contains('\\') || raw.starts_with("//") {
      return Err(HostError::InvalidArgument);
   }
   let Some((raw_scheme, after_scheme)) = raw.split_once(':') else {
      return Err(HostError::InvalidArgument);
   };
   if after_scheme.is_empty()
      || raw_scheme.is_empty()
      || !raw_scheme.bytes().enumerate().all(|(i, b)| {
         if i == 0 {
            b.is_ascii_alphabetic()
         } else {
            b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')
         }
      })
   {
      return Err(HostError::InvalidArgument);
   }
   let scheme = raw_scheme.to_ascii_lowercase();
   if BLOCKED_URL_SCHEMES.contains(&scheme.as_str()) {
      return Err(HostError::InvalidArgument);
   }

   let Some(rest) = after_scheme.strip_prefix("//") else {
      return Ok(ParsedUrl {
         scheme,
         host: None,
         port: None,
         has_userinfo: false,
      });
   };

   let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
   let authority = &rest[..authority_end];
   if authority.is_empty() {
      return Err(HostError::InvalidArgument);
   }

   let (has_userinfo, host_port) = match authority.rsplit_once('@') {
      Some((_, hp)) => (true, hp),
      None => (false, authority),
   };
   if has_userinfo && scheme != "mailto" {
      return Err(HostError::InvalidArgument);
   }
   let (host, port) = parse_host_port(host_port)?;
   Ok(ParsedUrl {
      scheme,
      host: Some(host),
      port,
      has_userinfo,
   })
}

fn parse_host_port(host_port: &str) -> Result<(&str, Option<u16>), HostError> {
   if host_port.is_empty() {
      return Err(HostError::InvalidArgument);
   }
   if let Some(rest) = host_port.strip_prefix('[') {
      let Some((inner, tail)) = rest.split_once(']') else {
         return Err(HostError::InvalidArgument);
      };
      if inner.is_empty() {
         return Err(HostError::InvalidArgument);
      }
      let port = parse_optional_port(tail)?;
      return Ok((inner, port));
   }
   match host_port.split_once(':') {
      Some((host, port_str)) => {
         if host.is_empty() || port_str.contains(':') {
            return Err(HostError::InvalidArgument);
         }
         let port = parse_optional_port(&format!(":{port_str}"))?;
         Ok((host, port))
      },
      None => Ok((host_port, None)),
   }
}

fn parse_optional_port(tail: &str) -> Result<Option<u16>, HostError> {
   if tail.is_empty() {
      return Ok(None);
   }
   let Some(digits) = tail.strip_prefix(':') else {
      return Err(HostError::InvalidArgument);
   };
   if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
      return Err(HostError::InvalidArgument);
   }
   let port = digits
      .parse::<u16>()
      .map_err(|_| HostError::InvalidArgument)?;
   if port == 0 {
      return Err(HostError::InvalidArgument);
   }
   Ok(Some(port))
}

/// Returns `true` when `ipv4` is loopback, RFC1918, link-local, CGNAT, RFC
/// 2544, doc, or reserved.
pub fn is_blocked_ipv4(ip: Ipv4Addr) -> bool {
   let [a, b, c, _] = ip.octets();
   a == 0
      || a == 10
      || a == 127
      || (a == 100 && (64..=127).contains(&b))
      || (a == 169 && b == 254)
      || (a == 172 && (16..=31).contains(&b))
      || (a == 192 && b == 0 && (c == 0 || c == 2))
      || (a == 192 && b == 168)
      || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
      || (a == 203 && b == 0 && c == 113)
      || a >= 224
}

/// Returns `true` when `ipv6` is special-purpose, transition-encoded, or maps
/// to a blocked IPv4.
pub fn is_blocked_ipv6(ip: Ipv6Addr) -> bool {
   if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
      return true;
   }
   let segs = ip.segments();
   let seg0 = segs[0];
   // ULA (fc00::/7), link-local (fe80::/10), deprecated site-local (fec0::/10),
   // 6to4 (2002::/16).
   if (seg0 & 0xFE00) == 0xFC00
      || (seg0 & 0xFFC0) == 0xFE80
      || (seg0 & 0xFFC0) == 0xFEC0
      || seg0 == 0x2002
   {
      return true;
   }
   // Teredo (2001::/32), documentation (2001:db8::/32), benchmarking
   // (2001:2::/48), ORCHIDv2 (2001:20::/28), and discard-only (0100::/64).
   if (seg0 == 0x2001
      && (segs[1] == 0x0000
         || segs[1] == 0x0DB8
         || (segs[1] == 0x0002 && segs[2] == 0x0000)
         || (segs[1] & 0xFFF0) == 0x0020))
      || segs[0..4] == [0x0100, 0, 0, 0]
   {
      return true;
   }
   // NAT64 well-known (64:ff9b::/96) and local-use (64:ff9b:1::/48).
   if seg0 == 0x0064
      && segs[1] == 0xFF9B
      && ((segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0) || segs[2] == 1)
   {
      return true;
   }
   // SIIT IPv4-translated (::ffff:0:0:0/96) and alternate zero-prefix form.
   if (segs[0..4] == [0, 0, 0, 0] && segs[4] == 0xFFFF && segs[5] == 0)
      || (segs[0..5] == [0, 0, 0, 0, 0] && segs[5] == 0xFFFF && segs[6] == 0)
   {
      return true;
   }
   // Covers both IPv4-mapped (::ffff:0:0/96) and deprecated IPv4-compatible
   // (::/96).
   if ip.to_ipv4().is_some_and(is_blocked_ipv4) {
      return true;
   }
   false
}

/// Rejects localhost, `.local`, `.internal`, non-canonical numeric IPv4
/// encodings, and private IPs.
pub fn is_public_hostname(raw_host: &str) -> bool {
   let host = raw_host.trim_end_matches('.').to_ascii_lowercase();
   if host.is_empty()
      || host.len() > 253
      || host == "localhost"
      || host.ends_with(".localhost")
      || host.ends_with(".local")
      || host.ends_with(".internal")
   {
      return false;
   }
   if let Ok(ip6) = host.parse::<Ipv6Addr>() {
      return !is_blocked_ipv6(ip6);
   }
   if let Ok(ip4) = host.parse::<Ipv4Addr>() {
      return !is_blocked_ipv4(ip4);
   }
   if host.contains(':') {
      return false;
   }
   // Require multi-label DNS names to block single-label internal hosts
   // (`metadata`, `redis`, etc.).
   let labels: Vec<&str> = host.split('.').collect();
   if labels.len() < 2 {
      return false;
   }
   if labels.iter().any(|l| {
      l.is_empty()
         || l.len() > 63
         || l.starts_with('-')
         || l.ends_with('-')
         || !l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
   }) {
      return false;
   }
   if let Some(last) = labels.last() {
      let all_digits = last.bytes().all(|b| b.is_ascii_digit());
      let looks_hex = last.starts_with("0x")
         && last.len() > 2
         && last[2..].bytes().all(|b| b.is_ascii_hexdigit());
      if all_digits || looks_hex {
         return false;
      }
   }
   true
}

/// Validates a public `https://` URL with no embedded userinfo and full SSRF blocking.
pub fn validate_public_https_url(raw: &str, max_bytes: usize) -> Result<String, HostError> {
   let parsed = parse_safe_url(raw, max_bytes)?;
   if parsed.scheme != "https" || parsed.has_userinfo {
      return Err(HostError::InvalidArgument);
   }
   let Some(host) = parsed.host else {
      return Err(HostError::InvalidArgument);
   };
   if !is_public_hostname(host) {
      return Err(HostError::InvalidArgument);
   }
   Ok(raw.to_owned())
}

/// Validates an external URL allowed for `open-url` (`https` public host or
/// allowlisted app scheme).
pub fn validate_open_url(raw: &str) -> Result<(), HostError> {
   let parsed = parse_safe_url(raw, MAX_URL_BYTES)?;
   if parsed.scheme == "https" {
      if parsed.has_userinfo {
         return Err(HostError::InvalidArgument);
      }
      let Some(host) = parsed.host else {
         return Err(HostError::InvalidArgument);
      };
      if !is_public_hostname(host) {
         return Err(HostError::InvalidArgument);
      }
      return Ok(());
   }
   if ALLOWED_APP_SCHEMES.contains(&parsed.scheme.as_str()) {
      return Ok(());
   }
   Err(HostError::InvalidArgument)
}

/// Returns `true` if `s` contains ASCII controls, C1 controls, or Unicode BiDi
/// override markers.
pub(crate) fn has_ctrl_or_bidi(s: &str) -> bool {
   s.chars().any(|ch| {
      let code = ch as u32;
      code <= 0x1F
         || (0x7F..=0x9F).contains(&code)
         || matches!(code, 0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069)
   })
}

/// Re-validates a guest `UrlVerdict`, downgrading invalid rewrites or prompts
/// to `Block`.
pub fn validate_url_verdict(verdict: UrlVerdict) -> UrlVerdict {
   match verdict {
      UrlVerdict::Pass => UrlVerdict::Pass,
      UrlVerdict::Block => UrlVerdict::Block,
      UrlVerdict::Rewrite(next) => {
         if validate_open_url(&next).is_ok() {
            UrlVerdict::Rewrite(next)
         } else {
            UrlVerdict::Block
         }
      },
      UrlVerdict::Confirm(prompt) => {
         if validate_open_url(&prompt.proceed_url).is_ok()
            && prompt.title.len() <= 256
            && prompt.body.len() <= 1024
            && !has_ctrl_or_bidi(&prompt.title)
            && !has_ctrl_or_bidi(&prompt.body)
         {
            UrlVerdict::Confirm(UrlConfirmPrompt {
               title:       prompt.title,
               body:        prompt.body,
               proceed_url: prompt.proceed_url,
            })
         } else {
            UrlVerdict::Block
         }
      },
   }
}

/// Validates a push-based `url-confirm-policy` (strict exact lowercase public
/// domain names only).
pub fn validate_url_confirm_policy(policy: &UrlConfirmPolicy) -> Result<(), HostError> {
   if policy.trusted_domains.len() > MAX_TRUSTED_DOMAINS {
      return Err(HostError::LimitExceeded);
   }
   for domain in &policy.trusted_domains {
      if domain != &domain.to_ascii_lowercase()
         || domain.ends_with('.')
         || domain.contains('*')
         || domain.contains('/')
         || domain.contains(':')
         || domain.parse::<Ipv4Addr>().is_ok()
         || domain.parse::<Ipv6Addr>().is_ok()
         || !is_public_hostname(domain)
      {
         return Err(HostError::InvalidArgument);
      }
   }
   Ok(())
}

/// Strict validator for Discord CDN attachment URLs (`https://`, port 443 only, exact CDN hosts).
pub fn is_valid_attachment_url(raw: &str) -> bool {
   let Ok(parsed) = parse_safe_url(raw, MAX_URL_BYTES) else {
      return false;
   };
   if parsed.scheme != "https" || parsed.has_userinfo {
      return false;
   }
   if matches!(parsed.port, Some(p) if p != 443) {
      return false;
   }
   let Some(host) = parsed.host else {
      return false;
   };
   let lower = host.to_ascii_lowercase();
   ALLOWED_ATTACHMENT_HOSTS.contains(&lower.as_str()) && is_public_hostname(&lower)
}

/// Validates a ListenBrainz API base URL (`https://`, public host, no credentials, `<= 256 B`).
pub fn validate_listenbrainz_base(raw: &str) -> Result<Option<String>, HostError> {
   let trimmed = raw.trim();
   if trimmed.is_empty() {
      return Ok(None);
   }
   let validated = validate_public_https_url(trimmed, MAX_LISTENBRAINZ_URL_BYTES)?;
   Ok(Some(validated.trim_end_matches('/').to_owned()))
}
