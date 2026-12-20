//! Discord permission bitfield decoder and role context pure helpers.

#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PermissionFlag {
   pub bit:  u8,
   pub key:  &'static str,
   pub name: &'static str,
}

impl PermissionFlag {
   #[inline]
   pub const fn mask(self) -> u64 {
      match 1u64.checked_shl(self.bit as u32) {
         Some(v) => v,
         None => 0,
      }
   }
}

pub const DISCORD_PERMISSIONS: &[PermissionFlag] = &[
   PermissionFlag {
      bit:  0,
      key:  "CREATE_INSTANT_INVITE",
      name: "Create Invite",
   },
   PermissionFlag {
      bit:  1,
      key:  "KICK_MEMBERS",
      name: "Kick Members",
   },
   PermissionFlag {
      bit:  2,
      key:  "BAN_MEMBERS",
      name: "Ban Members",
   },
   PermissionFlag {
      bit:  3,
      key:  "ADMINISTRATOR",
      name: "Administrator",
   },
   PermissionFlag {
      bit:  4,
      key:  "MANAGE_CHANNELS",
      name: "Manage Channels",
   },
   PermissionFlag {
      bit:  5,
      key:  "MANAGE_GUILD",
      name: "Manage Server",
   },
   PermissionFlag {
      bit:  6,
      key:  "ADD_REACTIONS",
      name: "Add Reactions",
   },
   PermissionFlag {
      bit:  7,
      key:  "VIEW_AUDIT_LOG",
      name: "View Audit Log",
   },
   PermissionFlag {
      bit:  8,
      key:  "PRIORITY_SPEAKER",
      name: "Priority Speaker",
   },
   PermissionFlag {
      bit:  9,
      key:  "STREAM",
      name: "Video",
   },
   PermissionFlag {
      bit:  10,
      key:  "VIEW_CHANNEL",
      name: "View Channels",
   },
   PermissionFlag {
      bit:  11,
      key:  "SEND_MESSAGES",
      name: "Send Messages",
   },
   PermissionFlag {
      bit:  12,
      key:  "SEND_TTS_MESSAGES",
      name: "Send Text-to-Speech Messages",
   },
   PermissionFlag {
      bit:  13,
      key:  "MANAGE_MESSAGES",
      name: "Manage Messages",
   },
   PermissionFlag {
      bit:  14,
      key:  "EMBED_LINKS",
      name: "Embed Links",
   },
   PermissionFlag {
      bit:  15,
      key:  "ATTACH_FILES",
      name: "Attach Files",
   },
   PermissionFlag {
      bit:  16,
      key:  "READ_MESSAGE_HISTORY",
      name: "Read Message History",
   },
   PermissionFlag {
      bit:  17,
      key:  "MENTION_EVERYONE",
      name: "Mention @everyone, @here, and All Roles",
   },
   PermissionFlag {
      bit:  18,
      key:  "USE_EXTERNAL_EMOJIS",
      name: "Use External Emojis",
   },
   PermissionFlag {
      bit:  19,
      key:  "VIEW_GUILD_INSIGHTS",
      name: "View Server Insights",
   },
   PermissionFlag {
      bit:  20,
      key:  "CONNECT",
      name: "Connect",
   },
   PermissionFlag {
      bit:  21,
      key:  "SPEAK",
      name: "Speak",
   },
   PermissionFlag {
      bit:  22,
      key:  "MUTE_MEMBERS",
      name: "Mute Members",
   },
   PermissionFlag {
      bit:  23,
      key:  "DEAFEN_MEMBERS",
      name: "Deafen Members",
   },
   PermissionFlag {
      bit:  24,
      key:  "MOVE_MEMBERS",
      name: "Move Members",
   },
   PermissionFlag {
      bit:  25,
      key:  "USE_VAD",
      name: "Use Voice Activity",
   },
   PermissionFlag {
      bit:  26,
      key:  "CHANGE_NICKNAME",
      name: "Change Nickname",
   },
   PermissionFlag {
      bit:  27,
      key:  "MANAGE_NICKNAMES",
      name: "Manage Nicknames",
   },
   PermissionFlag {
      bit:  28,
      key:  "MANAGE_ROLES",
      name: "Manage Roles",
   },
   PermissionFlag {
      bit:  29,
      key:  "MANAGE_WEBHOOKS",
      name: "Manage Webhooks",
   },
   PermissionFlag {
      bit:  30,
      key:  "MANAGE_GUILD_EXPRESSIONS",
      name: "Manage Expressions",
   },
   PermissionFlag {
      bit:  31,
      key:  "USE_APPLICATION_COMMANDS",
      name: "Use Application Commands",
   },
   PermissionFlag {
      bit:  32,
      key:  "REQUEST_TO_SPEAK",
      name: "Request to Speak",
   },
   PermissionFlag {
      bit:  33,
      key:  "MANAGE_EVENTS",
      name: "Manage Events",
   },
   PermissionFlag {
      bit:  34,
      key:  "MANAGE_THREADS",
      name: "Manage Threads",
   },
   PermissionFlag {
      bit:  35,
      key:  "CREATE_PUBLIC_THREADS",
      name: "Create Public Threads",
   },
   PermissionFlag {
      bit:  36,
      key:  "CREATE_PRIVATE_THREADS",
      name: "Create Private Threads",
   },
   PermissionFlag {
      bit:  37,
      key:  "USE_EXTERNAL_STICKERS",
      name: "Use External Stickers",
   },
   PermissionFlag {
      bit:  38,
      key:  "SEND_MESSAGES_IN_THREADS",
      name: "Send Messages in Threads",
   },
   PermissionFlag {
      bit:  39,
      key:  "USE_EMBEDDED_ACTIVITIES",
      name: "Use Activities",
   },
   PermissionFlag {
      bit:  40,
      key:  "MODERATE_MEMBERS",
      name: "Timeout Members",
   },
   PermissionFlag {
      bit:  41,
      key:  "VIEW_CREATOR_MONETIZATION_ANALYTICS",
      name: "View Creator Monetization Analytics",
   },
   PermissionFlag {
      bit:  42,
      key:  "USE_SOUNDBOARD",
      name: "Use Soundboard",
   },
   PermissionFlag {
      bit:  43,
      key:  "CREATE_GUILD_EXPRESSIONS",
      name: "Create Expressions",
   },
   PermissionFlag {
      bit:  44,
      key:  "CREATE_EVENTS",
      name: "Create Events",
   },
   PermissionFlag {
      bit:  45,
      key:  "USE_EXTERNAL_SOUNDS",
      name: "Use External Sounds",
   },
   PermissionFlag {
      bit:  46,
      key:  "SEND_VOICE_MESSAGES",
      name: "Send Voice Messages",
   },
   PermissionFlag {
      bit:  48,
      key:  "SET_VOICE_CHANNEL_STATUS",
      name: "Set Voice Channel Status",
   },
   PermissionFlag {
      bit:  49,
      key:  "SEND_POLLS",
      name: "Create Polls",
   },
   PermissionFlag {
      bit:  50,
      key:  "USE_EXTERNAL_APPS",
      name: "Use External Apps",
   },
];

