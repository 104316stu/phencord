//! Structural user-name matcher for `IrcColors`.

#![forbid(unsafe_code)]

use phencord_sdk::{TextContext, UiTextSnapshot};

/// GPUI component name around a member list Nitro display-name style.
pub(crate) const DISPLAY_NAME_COMPONENT: &str =
    "discord_desktop_base::features_ui::display_name::DisplayName";

/// Where a user name sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameIn {
    /// Message header (cozy or compact), thread-card last author, or slash-command invoker.
    Chat(Option<u64>),
    /// Reply preview author (carrying the enclosing channel id, if known).
    Reply(Option<u64>),
    /// Member list row (regular or Nitro `DisplayName`).
    MemberList,
}

/// Name string to hash for deterministic IRC color assignment.
///
/// Strips one leading `@` only when Discord prepended it for a reply mention (`strip_reply_at`).
pub fn hash_name(place: NameIn, text: &str, strip_reply_at: bool) -> &str {
    match place {
        NameIn::Reply(_) if strip_reply_at => text.strip_prefix('@').unwrap_or(text),
        NameIn::Reply(_) | NameIn::Chat(_) | NameIn::MemberList => text,
    }
}

/// Parses a leading non-zero `u64` segment after `prefix` (`"message-row-123-0"` -> `Some(123)`).
pub fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
    let rest = s.strip_prefix(prefix)?;
    let head = rest.split(['-', '.']).next()?;
    if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    head.parse::<u64>().ok().filter(|&n| n != 0)
}

/// Extracts an enclosing channel id from a `UiTextSnapshot::id_path` when encoded by the host.
pub fn channel_id_from_path(id_path: &[String]) -> Option<u64> {
    for (idx, seg) in id_path.iter().enumerate().rev() {
        if let Some(id) = parse_prefixed_u64(seg, "chat-rows-")
            .or_else(|| parse_prefixed_u64(seg, "chat-rows#"))
            .or_else(|| parse_prefixed_u64(seg, "chat-rows:"))
        {
            return Some(id);
        }
        // Fallback when `ElementId::NamedInteger("chat-rows", id)` is split across adjacent segments.
        if seg == "chat-rows" {
            if let Some(next) = id_path.get(idx + 1) {
                if (17..=22).contains(&next.len()) && next.bytes().all(|b| b.is_ascii_digit()) {
                    if let Some(id) = next.parse::<u64>().ok().filter(|&n| n != 0) {
                        return Some(id);
                    }
                }
            }
        }
    }
    None
}

/// Classifies a WIT v0.2 [`UiTextSnapshot`] using host-provided [`TextContext`] plus `2.0.101686`
/// `id_path` guards (`message-row-`, `message-header-`, `message-author-`, `member-row-`, legacy
/// `msg` / `member`).
pub fn match_ui_text_snapshot(snap: &UiTextSnapshot) -> Option<NameIn> {
    if snap.text.trim().is_empty() {
        return None;
    }
    let last = snap.id_path.last().map(String::as_str);
    match snap.context {
        TextContext::MessageAuthor => {
            if is_disallowed_chat_tail(last) {
                return None;
            }
            Some(NameIn::Chat(channel_id_from_path(&snap.id_path)))
        }
        TextContext::ReplyAuthor => Some(NameIn::Reply(channel_id_from_path(&snap.id_path))),
        TextContext::MemberList => {
            if is_disallowed_member_tail(&snap.id_path) {
                return None;
            }
            Some(NameIn::MemberList)
        }
        TextContext::Unknown => match_unknown_id_path(snap),
        TextContext::TypingBar
        | TextContext::RolePill
        | TextContext::ProfileHeader
        | TextContext::ChannelName => None,
    }
}

fn is_disallowed_chat_tail(last: Option<&str>) -> bool {
    matches!(last, Some("{}/text" | "{}/word/{}/{}"))
        || last.is_some_and(|s| s.starts_with("embed-") || s.starts_with("component-"))
}

fn is_disallowed_member_tail(id_path: &[String]) -> bool {
    let Some(last) = id_path.last().map(String::as_str) else {
        return false;
    };
    if last == "el" {
        return true;
    }
    if last == "name" {
        return id_path.iter().rev().nth(1).map(String::as_str) != Some(DISPLAY_NAME_COMPONENT);
    }
    false
}

fn is_member_segment(seg: &str) -> bool {
    seg == "member"
        || seg == "member-row"
        || (seg.starts_with("member-row-") && !seg.starts_with("member-row-host-"))
}

fn match_unknown_id_path(snap: &UiTextSnapshot) -> Option<NameIn> {
    let has_message_scope = snap.id_path.iter().any(|s| {
        s == "msg"
            || s == "message-row"
            || s.starts_with("message-row-")
            || s == "message-header"
            || s.starts_with("message-header-")
            || s.starts_with("message-author-")
            || s.starts_with("reply-name-")
    });
    let has_member_scope = snap.id_path.iter().any(|s| is_member_segment(s));
    let last = snap.id_path.last().map(String::as_str)?;
    if has_message_scope && last.starts_with("message-author-") {
        return Some(NameIn::Chat(channel_id_from_path(&snap.id_path)));
    }
    if has_message_scope && last.starts_with("reply-name-") {
        return Some(NameIn::Reply(channel_id_from_path(&snap.id_path)));
    }
    if has_member_scope && last.starts_with("member-styled-name-") {
        return Some(NameIn::MemberList);
    }
    if has_member_scope && last == "name" && !is_disallowed_member_tail(&snap.id_path) {
        return snap
            .id_path
            .iter()
            .rev()
            .skip(2)
            .take(4)
            .any(|p| is_member_segment(p))
            .then_some(NameIn::MemberList);
    }
    None
}
