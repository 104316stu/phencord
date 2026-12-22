//! Additive ABI v2 composer, REST allowlist, store snapshot, and async callback
//! types.

#![forbid(unsafe_code)]

use serde::{
   Deserialize,
   Serialize,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FilenameAnonymiseMode {
   RandomAlnum,
   Consistent,
   Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadFilenamePolicy {
   pub mode:                 FilenameAnonymiseMode,
   pub name_length:          u8,
   pub consistent_name:      String,
   pub anonymise_by_default: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerSendEvent {
   GifUrl(String),
   StickerId(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum PickerVerdict {
   #[default]
   Pass,
   InsertIntoComposer(String),
   Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReactionKind {
   Normal,
   Burst,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetReactionsRoute {
   pub channel_id: String,
   pub message_id: String,
   pub emoji:      String,
   pub limit:      u8,
   pub kind:       ReactionKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchMessageEmbedsRoute {
   pub channel_id:      String,
   pub message_id:      String,
   pub suppress_embeds: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GuildNotificationPatch {
   pub suppress_everyone:     Option<bool>,
   pub suppress_roles:        Option<bool>,
   pub muted:                 Option<bool>,
   pub message_notifications: Option<u8>,
   pub mobile_push:           Option<bool>,
   pub mute_scheduled_events: Option<bool>,
   pub notify_highlights:     Option<u8>,
   pub flags:                 Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchGuildSettingsRoute {
   pub guild_id: String,
   pub patch:    GuildNotificationPatch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetMessageRoute {
   pub channel_id: String,
   pub message_id: String,
}

/// Closed allowlisted Discord REST routes exposed to ABI v2 plugins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestRoute {
   GetReactions(GetReactionsRoute),
   GetAuthSessions,
   GetMessage(GetMessageRoute),
   PatchMessageEmbeds(PatchMessageEmbedsRoute),
   PatchGuildSettings(PatchGuildSettingsRoute),
   GetUser(String),
   GetUserProfile(String, Option<String>),
   ListFriendInvites,
   CreateFriendInvite,
   RevokeFriendInvite(String),
   PutGuildIncidents(String, Option<String>, Option<String>),
   GreetChannel(String, String, Option<String>),
   /// Rings `(channel_id, recipients)`; sent through `host-rest::ring-call`.
   RingCall(String, Vec<String>),
}

/// Allowlisted route classes eligible for read-only REST response interception.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RestInterceptClass {
   ChannelMessages,
   MessageReactions,
   GuildProfile,
   UserProfile,
}

/// Declarative snapshot queries executed under host's read lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreQuery {
   User(String),
   Member(String, String),
   Role(String, String),
   Guild(String),
   GuildRoles(String),
   Channel(String),
   Relationship(String),
   ReadState(String),
   VoiceState(String, String),
   GuildList,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestResponse {
   pub status_code: u16,
   pub body_json:   String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestInterceptEvent {
   pub class:       RestInterceptClass,
   pub status_code: u16,
   pub channel_id:  Option<String>,
   pub guild_id:    Option<String>,
   pub body_json:   String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentPayload {
   pub content_type: Option<String>,
   pub bytes:        Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreSnapshotEntry {
   pub query_index:   u16,
   pub found:         bool,
   pub snapshot_json: Option<String>,
}
