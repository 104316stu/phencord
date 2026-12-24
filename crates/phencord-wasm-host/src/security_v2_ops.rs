//! ABI v2 REST route/blacklist, filename sanitizer, loopback notifier, UI op,
//! and timer guards.

#![forbid(unsafe_code)]

use phencord_sdk::{
   types::HostError,
   types_v2_rest::{
      RestRoute,
      UploadFilenamePolicy,
   },
   types_v2_system::LocalOverlayRequest,
   types_v2_ui::{
      UiBoxSpec,
      UiElement,
      UiLeafElement,
      UiOp,
      UiTextOp,
   },
};

/// A group DM has at most 10 members.
pub const MAX_RING_RECIPIENTS: usize = 10;
pub const MAX_UI_TARGETS: usize = 32;
pub const MAX_UI_TEXT_SCOPES: usize = 16;
pub const MAX_UI_PARENT_DEPTH: u8 = 4;
pub const MAX_UI_ANCESTORS: usize = 16;
pub const MAX_UI_OPS_PER_NODE: usize = 16;
/// A frame that draws the whole window has all messages, members and channels
/// on screen in it, with a few operations each.
pub const MAX_UI_OPS_PER_FRAME: usize = 4096;
pub const MAX_UI_BOX_CHILDREN: usize = 16;
pub const MAX_UI_TEXT_OPS: usize = 64;
pub const MAX_UI_TEXT_BYTES: usize = 4 * 1024;
pub const MAX_UI_ELEMENT_TEXT_BYTES: usize = 512;
pub const MAX_MENU_KINDS: usize = 4;
pub const MAX_DYNAMIC_MENU_ITEMS: usize = 16;
pub const MAX_MENU_LABEL_BYTES: usize = 128;
pub const MAX_MENU_SUBLABEL_BYTES: usize = 256;
pub const MAX_REST_INTERCEPT_CLASSES: usize = 4;
pub const MAX_UPLOAD_FILENAME_BYTES: usize = 128;
pub const MAX_EMOJI_SEGMENT_BYTES: usize = 64;
pub const MAX_TYPING_EXCLUDED_CHANNELS: usize = 256;
pub const MIN_IDLE_TIMEOUT_MS: u64 = 60_000;
pub const MAX_IDLE_TIMEOUT_MS: u64 = 86_400_000;
pub const MIN_QUICK_REACTION_COUNT: u32 = 0;
pub const MAX_QUICK_REACTION_COUNT: u32 = 42;
pub const MIN_TIMER_INTERVAL_MS: u64 = 1_000;
pub const MAX_TIMER_INTERVAL_MS: u64 = 86_400_000;
pub const MAX_TIMERS_PER_PLUGIN: usize = 4;
pub const MIN_LOOPBACK_PORT: u16 = 1_024;
pub const MAX_OVERLAY_PAYLOAD_BYTES: usize = 16 * 1024;

