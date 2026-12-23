//! `READY`, `READY_SUPPLEMENTAL` and `GUILD_CREATE` too long for plugins to
//! read at once.
//!
//! Discord itself may leave servers out of `READY` as `unavailable` and send a
//! `GUILD_CREATE` for each of them, so plugins know that form.

#![forbid(unsafe_code)]

use phencord_sdk::types::GatewayEvent;
use serde_json::Value;

use super::json::Object;

/// Longer events are taken apart.
pub const MAX_GATEWAY_LARGE_PAYLOAD_BYTES: usize = 400 * 1024;
/// Plugins get no longer part. Their budget does not grow beyond, see
/// [`CallBudget::reading`](crate::CallBudget::reading).
pub(crate) const MAX_PART_BYTES: usize = 1024 * 1024;

/// What a long `READY` keeps next to its servers.
const READY_FIELDS: &[&str] = &[
   "v",
   "user",
   "users",
   "relationships",
   "private_channels",
   "merged_members",
   "presences",
   "sessions",
   "session_id",
   "session_type",
   "auth_session_id_hash",
   "user_settings_proto",
   "user_guild_settings",
   "country_code",
];
/// Lists of a server that its `GUILD_CREATE` brings.
const GUILD_LISTS: &[&str] = &[
   "channels",
   "threads",
   "roles",
   "emojis",
   "stickers",
   "members",
   "presences",
   "voice_states",
   "stage_instances",
   "guild_scheduled_events",
   "embedded_activities",
   "soundboard_sounds",
   "partial_updates",
];
/// What a channel of a long `GUILD_CREATE` keeps.
const CHANNEL_FIELDS: &[&str] = &[
   "id",
   "type",
   "name",
   "guild_id",
   "parent_id",
   "position",
   "flags",
   "nsfw",
   "rate_limit_per_user",
   "user_limit",
   "owner_id",
   "thread_metadata",
];

/// `event` the way plugins get it: in one piece if it is short.
pub(crate) fn parts(event: GatewayEvent) -> Vec<GatewayEvent> {
   let split = match event.name.as_str() {
      _ if event.payload_json.len() <= MAX_GATEWAY_LARGE_PAYLOAD_BYTES => None,
      "READY" => Some(split_ready as fn(Object) -> Vec<(&'static str, Object)>),
      "READY_SUPPLEMENTAL" => Some(shorten_supplemental as _),
      "GUILD_CREATE" => Some((|guild| vec![("GUILD_CREATE", guild)]) as _),
      _ => None,
   };
   let Some(split) = split else {
      return vec![event];
   };
   let Ok(payload) = serde_json::from_str(&event.payload_json) else {
      return vec![event];
   };
   split(payload)
      .into_iter()
      .map(|(name, mut payload)| {
         let mut payload_json = to_json(&payload);
         if name == "GUILD_CREATE" && payload_json.len() > MAX_GATEWAY_LARGE_PAYLOAD_BYTES {
            shorten_channels(&mut payload);
            payload_json = to_json(&payload);
         }
         GatewayEvent {
            name: name.to_owned(),
            payload_json,
            current_user_id: event.current_user_id.clone(),
         }
      })
      .collect()
}

fn to_json(object: &Object) -> String {
   // Only maps with other keys than text fail.
   serde_json::to_string(object).unwrap_or_default()
}

fn split_ready(mut ready: Object) -> Vec<(&'static str, Object)> {
   let guilds = ready.remove("guilds");
   ready.retain(|key, _| READY_FIELDS.contains(&key.as_str()));
   let mut later = Vec::new();
   let mut named = Vec::new();
   for guild in guilds
      .as_ref()
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
   {
      let Value::Object(guild) = guild else {
         continue;
      };
      let mut name: Object = guild
         .iter()
         .filter(|(key, _)| !GUILD_LISTS.contains(&key.as_str()))
         .map(|(key, value)| (key.clone(), value.clone()))
         .collect();
      if name.insert("unavailable".into(), true.into()) != Some(Value::Bool(true)) {
         later.push(("GUILD_CREATE", guild.clone()));
      }
      named.push(Value::Object(name));
   }
   ready.insert("guilds".into(), named.into());
   let mut parts = vec![("READY", ready)];
   parts.append(&mut later);
   parts
}

fn shorten_channels(guild: &mut Object) {
   if let Some(Value::Array(channels)) = guild.get_mut("channels") {
      for channel in channels.iter_mut().filter_map(Value::as_object_mut) {
         channel.retain(|key, _| CHANNEL_FIELDS.contains(&key.as_str()));
      }
   }
}

/// What people in servers do makes most of it.
fn shorten_supplemental(mut supplemental: Object) -> Vec<(&'static str, Object)> {
   supplemental.remove("merged_members");
   let of_guilds = supplemental
      .get_mut("merged_presences")
      .and_then(|presences| presences.get_mut("guilds"))
      .and_then(Value::as_array_mut);
   for presence in of_guilds
      .into_iter()
      .flatten()
      .filter_map(Value::as_array_mut)
      .flatten()
      .filter_map(Value::as_object_mut)
   {
      presence.remove("activities");
   }
   vec![("READY_SUPPLEMENTAL", supplemental)]
}
