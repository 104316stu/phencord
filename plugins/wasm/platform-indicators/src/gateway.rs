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
pub(crate) struct GuildPayload {
   #[serde(default)]
   pub presences: Option<Vec<PresencePayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberListUpdatePayload {
   #[serde(default)]
   pub ops: Vec<MemberListOp>,
}

impl MemberListUpdatePayload {
   pub(crate) fn presences(self) -> impl Iterator<Item = PresencePayload> {
      self
         .ops
         .into_iter()
         .flat_map(|op| op.items.into_iter().chain(op.item))
         .filter_map(|item| {
            let member = item.member?;
            let mut presence = member.presence?;
            // It may know the person only by the member around it.
            if presence.user_id.is_none() && presence.user.is_none() {
               presence.user = member.user;
            }
            Some(presence)
         })
   }
}

/// `SYNC` brings `items`, `INSERT` and `UPDATE` one `item`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberListOp {
   #[serde(default)]
   pub items: Vec<MemberListItem>,
   #[serde(default)]
   pub item:  Option<MemberListItem>,
}

/// A person, or the heading of a group.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct MemberListItem {
   #[serde(default)]
   pub member: Option<ListedMember>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ListedMember {
   #[serde(default)]
   pub user:     Option<PresenceUserPayload>,
   #[serde(default)]
   pub presence: Option<PresencePayload>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:     Option<String>,
   #[serde(default)]
   pub author: Option<PresenceUserPayload>,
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