pub fn decode_permissions(bitfield: u64) -> Vec<PermissionFlag> {
   let mut flags: Vec<PermissionFlag> = DISCORD_PERMISSIONS
      .iter()
      .copied()
      .filter(|flag| (bitfield & flag.mask()) != 0)
      .collect();
   flags.sort_by(|a, b| a.name.cmp(b.name).then_with(|| a.bit.cmp(&b.bit)));
   flags
}

pub fn validate_snowflake(raw: &str) -> Option<&str> {
   let trimmed = raw.trim();
   if !(17..=22).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   trimmed
      .parse::<u64>()
      .ok()
      .filter(|&n| n != 0)
      .map(|_| trimmed)
}

pub fn format_role_color_hex(color: u32) -> Option<String> {
   let rgb = color & 0x00FF_FFFF;
   (rgb != 0).then(|| format!("#{rgb:06x}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleContextActions {
   pub copy_role_color:    Option<String>,
   pub view_role_icon_url: Option<String>,
   pub can_edit_role:      bool,
}

pub fn build_role_icon_url(role_id: &str, icon_hash: &str, format: &str) -> Option<String> {
   let rid = validate_snowflake(role_id)?;
   let hash = icon_hash.trim();
   if hash.is_empty() || !hash.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
      return None;
   }
   let ext = match format.trim().to_ascii_lowercase().as_str() {
      "webp" => "webp",
      "jpg" | "jpeg" => "jpg",
      _ => "png",
   };
   Some(format!(
      "https://cdn.discordapp.com/role-icons/{rid}/{hash}.{ext}?size=4096"
   ))
}

pub fn build_role_context_actions(
   role_id: &str,
   color: u32,
   icon_hash: Option<&str>,
   can_manage_roles: bool,
   icon_format: &str,
) -> RoleContextActions {
   RoleContextActions {
      copy_role_color:    format_role_color_hex(color),
      view_role_icon_url: icon_hash.and_then(|h| build_role_icon_url(role_id, h, icon_format)),
      can_edit_role:      can_manage_roles && validate_snowflake(role_id).is_some(),
   }
}

pub fn format_role_permissions_summary(
   role_id: &str,
   role_name: &str,
   permissions: u64,
) -> (String, String) {
   let granted = decode_permissions(permissions);
   let name = if role_name.trim().is_empty() {
      format!("Role {role_id}")
   } else {
      role_name.to_owned()
   };
   if granted.is_empty() {
      let msg = format!("{name}: no granted permissions");
      return (msg.clone(), msg);
   }
   let names: Vec<&str> = granted.iter().map(|p| p.name).collect();
   let full = format!(
      "{name} ({role_id}) - {} permission(s): {}",
      names.len(),
      names.join(", ")
   );
   let preview = if names.len() <= 4 {
      format!("{name}: {}", names.join(", "))
   } else {
      format!(
         "{name}: {} (+{} more, copied)",
         names[..4].join(", "),
         names.len() - 4
      )
   };
   (full, preview)
}