const WINDOWS_RESERVED_DEVICES: &[&str] = &[
   "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
   "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const BLACKLISTED_FIRST_SEGMENTS: &[&str] = &[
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

const BLACKLISTED_ANY_SEGMENTS: &[&str] = &[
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

/// Validates a Discord numeric snowflake ID (`17..=22` ASCII digits parsing as
/// non-zero `u64`).
pub fn is_valid_snowflake(id: &str) -> bool {
   (17..=22).contains(&id.len())
      && id.bytes().all(|b| b.is_ascii_digit())
      && id.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Validates an emoji path segment before host URL-encoding (`1..=64` B, no
/// separators/traversal).
pub fn is_valid_emoji_segment(emoji: &str) -> bool {
   !emoji.is_empty()
      && emoji.len() <= MAX_EMOJI_SEGMENT_BYTES
      && !emoji.contains("..")
      && !emoji
         .bytes()
         .any(|b| b <= 0x1F || b == 0x7F || matches!(b, b'/' | b'\\' | b'?' | b'#' | b'%'))
}

/// Percent-decodes `%XX` ASCII bytes in `raw`, returning `None` on malformed or
/// dangerous escapes.
fn percent_decode_path(raw: &str) -> Option<String> {
   let bytes = raw.as_bytes();
   let mut out = Vec::with_capacity(bytes.len());
   let mut i = 0;
   while i < bytes.len() {
      if bytes[i] != b'%' {
         out.push(bytes[i]);
         i += 1;
         continue;
      }
      let hi = *bytes.get(i + 1)?;
      let lo = *bytes.get(i + 2)?;
      let val = (hex_val(hi)? << 4) | hex_val(lo)?;
      // Reject encoded controls, slash, backslash, percent (double-encoding),
      // or `@`.
      if val <= 0x20 || val == 0x7F || matches!(val, b'/' | b'\\' | b'%' | b'@') {
         return None;
      }
      out.push(val.to_ascii_lowercase());
      i += 3;
   }
   String::from_utf8(out).ok()
}

fn hex_val(b: u8) -> Option<u8> {
   match b {
      b'0'..=b'9' => Some(b - b'0'),
      b'a'..=b'f' => Some(b - b'a' + 10),
      b'A'..=b'F' => Some(b - b'A' + 10),
      _ => None,
   }
}

/// Defense-in-depth blacklist check for Discord REST paths (case-insensitive,
/// percent-decode & traversal safe).
pub fn is_blacklisted_rest_path(path: &str) -> bool {
   if path.is_empty()
      || path.len() > 2_048
      || path
         .bytes()
         .any(|b| !(0x21..=0x7E).contains(&b) || b == b'\\')
   {
      return true;
   }
   let raw_path = path.split(['?', '#']).next().unwrap_or("");
   if !raw_path.starts_with('/') || raw_path.contains("//") {
      return true;
   }
   let lower_raw = raw_path.to_ascii_lowercase();
   let Some(decoded) = percent_decode_path(&lower_raw) else {
      return true;
   };
   let mut segments: Vec<&str> = decoded.split('/').skip(1).collect();
   if segments
      .iter()
      .any(|s| s.is_empty() || *s == "." || *s == "..")
   {
      return true;
   }
   if segments.len() >= 2
      && segments[0] == "api"
      && segments[1].len() >= 2
      && segments[1].starts_with('v')
      && segments[1][1..].bytes().all(|b| b.is_ascii_digit())
   {
      segments.drain(0..2);
   }
   let Some(&first) = segments.first() else {
      return true;
   };
   if BLACKLISTED_FIRST_SEGMENTS.contains(&first) {
      return true;
   }
   if segments.len() >= 2 && first == "users" && segments[1] == "@me" {
      return true;
   }
   if segments.len() >= 3 && first == "applications" && segments[2] == "tokens" {
      return true;
   }
   segments
      .iter()
      .any(|s| BLACKLISTED_ANY_SEGMENTS.contains(s))
}

/// Validates and normalizes a closed `RestRoute`, clamping reaction pagination
/// limits to `1..=100`.
pub fn validate_rest_route(route: &RestRoute) -> Result<RestRoute, HostError> {
   match route {
      RestRoute::GetReactions(r) => {
         if !is_valid_snowflake(&r.channel_id)
            || !is_valid_snowflake(&r.message_id)
            || !is_valid_emoji_segment(&r.emoji)
         {
            return Err(HostError::InvalidArgument);
         }
         let mut normalized = r.clone();
         normalized.limit = normalized.limit.clamp(1, 100);
         Ok(RestRoute::GetReactions(normalized))
      },
      RestRoute::GetAuthSessions => Ok(RestRoute::GetAuthSessions),
      RestRoute::GetMessage(m) => {
         if !is_valid_snowflake(&m.channel_id) || !is_valid_snowflake(&m.message_id) {
            return Err(HostError::InvalidArgument);
         }
         Ok(RestRoute::GetMessage(m.clone()))
      },
      RestRoute::PatchMessageEmbeds(p) => {
         if !is_valid_snowflake(&p.channel_id) || !is_valid_snowflake(&p.message_id) {
            return Err(HostError::InvalidArgument);
         }
         Ok(RestRoute::PatchMessageEmbeds(p.clone()))
      },
      RestRoute::PatchGuildSettings(g) => {
         if !is_valid_snowflake(&g.guild_id) {
            return Err(HostError::InvalidArgument);
         }
         Ok(RestRoute::PatchGuildSettings(g.clone()))
      },
      RestRoute::GetUser(uid) => {
         if !is_valid_snowflake(uid) {
            return Err(HostError::InvalidArgument);
         }
         Ok(RestRoute::GetUser(uid.clone()))
      },
      RestRoute::GetUserProfile(uid, gid) => {
         if !is_valid_snowflake(uid) || gid.as_deref().is_some_and(|g| !is_valid_snowflake(g)) {
            return Err(HostError::InvalidArgument);
         }
         Ok(RestRoute::GetUserProfile(uid.clone(), gid.clone()))
      },
      RestRoute::ListFriendInvites => Ok(RestRoute::ListFriendInvites),
      RestRoute::CreateFriendInvite => Ok(RestRoute::CreateFriendInvite),
      RestRoute::RevokeFriendInvite(code) => {
         if !crate::security_v2_wave3::is_valid_friend_invite_code(code) {
            return Err(HostError::InvalidArgument);
         }
         Ok(RestRoute::RevokeFriendInvite(code.clone()))
      },
      RestRoute::PutGuildIncidents(gid, inv, dms) => {
         if !is_valid_snowflake(gid)
            || inv
               .as_deref()
               .is_some_and(|ts| !crate::security_v2_wave3::is_valid_iso_timestamp(ts))
            || dms
               .as_deref()
               .is_some_and(|ts| !crate::security_v2_wave3::is_valid_iso_timestamp(ts))
         {
            return Err(HostError::InvalidArgument);
         }
         Ok(RestRoute::PutGuildIncidents(
            gid.clone(),
            inv.clone(),
            dms.clone(),
         ))
      },
      RestRoute::GreetChannel(cid, sid, reply) => {
         if !is_valid_snowflake(cid)
            || !is_valid_snowflake(sid)
            || reply.as_deref().is_some_and(|r| !is_valid_snowflake(r))
         {
            return Err(HostError::InvalidArgument);
         }
         Ok(RestRoute::GreetChannel(
            cid.clone(),
            sid.clone(),
            reply.clone(),
         ))
      },
      RestRoute::RingCall(cid, recipients) => {
         if !is_valid_snowflake(cid)
            || !(1..=MAX_RING_RECIPIENTS).contains(&recipients.len())
            || !recipients.iter().all(|uid| is_valid_snowflake(uid))
         {
            return Err(HostError::InvalidArgument);
         }
         Ok(RestRoute::RingCall(cid.clone(), recipients.clone()))
      },
   }
}

/// Sanitizes a guest-supplied upload filename (strips separators,
/// Windows-forbidden chars, C0/C1/BiDi, reserved devices).
pub fn sanitize_upload_filename(raw: &str) -> Option<String> {
   let mut cleaned = String::with_capacity(raw.len().min(MAX_UPLOAD_FILENAME_BYTES));
   for ch in raw.chars() {
      let code = ch as u32;
      let is_ctrl = code <= 0x1F || (0x7F..=0x9F).contains(&code);
      let is_bidi = matches!(
          code,
          0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
      );
      let is_forbidden = matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
      if is_ctrl || is_bidi || is_forbidden {
         continue;
      }
      if cleaned.len() + ch.len_utf8() > MAX_UPLOAD_FILENAME_BYTES {
         break;
      }
      cleaned.push(ch);
   }
   let trimmed = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace());
   if trimmed.is_empty() || trimmed.contains("..") {
      return None;
   }
   let stem = trimmed.split('.').next().unwrap_or(trimmed).trim_end();
   let upper = stem.to_ascii_uppercase();
   if WINDOWS_RESERVED_DEVICES.contains(&upper.as_str()) {
      return None;
   }
   Some(trimmed.to_owned())
}

/// Validates and normalizes a push-based upload filename policy, rejecting
/// traversal/BiDi names.
pub fn validate_upload_filename_policy(
   policy: &UploadFilenamePolicy,
) -> Result<UploadFilenamePolicy, HostError> {
   if policy.name_length == 0 || usize::from(policy.name_length) > MAX_UPLOAD_FILENAME_BYTES {
      return Err(HostError::InvalidArgument);
   }
   let mut normalized = policy.clone();
   if !policy.consistent_name.is_empty() {
      let sanitized =
         sanitize_upload_filename(&policy.consistent_name).ok_or(HostError::InvalidArgument)?;
      if sanitized != policy.consistent_name {
         return Err(HostError::InvalidArgument);
      }
      normalized.consistent_name = sanitized;
   }
   Ok(normalized)
}

/// Validates a loopback-only local overlay notification request (no hostname/IP
/// accepted).
pub fn validate_local_overlay_request(req: &LocalOverlayRequest) -> Result<(), HostError> {
   if req.port < MIN_LOOPBACK_PORT {
      return Err(HostError::InvalidArgument);
   }
   if req.payload_json.len() > MAX_OVERLAY_PAYLOAD_BYTES {
      return Err(HostError::LimitExceeded);
   }
   let parsed: serde_json::Value =
      serde_json::from_str(&req.payload_json).map_err(|_| HostError::InvalidArgument)?;
   if !parsed.is_object() && !parsed.is_array() {
      return Err(HostError::InvalidArgument);
   }
   Ok(())
}

/// Validates and bounds `on-ui` mutation ops (`<= 16/node`, `<= 4096/frame`,
/// mouse grant gated).
pub fn validate_and_bound_ui_ops(
   ops: Vec<UiOp>,
   allow_mouse: bool,
   frame_ops_used: &mut usize,
) -> Result<Vec<UiOp>, HostError> {
   if ops.len() > MAX_UI_OPS_PER_NODE {
      return Err(HostError::LimitExceeded);
   }
   let remaining = MAX_UI_OPS_PER_FRAME.saturating_sub(*frame_ops_used);
   if ops.len() > remaining {
      return Err(HostError::LimitExceeded);
   }
   for op in &ops {
      match op {
         UiOp::Hide | UiOp::RemoveChild(_) => {},
         UiOp::PushElement(el) => validate_ui_element(el)?,
         UiOp::InsertElement(ins) => validate_ui_element(&ins.element)?,
         UiOp::AttachClick(b) | UiOp::AttachMouseDown(b) | UiOp::AttachRightClick(b) => {
            if !allow_mouse {
               return Err(HostError::PermissionDenied);
            }
            crate::security_v2_validate::validate_ui_action_binding(
               &b.action_id,
               b.target_id.as_deref(),
               b.payload_json.as_deref(),
            )?;
         },
      }
   }
   *frame_ops_used = frame_ops_used.saturating_add(ops.len());
   Ok(ops)
}

fn validate_ui_element(el: &UiElement) -> Result<(), HostError> {
   match el {
      UiElement::Leaf(leaf) => validate_ui_leaf(leaf),
      UiElement::Row(b) | UiElement::Column(b) => validate_ui_box(b),
   }
}

fn validate_ui_box(b: &UiBoxSpec) -> Result<(), HostError> {
   if b.children.len() > MAX_UI_BOX_CHILDREN {
      return Err(HostError::LimitExceeded);
   }
   crate::security_v2_validate::validate_opt_dim(b.gap_px)?;
   crate::security_v2_validate::validate_opt_dim(b.padding_px)?;
   for child in &b.children {
      validate_ui_leaf(child)?;
   }
   Ok(())
}

fn validate_ui_leaf(leaf: &UiLeafElement) -> Result<(), HostError> {
   use crate::security_v2_validate::{
      validate_opt_color,
      validate_opt_dim,
      validate_ui_action_binding,
   };
   match leaf {
      UiLeafElement::Text(t) => {
         check_elem_text(&t.text, t.tooltip.as_deref())?;
         validate_opt_color(t.color.as_ref())?;
         validate_opt_dim(t.font_size_px)
      },
      UiLeafElement::Icon(i) => {
         check_elem_text(&i.icon_name, i.tooltip.as_deref())?;
         validate_opt_color(i.color.as_ref())?;
         validate_opt_dim(i.size_px)
      },
      UiLeafElement::IconButton(b) => {
         check_elem_text(&b.icon_name, b.tooltip.as_deref())?;
         validate_opt_color(b.color.as_ref())?;
         validate_ui_action_binding(
            &b.action_id,
            b.target_id.as_deref(),
            b.payload_json.as_deref(),
         )
      },
      UiLeafElement::Button(b) => {
         check_elem_text(&b.label, b.tooltip.as_deref())?;
         validate_ui_action_binding(
            &b.action_id,
            b.target_id.as_deref(),
            b.payload_json.as_deref(),
         )
      },
   }
}

fn check_elem_text(text: &str, tooltip: Option<&str>) -> Result<(), HostError> {
   if text.len() > MAX_UI_ELEMENT_TEXT_BYTES {
      return Err(HostError::LimitExceeded);
   }
   if let Some(tip) = tooltip {
      if tip.len() > MAX_UI_ELEMENT_TEXT_BYTES {
         return Err(HostError::LimitExceeded);
      }
   }
   Ok(())
}

/// Validates and bounds `on-ui-text` ops (`<= 64` ops per text snapshot,
/// bounded semantic tokens).
pub fn validate_and_bound_ui_text_ops(ops: Vec<UiTextOp>) -> Result<Vec<UiTextOp>, HostError> {
   if ops.len() > MAX_UI_TEXT_OPS {
      return Err(HostError::LimitExceeded);
   }
   let mut out = Vec::with_capacity(ops.len());
   for op in ops {
      match op {
         UiTextOp::SetColor(c) => {
            crate::security_v2_validate::validate_opt_color(Some(&c))?;
            out.push(UiTextOp::SetColor(c));
         },
         UiTextOp::SetRunColor(r) => {
            crate::security_v2_validate::validate_opt_color(Some(&r.color))?;
            out.push(UiTextOp::SetRunColor(r));
         },
         UiTextOp::SetText(s) => {
            let mut end = s.len().min(MAX_UI_ELEMENT_TEXT_BYTES);
            while end > 0 && !s.is_char_boundary(end) {
               end -= 1;
            }
            let clamped = s[..end].to_owned();
            if crate::security_v2::has_ctrl_or_bidi(&clamped) {
               return Err(HostError::InvalidArgument);
            }
            out.push(UiTextOp::SetText(clamped));
         },
      }
   }
   Ok(out)
}
