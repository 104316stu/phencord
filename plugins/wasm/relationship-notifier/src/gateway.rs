//! Minimal typed gateway payloads for `RelationshipNotifier`.

use phencord_sdk::deserialize_opt_id;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub(crate) struct OptId(#[serde(deserialize_with = "deserialize_opt_id")] pub Option<String>);

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UserPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   #[serde(default)]
   pub global_name: Option<String>,
   #[serde(default)]
   pub username:    Option<String>,
   #[serde(default)]
   pub avatar:      Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RelationshipPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:       Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub user_id:  Option<String>,
   #[serde(rename = "type", default)]
   pub kind:     Option<u64>,
   #[serde(default)]
   pub user:     Option<UserPayload>,
   #[serde(default)]
   pub nickname: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RelationshipRemovePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPropertiesPayload {
   #[serde(default)]
   pub name: Option<String>,
   #[serde(default)]
   pub icon: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:         Option<String>,
   #[serde(default)]
   pub name:       Option<String>,
   #[serde(default)]
   pub icon:       Option<String>,
   #[serde(default)]
   pub properties: Option<GuildPropertiesPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GuildDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   #[serde(default)]
   pub unavailable: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:            Option<String>,
   #[serde(rename = "type", default)]
   pub kind:          Option<u64>,
   #[serde(default)]
   pub name:          Option<String>,
   #[serde(default)]
   pub icon:          Option<String>,
   #[serde(default)]
   pub recipients:    Option<Vec<UserPayload>>,
   #[serde(default)]
   pub recipient_ids: Option<Vec<OptId>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChannelDeletePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:   Option<String>,
   #[serde(rename = "type", default)]
   pub kind: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(default)]
   pub users:            Option<Vec<UserPayload>>,
   #[serde(default)]
   pub relationships:    Option<Vec<RelationshipPayload>>,
   #[serde(default)]
   pub guilds:           Option<Vec<GuildPayload>>,
   #[serde(default)]
   pub private_channels: Option<Vec<ChannelPayload>>,
}
