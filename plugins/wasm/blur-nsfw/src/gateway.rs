//! Minimal typed gateway payload structs for `BlurNSFW`.
//!
//! Unknown fields in large Discord payloads (`READY`, `GUILD_CREATE`) are
//! skipped during streaming deserialization without building a
//! `serde_json::Value` DOM.

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   de::IgnoredAny,
};

#[derive(Debug, Default, Deserialize)]
#[serde(transparent)]
pub(crate) struct OptId(#[serde(deserialize_with = "deserialize_opt_id")] pub Option<String>);

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:              Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub parent_id:       Option<String>,
   #[serde(default)]
   pub nsfw:            Option<bool>,
   #[serde(default)]
   pub thread_metadata: Option<IgnoredAny>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct PartialUpdatesPayload {
   #[serde(default)]
   pub channels:            Option<Vec<ChannelPayload>>,
   #[serde(default)]
   pub deleted_channel_ids: Option<Vec<OptId>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default)]
   pub channels:        Option<Vec<ChannelPayload>>,
   #[serde(default)]
   pub partial_updates: Option<PartialUpdatesPayload>,
   #[serde(default)]
   pub threads:         Option<Vec<ChannelPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(default)]
   pub guilds: Option<Vec<GuildPayload>>,
}
