//! Bounded zero-DOM JSON decoders and invite code validation for `FriendInvites`.

#![forbid(unsafe_code)]

use std::fmt;

use serde::de::{IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

pub const MAX_INVITE_CODE_LEN: usize = 32;
pub const MAX_PARSED_INVITES: usize = 32;

/// Validates a Discord friend-invite code (`[A-Za-z0-9_-]{1,32}`).
pub(crate) fn is_valid_invite_code(code: &str) -> bool {
    (1..=MAX_INVITE_CODE_LEN).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Minimal outgoing message payload (unknown fields are skipped without DOM allocation).
#[derive(Debug, Default, Deserialize)]
pub(crate) struct OutgoingMessagePayload {
    #[serde(default)]
    pub(crate) content: Option<String>,
}

/// Minimal friend-invite object returned by `/users/@me/invites`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub(crate) struct FriendInvite {
    #[serde(default)]
    pub(crate) code: Option<String>,
    #[serde(default)]
    pub(crate) uses: Option<u64>,
    #[serde(default)]
    pub(crate) max_uses: Option<u64>,
}

/// Parses a single invite object from `POST /users/@me/invites`.
pub(crate) fn parse_invite_object(raw: &str) -> Option<FriendInvite> {
    let invite: FriendInvite = serde_json::from_str(raw).ok()?;
    let code = invite.code.as_deref()?;
    if !is_valid_invite_code(code) {
        return None;
    }
    Some(invite)
}

/// Parses up to [`MAX_PARSED_INVITES`] valid invite entries from `GET /users/@me/invites`.
pub(crate) fn parse_invite_list(raw: &str) -> Vec<FriendInvite> {
    struct InviteListVisitor;

    impl<'de> Visitor<'de> for InviteListVisitor {
        type Value = Vec<FriendInvite>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON array of friend invite objects")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while out.len() < MAX_PARSED_INVITES {
                let Some(maybe_inv) = seq.next_element::<Option<FriendInvite>>()? else {
                    return Ok(out);
                };
                if let Some(inv) = maybe_inv {
                    if inv.code.as_deref().is_some_and(is_valid_invite_code) {
                        out.push(inv);
                    }
                }
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }

    let mut de = serde_json::Deserializer::from_str(raw);
    de.deserialize_seq(InviteListVisitor).unwrap_or_default()
}

/// Parses a Discord friend-invite slash command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FriendInviteCmd {
    Create,
    List,
    RevokeAll,
    RevokeOne(String),
    InvalidCode,
}

fn match_command_prefix<'a>(trimmed: &'a str, prefix: &str) -> Option<&'a str> {
    if trimmed.len() < prefix.len() {
        return None;
    }
    if !trimmed.is_char_boundary(prefix.len()) {
        return None;
    }
    let (head, rest) = trimmed.split_at(prefix.len());
    if !head.eq_ignore_ascii_case(prefix) {
        return None;
    }
    if rest.is_empty() || rest.starts_with(char::is_whitespace) {
        Some(rest.trim())
    } else {
        None
    }
}

pub(crate) fn parse_command(content: &str) -> Option<FriendInviteCmd> {
    let trimmed = content.trim();
    if let Some(rest) = match_command_prefix(trimmed, "/create friend invite") {
        return rest.is_empty().then_some(FriendInviteCmd::Create);
    }
    if let Some(rest) = match_command_prefix(trimmed, "/view friend invites") {
        return rest.is_empty().then_some(FriendInviteCmd::List);
    }
    if let Some(rest) = match_command_prefix(trimmed, "/revoke friend invites") {
        return Some(parse_revoke_arg(rest));
    }
    if let Some(rest) = match_command_prefix(trimmed, "/revoke friend invite") {
        return Some(parse_revoke_arg(rest));
    }
    if let Some(rest) = match_command_prefix(trimmed, "/friendinvite") {
        if rest.is_empty() || rest.eq_ignore_ascii_case("create") {
            return Some(FriendInviteCmd::Create);
        }
        if rest.eq_ignore_ascii_case("view") || rest.eq_ignore_ascii_case("list") {
            return Some(FriendInviteCmd::List);
        }
        if let Some(sub) = match_command_prefix(rest, "revoke") {
            return Some(parse_revoke_arg(sub));
        }
    }
    None
}

fn parse_revoke_arg(arg: &str) -> FriendInviteCmd {
    if arg.is_empty() {
        return FriendInviteCmd::RevokeAll;
    }
    let first = arg.split_whitespace().next().unwrap_or("");
    let cleaned = first
        .strip_prefix("https://discord.gg/")
        .or_else(|| first.strip_prefix("http://discord.gg/"))
        .or_else(|| first.strip_prefix("discord.gg/"))
        .unwrap_or(first);
    if is_valid_invite_code(cleaned) && arg.split_whitespace().count() == 1 {
        FriendInviteCmd::RevokeOne(cleaned.to_owned())
    } else {
        FriendInviteCmd::InvalidCode
    }
}

pub(crate) fn clamp_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}
