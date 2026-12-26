//! Typed Gateway payloads for `typingIndicator`.

#![forbid(unsafe_code)]

use phencord_sdk::deserialize_opt_id;
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   pub(crate) user:                Option<UserPayload>,
   pub(crate) users:               Option<Vec<UserPayload>>,
   pub(crate) guilds:              Option<Vec<GuildPayload>>,
   pub(crate) relationships:       Option<Vec<RelationshipPayload>>,
   pub(crate) user_guild_settings: Option<UserGuildSettings>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:       Option<String>,
   pub(crate) channels: Option<Vec<ChannelPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:       Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RelationshipPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) user_id:      Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:           Option<String>,
   #[serde(rename = "type")]
   pub(crate) kind:         Option<u64>,
   pub(crate) user_ignored: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserGuildSettings {
   pub(crate) entries: Option<Vec<GuildSettingsEntry>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildSettingsEntry {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id:          Option<String>,
   pub(crate) muted:             Option<bool>,
   pub(crate) channel_overrides: Option<Vec<ChannelOverride>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelOverride {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) channel_id: Option<String>,
   pub(crate) muted:      Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct TypingStartPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) channel_id: Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) user_id:    Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id:   Option<String>,
   pub(crate) member:     Option<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberPayload {
   pub(crate) user: Option<UserPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:     Option<String>,
   pub(crate) avatar: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessageCreatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) channel_id: Option<String>,
   pub(crate) author:     Option<UserPayload>,
}

pub(crate) fn parse_u64_id(raw: Option<&str>) -> Option<u64> {
   raw?.trim().parse::<u64>().ok().filter(|&n| n != 0)
}
