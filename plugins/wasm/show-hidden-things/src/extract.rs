//! UI node ID and guild context extraction helpers for `showHiddenThings`.

#![forbid(unsafe_code)]

use phencord_sdk::{UiAncestorInfo, UiNodeSnapshot};

use crate::parse::is_valid_snowflake;

fn extract_from_str(cand: &str, prefix: &str, skip_host: bool) -> Option<String> {
    let rest = cand.strip_prefix(prefix)?;
    if skip_host && rest.starts_with("host-") {
        return None;
    }
    let seg = if prefix == "channel-row-" {
        rest.split(['-', '.']).rev().find(|s| is_valid_snowflake(s))?
    } else {
        rest.split(['-', '.']).next()?
    };
    is_valid_snowflake(seg).then(|| seg.to_owned())
}

pub fn extract_prefixed_id(node: &UiNodeSnapshot, prefix: &str, skip_host: bool) -> Option<String> {
    for cand in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(id) = extract_from_str(cand, prefix, skip_host) {
            return Some(id);
        }
    }
    extract_ancestor_id(&node.ancestors, prefix, skip_host)
}

fn extract_ancestor_id(ancestors: &[UiAncestorInfo], prefix: &str, skip_host: bool) -> Option<String> {
    for a in ancestors {
        for cand in [a.id_name.as_deref(), a.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some(id) = extract_from_str(cand, prefix, skip_host) {
                return Some(id);
            }
        }
    }
    None
}

fn guild_from_str(cand: &str) -> Option<String> {
    if let Some(id) = extract_from_str(cand, "rail-guild-", false) {
        return Some(id);
    }
    if let Some(rest) = cand.strip_prefix("channel-row-") {
        if rest.starts_with("host-") {
            return None;
        }
        let mut snowflakes = rest
            .split(['-', '.'])
            .filter(|seg| is_valid_snowflake(seg));
        let first = snowflakes.next()?;
        if snowflakes.next().is_some() {
            return Some(first.to_owned());
        }
    }
    None
}

pub(crate) fn extract_guild_context(node: &UiNodeSnapshot) -> Option<String> {
    for cand in [node.id_name.as_deref(), node.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(gid) = guild_from_str(cand) {
            return Some(gid);
        }
    }
    for a in &node.ancestors {
        for cand in [a.id_name.as_deref(), a.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some(gid) = guild_from_str(cand) {
                return Some(gid);
            }
        }
    }
    None
}
