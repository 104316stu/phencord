//! Typed Gateway event payloads for `keepCurrentChannel`.

#![forbid(unsafe_code)]

use phencord_sdk::deserialize_opt_id;
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   pub(crate) user:             Option<UserRef>,
   pub(crate) guilds:           Option<Vec<GuildPayload>>,
   pub(crate) private_channels: Option<Vec<ChannelRef>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserRef {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:          Option<String>,
   pub(crate) unavailable: Option<bool>,
   pub(crate) channels:    Option<Vec<ChannelRef>>,
   pub(crate) threads:     Option<Vec<ChannelRef>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelRef {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:       Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) guild_id: Option<String>,
}
