//! Minimal typed gateway payload structs for `UserVoiceShow`.
//!
//! Unknown fields in large Discord payloads (`READY`, `GUILD_CREATE`) are
//! skipped during streaming deserialization without building a
//! `serde_json::Value` DOM.

use phencord_sdk::deserialize_opt_id;
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:   Option<String>,
   #[serde(default)]
   pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct VoiceStatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id:   Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub user_id:    Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub channel_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct PartialUpdatesPayload {
   #[serde(default)]
   pub channels: Option<Vec<ChannelPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:              Option<String>,
   #[serde(default)]
   pub channels:        Option<Vec<ChannelPayload>>,
   #[serde(default)]
   pub partial_updates: Option<PartialUpdatesPayload>,
   #[serde(default)]
   pub voice_states:    Option<Vec<VoiceStatePayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(default)]
   pub guilds: Option<Vec<GuildPayload>>,
}
