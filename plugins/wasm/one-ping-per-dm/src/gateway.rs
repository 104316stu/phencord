//! Minimal typed gateway and incoming-message payloads for `OnePingPerDM`.

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   de::IgnoredAny,
};

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:   Option<String>,
   #[serde(rename = "type", default)]
   pub kind: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(default)]
   pub private_channels: Option<Vec<ChannelPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadySupplementalPayload {
   #[serde(default)]
   pub lazy_private_channels: Option<Vec<ChannelPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessageAckPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub channel_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MentionPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct IncomingMessagePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:               Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub guild_id:         Option<String>,
   #[serde(default)]
   pub channel_type:     Option<u64>,
   #[serde(default)]
   pub recipients:       Option<Vec<IgnoredAny>>,
   #[serde(default)]
   pub mentions:         Option<Vec<MentionPayload>>,
   #[serde(default)]
   pub mention_everyone: Option<bool>,
}
