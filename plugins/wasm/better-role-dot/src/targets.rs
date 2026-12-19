//! Verified `2.0.101686` + legacy `2.0.101081` UI targets and ancestor parsers for `betterRoleDot`.

#![forbid(unsafe_code)]

use phencord_sdk::{
    ParentTarget, TextContext, UiAncestorInfo, UiLeafTarget, UiNodeSnapshot, UiTarget,
};

pub const HOSTED_ROLE_DOT_ID: &str = "leyline::hosted::role_dot::RoleDot";
pub const HOSTED_ROLES_MSG_ID: &str =
    "discord_desktop_profile::nav::profile::pronouns::Hosted<discord_desktop_profile_view::roles::RolesMsg>";
pub const PB_ROLES_LIST_ID: &str = "pb-roles-list";

pub const TARGET_HOSTED_ROLE_DOT: u16 = 0;
pub const TARGET_HOSTED_ROLE_DOT_PARENT: u16 = 1;
pub const TARGET_PROFILE_ROLES_WITHIN: u16 = 2;
pub const TARGET_PB_ROLES_LIST_WITHIN: u16 = 3;

const MESSAGE_PREFIXES: &[&str] = &[
    "message-row-",
    "message-header-",
    "message-author-",
    "message-content-",
    "chat-row-",
];

pub fn role_dot_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::Id(HOSTED_ROLE_DOT_ID.to_owned())),
        UiTarget::ParentOf(ParentTarget {
            child: UiLeafTarget::Id(HOSTED_ROLE_DOT_ID.to_owned()),
            depth: 1,
        }),
        UiTarget::Within(UiLeafTarget::Id(HOSTED_ROLES_MSG_ID.to_owned())),
        UiTarget::Within(UiLeafTarget::IdOrAutomation(PB_ROLES_LIST_ID.to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("role-dot-".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("reply-role-dot-".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("member-role-dot-".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("thread-role-dot-".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("command-role-dot-".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "member-activity-role-dot-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("pb-role-".to_owned())),
    ]
}

pub fn role_dot_text_scopes() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("message-row-".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("message-row".to_owned())),
        UiTarget::Leaf(UiLeafTarget::Id("msg".to_owned())),
    ]
}

pub fn parse_prefixed_snowflake(s: &str, prefix: &str) -> Option<u64> {
    s.strip_prefix(prefix)?
        .split(['-', '.'])
        .next()?
        .parse::<u64>()
        .ok()
        .filter(|&n| n != 0)
}

pub fn has_ancestor(ancestors: &[UiAncestorInfo], name: &str) -> bool {
    ancestors
        .iter()
        .any(|a| a.id_name.as_deref() == Some(name) || a.automation_id.as_deref() == Some(name))
}

pub fn ancestor_number(ancestors: &[UiAncestorInfo], name: &str) -> Option<u64> {
    ancestors
        .iter()
        .find(|a| a.id_name.as_deref() == Some(name) || a.automation_id.as_deref() == Some(name))
        .and_then(|a| a.id_number)
}

pub fn ancestor_message_id(ancestors: &[UiAncestorInfo]) -> Option<u64> {
    for a in ancestors {
        for candidate in [a.id_name.as_deref(), a.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            for prefix in MESSAGE_PREFIXES {
                if let Some(id) = parse_prefixed_snowflake(candidate, prefix) {
                    return Some(id);
                }
            }
        }
        if a.id_name.as_deref() == Some("msg") {
            if let Some(n) = a.id_number.filter(|&v| v != 0) {
                return Some(n);
            }
        }
    }
    None
}

pub fn path_message_id(id_path: &[String]) -> Option<u64> {
    for (idx, seg) in id_path.iter().enumerate().rev() {
        for prefix in MESSAGE_PREFIXES {
            if let Some(id) = parse_prefixed_snowflake(seg, prefix) {
                return Some(id);
            }
        }
        for sep in [':', '#'] {
            if let Some(rest) = seg.strip_prefix("msg").and_then(|s| s.strip_prefix(sep)) {
                if let Ok(n) = rest.parse::<u64>() {
                    if n != 0 {
                        return Some(n);
                    }
                }
            }
        }
        if seg == "msg" {
            if let Some(next) = id_path.get(idx + 1) {
                if let Ok(n) = next.parse::<u64>() {
                    if n != 0 {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

pub fn is_profile_popout_role_dot(node: &UiNodeSnapshot) -> bool {
    node.id_name.as_deref().is_some_and(|n| n.starts_with("pb-role-"))
        || node
            .automation_id
            .as_deref()
            .is_some_and(|n| n.starts_with("pb-role-"))
        || has_ancestor(&node.ancestors, PB_ROLES_LIST_ID)
        || has_ancestor(&node.ancestors, "popout-frame")
        || has_ancestor(&node.ancestors, "profile-body")
        || has_ancestor(&node.ancestors, HOSTED_ROLES_MSG_ID)
}

pub fn in_profile_surface(node: &UiNodeSnapshot) -> bool {
    has_ancestor(&node.ancestors, "profile-body")
        || has_ancestor(&node.ancestors, "popout-frame")
        || has_ancestor(&node.ancestors, PB_ROLES_LIST_ID)
}

pub fn is_author_name_text(id_path: &[String], text: &str, context: TextContext) -> bool {
    if text.is_empty() {
        return false;
    }
    let nearest = id_path.last().map(String::as_str);
    if nearest.is_some_and(|s| s.starts_with("message-content-")) {
        return false;
    }
    if context == TextContext::MessageAuthor {
        return true;
    }
    let Some(nearest) = nearest else {
        return false;
    };
    nearest == "author"
        || nearest.starts_with("author:")
        || nearest.starts_with("author#")
        || nearest.starts_with("author-")
        || nearest == "message-author"
        || nearest.starts_with("message-author-")
        || nearest == "message-styled-name"
        || nearest.starts_with("message-styled-name-")
        || nearest.starts_with("name-")
}

pub fn rgba_to_rgb(rgba: Option<u32>) -> Option<u32> {
    let val = rgba?;
    if (val & 0xFF) == 0 {
        return None;
    }
    let rgb = (val >> 8) & 0x00FF_FFFF;
    (rgb != 0).then_some(rgb)
}

pub fn format_role_color_hex(color: u32) -> Option<String> {
    let rgb = color & 0x00FF_FFFF;
    (rgb != 0).then(|| format!("#{rgb:06x}"))
}

pub fn parse_hex_rgb(raw: &str) -> Option<u32> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(s, 16).ok().filter(|&v| v != 0)
}
