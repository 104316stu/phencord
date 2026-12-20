//! Discord 64-bit permission bit flags, overwrite resolution, and readable formatting.

#![forbid(unsafe_code)]

use std::cmp::Ordering;

pub const CREATE_INSTANT_INVITE: u64 = 1 << 0;
pub const KICK_MEMBERS: u64 = 1 << 1;
pub const BAN_MEMBERS: u64 = 1 << 2;
pub const ADMINISTRATOR: u64 = 1 << 3;
pub const MANAGE_CHANNELS: u64 = 1 << 4;
pub const MANAGE_GUILD: u64 = 1 << 5;
pub const ADD_REACTIONS: u64 = 1 << 6;
pub const VIEW_AUDIT_LOG: u64 = 1 << 7;
pub const PRIORITY_SPEAKER: u64 = 1 << 8;
pub const STREAM: u64 = 1 << 9;
pub const VIEW_CHANNEL: u64 = 1 << 10;
pub const SEND_MESSAGES: u64 = 1 << 11;
pub const SEND_TTS_MESSAGES: u64 = 1 << 12;
pub const MANAGE_MESSAGES: u64 = 1 << 13;
pub const EMBED_LINKS: u64 = 1 << 14;
pub const ATTACH_FILES: u64 = 1 << 15;
pub const READ_MESSAGE_HISTORY: u64 = 1 << 16;
pub const MENTION_EVERYONE: u64 = 1 << 17;
pub const USE_EXTERNAL_EMOJIS: u64 = 1 << 18;
pub const VIEW_GUILD_INSIGHTS: u64 = 1 << 19;
pub const CONNECT: u64 = 1 << 20;
pub const SPEAK: u64 = 1 << 21;
pub const MUTE_MEMBERS: u64 = 1 << 22;
pub const DEAFEN_MEMBERS: u64 = 1 << 23;
pub const MOVE_MEMBERS: u64 = 1 << 24;
pub const USE_VAD: u64 = 1 << 25;
pub const CHANGE_NICKNAME: u64 = 1 << 26;
pub const MANAGE_NICKNAMES: u64 = 1 << 27;
pub const MANAGE_ROLES: u64 = 1 << 28;
pub const MANAGE_WEBHOOKS: u64 = 1 << 29;
pub const MANAGE_GUILD_EXPRESSIONS: u64 = 1 << 30;
pub const USE_APPLICATION_COMMANDS: u64 = 1 << 31;
pub const REQUEST_TO_SPEAK: u64 = 1 << 32;
pub const MANAGE_EVENTS: u64 = 1 << 33;
pub const MANAGE_THREADS: u64 = 1 << 34;
pub const CREATE_PUBLIC_THREADS: u64 = 1 << 35;
pub const CREATE_PRIVATE_THREADS: u64 = 1 << 36;
pub const USE_EXTERNAL_STICKERS: u64 = 1 << 37;
pub const SEND_MESSAGES_IN_THREADS: u64 = 1 << 38;
pub const USE_EMBEDDED_ACTIVITIES: u64 = 1 << 39;
pub const MODERATE_MEMBERS: u64 = 1 << 40;
pub const VIEW_CREATOR_MONETIZATION_ANALYTICS: u64 = 1 << 41;
pub const USE_SOUNDBOARD: u64 = 1 << 42;
pub const CREATE_GUILD_EXPRESSIONS: u64 = 1 << 43;
pub const CREATE_EVENTS: u64 = 1 << 44;
pub const USE_EXTERNAL_SOUNDS: u64 = 1 << 45;
pub const SEND_VOICE_MESSAGES: u64 = 1 << 46;
pub const SEND_POLLS: u64 = 1 << 49;
pub const USE_EXTERNAL_APPS: u64 = 1 << 50;

