//! What the plugin reads of Discord's messages and events.

#![forbid(unsafe_code)]

use phencord_sdk::helpers::deserialize_opt_id;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct WireUser {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:          Option<String>,
   pub username:    Option<String>,
   pub global_name: Option<String>,
}

#[derive(Default, Deserialize)]
pub struct WireMessage {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:                 Option<String>,
   pub author:             Option<WireUser>,
   pub referenced_message: Option<Box<WireMessage>>,
}

#[derive(Deserialize)]
pub struct Relationship {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub id:       Option<String>,
   pub nickname: Option<String>,
}

#[derive(Default, Deserialize)]
pub struct ReadyPayload {
   #[serde(default)]
   pub relationships: Vec<Relationship>,
}
