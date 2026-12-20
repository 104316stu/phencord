//! Metadata types and formatting helpers for `showHiddenThings`.

#![forbid(unsafe_code)]

use serde::Serialize;

use crate::parse::{
    is_valid_snowflake, parse_iso8601_unix_ms, truncate_utf8, IncidentsDataPayload, RolePayload,
    MAX_STR_BYTES, MAX_TS_BYTES,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MemberMeta {
    pub guild_id: String,
    pub user_id: String,
    pub display_name: Option<String>,
    pub created_at_ms: Option<u64>,
    pub joined_at: Option<String>,
    pub premium_since: Option<String>,
    pub timeout_until: Option<String>,
    pub timeout_until_ms: Option<u64>,
    pub member_flags: Option<u64>,
    pub public_flags: Option<u64>,
}

impl MemberMeta {
    pub fn is_timed_out(&self, now_unix_ms: u64) -> bool {
        self.timeout_until_ms.is_some_and(|until| until > now_unix_ms)
    }

    pub fn format_mod_summary(&self, now_unix_ms: u64) -> String {
        let name = self.display_name.as_deref().unwrap_or(&self.user_id);
        let mut parts = vec![format!("User: {name} ({})", self.user_id)];
        if let Some(created) = self.created_at_ms {
            parts.push(format!("Created ms: {created}"));
        }
        if let Some(ref joined) = self.joined_at {
            parts.push(format!("Joined: {joined}"));
        }
        if self.is_timed_out(now_unix_ms) {
            if let Some(ref until) = self.timeout_until {
                parts.push(format!("Timeout until: {until}"));
            }
        }
        if let Some(flags) = self.member_flags {
            if flags != 0 {
                parts.push(format!("Member flags: 0x{flags:x}"));
            }
        }
        if let Some(pflags) = self.public_flags {
            if pflags != 0 {
                parts.push(format!("Public flags: 0x{pflags:x}"));
            }
        }
        if let Some(ref prem) = self.premium_since {
            parts.push(format!("Boosting since: {prem}"));
        }
        parts.join(" | ")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoleFlagMeta {
    pub id: String,
    pub name: String,
    pub flags: u64,
    pub hoist: bool,
    pub managed: bool,
    pub mentionable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GuildMeta {
    pub id: String,
    pub name: String,
    pub has_invites_disabled_feature: bool,
    pub invites_disabled_until: Option<String>,
    pub invites_disabled_until_ms: Option<u64>,
    pub flagged_roles: Vec<RoleFlagMeta>,
}

impl GuildMeta {
    pub fn is_invites_paused(&self, now_unix_ms: u64) -> bool {
        self.has_invites_disabled_feature
            || self
                .invites_disabled_until_ms
                .is_some_and(|until| until > now_unix_ms)
    }

    pub fn active_invites_disabled_until(&self, now_unix_ms: u64) -> Option<&str> {
        self.invites_disabled_until_ms
            .filter(|&until| until > now_unix_ms)
            .and(self.invites_disabled_until.as_deref())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChannelMeta {
    pub id: String,
    pub guild_id: Option<String>,
    pub name: String,
    pub slowmode_secs: u32,
    pub nsfw: bool,
    pub flags: u64,
}

impl ChannelMeta {
    pub fn flag_summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.slowmode_secs > 0 {
            parts.push(format!("{}s slowmode", self.slowmode_secs));
        }
        if self.nsfw {
            parts.push("NSFW".to_owned());
        }
        if self.flags != 0 {
            parts.push(format!("flags 0x{:x}", self.flags));
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

pub(crate) fn apply_timeout_patch(entry: &mut MemberMeta, raw: &Option<Option<String>>) {
    match raw {
        Some(Some(ts)) => {
            let trimmed = ts.trim();
            if trimmed.is_empty() {
                entry.timeout_until = None;
                entry.timeout_until_ms = None;
            } else {
                let capped = truncate_utf8(trimmed, MAX_TS_BYTES).to_owned();
                entry.timeout_until_ms = parse_iso8601_unix_ms(&capped);
                entry.timeout_until = Some(capped);
            }
        }
        Some(None) => {
            entry.timeout_until = None;
            entry.timeout_until_ms = None;
        }
        None => {}
    }
}

pub(crate) fn apply_incidents_patch(
    meta: &mut GuildMeta,
    incidents: Option<&IncidentsDataPayload>,
) {
    match incidents {
        Some(inc) => match &inc.invites_disabled_until {
            Some(Some(ts)) => {
                let trimmed = ts.trim();
                if trimmed.is_empty() {
                    meta.invites_disabled_until = None;
                    meta.invites_disabled_until_ms = None;
                } else {
                    let capped = truncate_utf8(trimmed, MAX_TS_BYTES).to_owned();
                    meta.invites_disabled_until_ms = parse_iso8601_unix_ms(&capped);
                    meta.invites_disabled_until = Some(capped);
                }
            }
            Some(None) => {
                meta.invites_disabled_until = None;
                meta.invites_disabled_until_ms = None;
            }
            None => {}
        },
        None => {
            meta.invites_disabled_until = None;
            meta.invites_disabled_until_ms = None;
        }
    }
}

pub(crate) fn extract_flagged_roles(roles: &[RolePayload]) -> Vec<RoleFlagMeta> {
    let mut flagged = Vec::new();
    for r in roles {
        let Some(rid) = r.id.as_deref().filter(|s| is_valid_snowflake(s)) else {
            continue;
        };
        let flags = r.flags.unwrap_or(0);
        if flags != 0 || r.managed == Some(true) || r.hoist == Some(true) {
            let rname = r
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(
                    || rid.to_owned(),
                    |s| truncate_utf8(s, MAX_STR_BYTES).to_owned(),
                );
            flagged.push(RoleFlagMeta {
                id: rid.to_owned(),
                name: rname,
                flags,
                hoist: r.hoist == Some(true),
                managed: r.managed == Some(true),
                mentionable: r.mentionable == Some(true),
            });
            if flagged.len() >= 32 {
                break;
            }
        }
    }
    flagged
}