pub const PERMISSION_FLAGS: &[(u64, &str)] = &[
    (ADMINISTRATOR, "Administrator"),
    (MANAGE_GUILD, "Manage Server"),
    (MANAGE_ROLES, "Manage Roles"),
    (MANAGE_CHANNELS, "Manage Channels"),
    (KICK_MEMBERS, "Kick Members"),
    (BAN_MEMBERS, "Ban Members"),
    (MODERATE_MEMBERS, "Timeout Members"),
    (MANAGE_MESSAGES, "Manage Messages"),
    (MANAGE_THREADS, "Manage Threads"),
    (MANAGE_WEBHOOKS, "Manage Webhooks"),
    (MANAGE_NICKNAMES, "Manage Nicknames"),
    (MANAGE_GUILD_EXPRESSIONS, "Manage Expressions"),
    (CREATE_GUILD_EXPRESSIONS, "Create Expressions"),
    (MANAGE_EVENTS, "Manage Events"),
    (CREATE_EVENTS, "Create Events"),
    (VIEW_AUDIT_LOG, "View Audit Log"),
    (VIEW_GUILD_INSIGHTS, "View Server Insights"),
    (VIEW_CREATOR_MONETIZATION_ANALYTICS, "View Creator Analytics"),
    (VIEW_CHANNEL, "View Channel"),
    (SEND_MESSAGES, "Send Messages"),
    (SEND_MESSAGES_IN_THREADS, "Send Messages in Threads"),
    (CREATE_PUBLIC_THREADS, "Create Public Threads"),
    (CREATE_PRIVATE_THREADS, "Create Private Threads"),
    (EMBED_LINKS, "Embed Links"),
    (ATTACH_FILES, "Attach Files"),
    (ADD_REACTIONS, "Add Reactions"),
    (USE_EXTERNAL_EMOJIS, "Use External Emojis"),
    (USE_EXTERNAL_STICKERS, "Use External Stickers"),
    (MENTION_EVERYONE, "Mention Everyone"),
    (READ_MESSAGE_HISTORY, "Read Message History"),
    (SEND_TTS_MESSAGES, "Send TTS Messages"),
    (SEND_VOICE_MESSAGES, "Send Voice Messages"),
    (SEND_POLLS, "Create Polls"),
    (USE_APPLICATION_COMMANDS, "Use Application Commands"),
    (USE_EMBEDDED_ACTIVITIES, "Use Activities"),
    (USE_EXTERNAL_APPS, "Use External Apps"),
    (CREATE_INSTANT_INVITE, "Create Invite"),
    (CHANGE_NICKNAME, "Change Nickname"),
    (CONNECT, "Connect"),
    (SPEAK, "Speak"),
    (STREAM, "Video"),
    (USE_VAD, "Use Voice Activity"),
    (PRIORITY_SPEAKER, "Priority Speaker"),
    (MUTE_MEMBERS, "Mute Members"),
    (DEAFEN_MEMBERS, "Deafen Members"),
    (MOVE_MEMBERS, "Move Members"),
    (REQUEST_TO_SPEAK, "Request to Speak"),
    (USE_SOUNDBOARD, "Use Soundboard"),
    (USE_EXTERNAL_SOUNDS, "Use External Sounds"),
];

