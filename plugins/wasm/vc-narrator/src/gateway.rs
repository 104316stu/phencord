//! Minimal typed gateway payload structs for `VcNarrator`.
//!
//! Unknown fields in large Discord payloads (`READY`, `GUILD_CREATE`, etc.) are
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
   #[serde(default, rename = "type")]
   pub kind: Option<u64>,
}

impl ChannelPayload {
   /// A direct message, a voice channel, a group or a stage. An update that
   /// does not say what the channel is may be about one of them.
   pub fn can_hold_a_call(&self) -> bool {
      self.kind.is_none_or(|kind| matches!(kind, 1 | 2 | 3 | 13))
   }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   #[serde(default)]
   pub username:    Option<String>,
   #[serde(default)]
   pub global_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberPayload {
   #[serde(default)]
   pub user: Option<UserPayload>,
   #[serde(default)]
   pub nick: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct VoiceStatePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub user_id:    Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub channel_id: Option<String>,
   #[serde(default)]
   pub session_id: Option<String>,
   #[serde(default)]
   pub self_mute:  bool,
   #[serde(default)]
   pub self_deaf:  bool,
   #[serde(default)]
   pub member:     Option<MemberPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct PartialUpdatesPayload {
   #[serde(default)]
   pub channels: Option<Vec<ChannelPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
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
   pub user:       Option<UserPayload>,
   #[serde(default)]
   pub session_id: Option<String>,
   #[serde(default)]
   pub users:      Option<Vec<UserPayload>>,
   #[serde(default)]
   pub guilds:     Option<Vec<GuildPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadySupplementalPayload {
   #[serde(default)]
   pub guilds: Option<Vec<GuildPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildCreatePayload {
   #[serde(default)]
   pub channels:        Option<Vec<ChannelPayload>>,
   #[serde(default)]
   pub members:         Option<Vec<MemberPayload>>,
   #[serde(default)]
   pub voice_states:    Option<Vec<VoiceStatePayload>>,
   #[serde(default)]
   pub partial_updates: Option<PartialUpdatesPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct VoiceStateBatchPayload {
   #[serde(default)]
   pub voice_states: Option<Vec<VoiceStatePayload>>,
}
