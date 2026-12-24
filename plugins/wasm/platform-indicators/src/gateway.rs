//! Minimal typed gateway payload structs for `PlatformIndicators`.
//!
//! Unknown fields in large Discord payloads (`READY_SUPPLEMENTAL`,
//! `PRESENCE_UPDATE`) are skipped during streaming deserialization without
//! building a `serde_json::Value` DOM.

use phencord_sdk::deserialize_opt_id;
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct PresenceUserPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ClientStatusPayload {
   #[serde(default)]
   pub desktop: Option<String>,
   #[serde(default)]
   pub mobile:  Option<String>,
   #[serde(default)]
   pub web:     Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct PresencePayload {
   #[serde(default)]
   pub user:          Option<PresenceUserPayload>,
   /// In place of `user` in `READY_SUPPLEMENTAL`.
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub user_id:       Option<String>,
   #[serde(default)]
   pub client_status: Option<ClientStatusPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadyPayload {
   #[serde(default)]
   pub presences:     Option<Vec<PresencePayload>>,
   #[serde(default)]
   pub relationships: Option<Vec<RelationshipPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RelationshipPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:   Option<String>,
   #[serde(default, rename = "type")]
   pub kind: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadySupplementalPayload {
   #[serde(default)]
   pub merged_presences: Option<MergedPresencesPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MergedPresencesPayload {
   #[serde(default)]
   pub friends: Option<Vec<PresencePayload>>,
   /// One list per server.
   #[serde(default)]
   pub guilds:  Option<Vec<Option<Vec<PresencePayload>>>>,
}