pub const ALL_PERMISSIONS: u64 = {
    let mut mask = 0u64;
    let mut i = 0usize;
    while i < PERMISSION_FLAGS.len() {
        mask |= PERMISSION_FLAGS[i].0;
        i += 1;
    }
    mask
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleRecord {
    pub id: String,
    pub name: String,
    pub position: i64,
    pub permissions: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverwriteRecord {
    pub id: String,
    /// `0` = role overwrite, `1` = member overwrite.
    pub kind: u8,
    pub allow: u64,
    pub deny: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleSortOrder {
    HighestFirst,
    LowestFirst,
}

impl RoleSortOrder {
    pub fn from_setting(val: &str) -> Self {
        if val == "1" {
            Self::LowestFirst
        } else {
            Self::HighestFirst
        }
    }
}

/// Sorts roles by `position` (then numeric snowflake `id` tie-breaker, where smaller/older
/// IDs rank higher in Discord) in the chosen order.
pub fn compare_roles(a: &RoleRecord, b: &RoleRecord, order: RoleSortOrder) -> Ordering {
    let pos_cmp = match order {
        RoleSortOrder::HighestFirst => b.position.cmp(&a.position),
        RoleSortOrder::LowestFirst => a.position.cmp(&b.position),
    };
    if pos_cmp != Ordering::Equal {
        return pos_cmp;
    }
    let id_cmp = match (a.id.parse::<u64>(), b.id.parse::<u64>()) {
        (Ok(ai), Ok(bi)) => ai.cmp(&bi),
        _ => a.id.len().cmp(&b.id.len()).then_with(|| a.id.cmp(&b.id)),
    };
    match order {
        RoleSortOrder::HighestFirst => id_cmp,
        RoleSortOrder::LowestFirst => id_cmp.reverse(),
    }
}

/// Computes effective guild-level permissions for `user_id`.
pub fn compute_base_permissions(
    guild_id: &str,
    owner_id: Option<&str>,
    user_id: &str,
    everyone_perms: u64,
    member_roles: &[&RoleRecord],
) -> u64 {
    if owner_id == Some(user_id) {
        return ALL_PERMISSIONS;
    }
    let mut perms = everyone_perms;
    for role in member_roles {
        if role.id == guild_id {
            continue;
        }
        perms |= role.permissions;
    }
    if (perms & ADMINISTRATOR) != 0 {
        return ALL_PERMISSIONS;
    }
    perms
}

/// Applies Discord channel permission overwrites in exact precedence order:
/// `@everyone` overwrite -> aggregated role overwrites (allow beats deny) -> member overwrite.
pub fn apply_channel_overwrites(
    base_perms: u64,
    guild_id: &str,
    user_id: Option<&str>,
    member_role_ids: &[&str],
    overwrites: &[OverwriteRecord],
) -> u64 {
    if (base_perms & ADMINISTRATOR) != 0 {
        return ALL_PERMISSIONS;
    }
    let mut perms = base_perms;

    if let Some(everyone_ow) = overwrites.iter().find(|ow| ow.id == guild_id) {
        perms &= !everyone_ow.deny;
        perms |= everyone_ow.allow;
    }

    let mut role_allow = 0u64;
    let mut role_deny = 0u64;
    for ow in overwrites {
        if ow.id == guild_id || ow.kind == 1 {
            continue;
        }
        if member_role_ids.contains(&ow.id.as_str()) {
            role_allow |= ow.allow;
            role_deny |= ow.deny;
        }
    }
    perms &= !role_deny;
    perms |= role_allow;

    if let Some(uid) = user_id {
        if let Some(member_ow) = overwrites
            .iter()
            .find(|ow| ow.id == uid && (ow.kind == 1 || ow.id != guild_id))
        {
            if member_ow.kind == 1 || !member_role_ids.contains(&uid) {
                perms &= !member_ow.deny;
                perms |= member_ow.allow;
            }
        }
    }

    perms
}

/// Computes effective channel permissions combining base guild permissions and overwrites.
pub fn compute_channel_permissions(
    guild_id: &str,
    owner_id: Option<&str>,
    user_id: Option<&str>,
    everyone_perms: u64,
    member_roles: &[&RoleRecord],
    overwrites: &[OverwriteRecord],
) -> u64 {
    let base = match user_id {
        Some(uid) => compute_base_permissions(guild_id, owner_id, uid, everyone_perms, member_roles),
        None => {
            if (everyone_perms & ADMINISTRATOR) != 0 {
                ALL_PERMISSIONS
            } else {
                everyone_perms
            }
        }
    };
    let role_ids: Vec<&str> = member_roles
        .iter()
        .map(|r| r.id.as_str())
        .filter(|&id| id != guild_id)
        .collect();
    apply_channel_overwrites(base, guild_id, user_id, &role_ids, overwrites)
}

/// Returns human-readable names of every permission bit set in `mask`.
pub fn permission_names(mask: u64) -> Vec<&'static str> {
    PERMISSION_FLAGS
        .iter()
        .filter_map(|&(bit, name)| ((mask & bit) != 0).then_some(name))
        .collect()
}

/// Formats a compact single-line toast summary capped at `max_bytes` on a UTF-8 boundary.
pub fn format_toast_summary(header: &str, mask: u64, max_bytes: usize) -> String {
    let names = permission_names(mask);
    let body = if (mask & ADMINISTRATOR) != 0 {
        format!("{header}: Administrator (all {} permissions)", names.len())
    } else if names.is_empty() {
        format!("{header}: No permissions")
    } else {
        let preview: Vec<&str> = names.iter().copied().take(6).collect();
        let extra = names.len().saturating_sub(preview.len());
        if extra > 0 {
            format!("{header} ({}): {}, +{extra} more", names.len(), preview.join(", "))
        } else {
            format!("{header} ({}): {}", names.len(), preview.join(", "))
        }
    };
    clamp_utf8(&body, max_bytes)
}

/// Formats a detailed multi-line breakdown suitable for clipboard copy.
pub fn format_detailed_report(
    header: &str,
    mask: u64,
    granting_sources: &[(&'static str, String)],
) -> String {
    let names = permission_names(mask);
    let mut lines = Vec::with_capacity(names.len() + 3);
    lines.push(format!("{header} (0x{mask:016x}, {} perms)", names.len()));
    if granting_sources.is_empty() {
        for name in names {
            lines.push(format!("- {name}"));
        }
    } else {
        for (perm_name, source) in granting_sources {
            lines.push(format!("- {perm_name} (via {source})"));
        }
    }
    lines.join("\n")
}

/// Truncates `s` to at most `max_bytes` on a valid UTF-8 char boundary.
pub fn clamp_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}
