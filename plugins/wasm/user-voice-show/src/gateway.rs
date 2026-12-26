//! Minimal typed gateway payload structs for `UserVoiceShow`.
//!
//! Unknown fields in large Discord payloads (`READY`, `GUILD_CREATE`) are
//! skipped during streaming deserialization without building a
//! `serde_json::Value` DOM.

use phencord_sdk::deserialize_opt_id;
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:   Option<String>,
   #[serde(default)]
   pub name: Option<String>,
   #[serde(default, rename = "type")]
   pub kind: Option<u64>,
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

/// `VOICE_STATE_UPDATE_BATCH`, and `PASSIVE_UPDATE_V2` for servers that are not
/// open.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct VoiceStatesPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id:             Option<String>,
   #[serde(default, alias = "updated_voice_states")]
   pub voice_states:         Option<Vec<VoiceStatePayload>>,
   /// The ids of the people who left.
   #[serde(default)]
   pub removed_voice_states: Option<Vec<Value>>,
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

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:     Option<String>,
   #[serde(default)]
   pub author: Option<UserPayload>,
}
