//! What `mentionAvatars` reads of a message, a person and a role.

#![forbid(unsafe_code)]

use phencord_sdk::helpers::deserialize_opt_id;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct WireUser {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   pub username:    Option<String>,
   pub global_name: Option<String>,
   pub avatar:      Option<String>,
}

/// What Discord knows about somebody on a server.
#[derive(Deserialize)]
pub struct WireMember {
   pub nick: Option<String>,
}

#[derive(Deserialize)]
pub struct MemberEvent {
   pub guild_id: String,
   pub nick:     Option<String>,
   pub user:     WireUser,
}

#[derive(Deserialize)]
pub struct WireMessage {
   pub author:   Option<WireUser>,
   pub mentions: Option<Vec<WireUser>>,
}

#[derive(Deserialize)]
pub struct WireRole {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:            Option<String>,
   pub name:          Option<String>,
   pub icon:          Option<String>,
   pub unicode_emoji: Option<String>,
}

#[derive(Deserialize)]
pub struct RoleEvent {
   pub role: WireRole,
}
