//! UI anchor target selectors and user-ID resolution helpers for `EditUsers`.

#![forbid(unsafe_code)]

use phencord_sdk::{UiLeafTarget, UiTarget};

use crate::cache::UserIdentityCache;
use crate::store::is_valid_snowflake;

/// Layout targets where custom local override names/tags are displayed.
/// Registers a single non-overlapping message anchor (`username-badges-`) to avoid duplicates.
pub fn edit_users_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "username-badges-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "member-row-".to_owned(),
        )),
    ]
}

/// Text scopes used to tint and rename overridden usernames in chat, member list, and replies.
pub fn edit_users_text_scopes() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "message-row-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("message-row".to_owned())),
        UiTarget::Leaf(UiLeafTarget::Id("msg".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "member-row-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("member-row".to_owned())),
        UiTarget::Leaf(UiLeafTarget::Id("member".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "reply-bar-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("reply-bar".to_owned())),
    ]
}

fn parse_prefixed_id<'a>(raw: &'a str, prefix: &str) -> Option<&'a str> {
    let head = raw.strip_prefix(prefix)?.split(['-', '.']).next()?;
    is_valid_snowflake(head).then_some(head)
}

pub(crate) fn resolve_user_from_strings<'a>(
    candidates: impl IntoIterator<Item = &'a str>,
    cache: &'a UserIdentityCache,
) -> Option<String> {
    for seg in candidates {
        if let Some(uid) = parse_prefixed_id(seg, "member-row-")
            .or_else(|| parse_prefixed_id(seg, "member-styled-name-"))
            .or_else(|| parse_prefixed_id(seg, "member-avatar-"))
        {
            return Some(uid.to_owned());
        }
        if let Some(mid) = parse_prefixed_id(seg, "message-row-")
            .or_else(|| parse_prefixed_id(seg, "message-header-"))
            .or_else(|| parse_prefixed_id(seg, "message-author-"))
            .or_else(|| parse_prefixed_id(seg, "username-badges-"))
        {
            if let Some(uid) = cache.author_id_for_message(mid) {
                return Some(uid.to_owned());
            }
        }
    }
    None
}
