//! `READY`, `READY_SUPPLEMENTAL` and `GUILD_CREATE` too long for plugins to
//! read at once.
//!
//! Discord itself may leave servers out of `READY` as `unavailable` and send a
//! `GUILD_CREATE` for each of them, so plugins know that form.

#![forbid(unsafe_code)]

use std::{
   borrow::Cow,
   sync::{
      Arc,
      OnceLock,
   },
};

use phencord_sdk::types::GatewayEvent;
use serde_json::Value;

use super::json::{
   Object,
   object,
   take_list,
};
use crate::limits::MAX_READING_BYTES;

/// Longer events are taken apart.
pub const MAX_GATEWAY_LARGE_PAYLOAD_BYTES: usize = 400 * 1024;
/// Plugins get no longer part. Their budget does not grow beyond, see
/// [`CallBudget::reading`](crate::CallBudget::reading).
pub(crate) const MAX_PART_BYTES: usize = MAX_READING_BYTES;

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
/// Where `READY` may bring a new token for the account.
const TOKEN: &str = "auth_token";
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
   // Without them a channel looks open to everybody.
   "permission_overwrites",
];
/// What people keep in a `READY` that is too long even without its servers.
const USER_FIELDS: &[&str] = &[
   "id",
   "username",
   "global_name",
   "avatar",
   "discriminator",
   "bot",
];

/// An event plugins get in parts. The first plugin that takes it takes it apart
/// for all of them, that is too much work for the thread that heard it.
pub(crate) struct LongEvent {
   whole: GatewayEvent,
   parts: OnceLock<Vec<Arc<GatewayEvent>>>,
}

impl LongEvent {
   /// Returns a short `event` as it is.
   pub(crate) fn new(event: GatewayEvent) -> Result<Self, GatewayEvent> {
      let has_parts = matches!(
         event.name.as_str(),
         "READY" | "READY_SUPPLEMENTAL" | "GUILD_CREATE"
      );
      if has_parts && event.payload_json.len() > MAX_GATEWAY_LARGE_PAYLOAD_BYTES {
         Ok(Self {
            whole: event,
            parts: OnceLock::new(),
         })
      } else {
         Err(event)
      }
   }

   pub(crate) fn whole(&self) -> &GatewayEvent {
      &self.whole
   }

   pub(crate) fn parts(
      &self,
      take_apart: impl FnOnce(GatewayEvent) -> Vec<Arc<GatewayEvent>>,
   ) -> &[Arc<GatewayEvent>] {
      self.parts.get_or_init(|| take_apart(self.whole.clone()))
   }
}

/// `event` the way plugins get it: in one piece if it is short.
pub(crate) fn parts(mut event: GatewayEvent) -> Vec<GatewayEvent> {
   if event.name == "READY" {
      if let Cow::Owned(payload) = without_token(&event.payload_json) {
         event.payload_json = payload;
      }
   }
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
         let shortened = match name {
            "GUILD_CREATE" if payload_json.len() > MAX_GATEWAY_LARGE_PAYLOAD_BYTES => {
               keep_only(&mut payload, "channels", CHANNEL_FIELDS)
            },
            "READY" if payload_json.len() > MAX_PART_BYTES => {
               keep_only(&mut payload, "users", USER_FIELDS)
            },
            _ => false,
         };
         if shortened {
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

/// `ready` without the token of the account, which is nothing for plugins and
/// not kept.
pub(super) fn without_token(ready: &str) -> Cow<'_, str> {
   if !ready.contains(TOKEN) {
      return Cow::Borrowed(ready);
   }
   let mut ready: Object = serde_json::from_str(ready).unwrap_or_default();
   ready.remove(TOKEN);
   Cow::Owned(to_json(&ready))
}

fn to_json(object: &Object) -> String {
   // Only maps with other keys than text fail.
   serde_json::to_string(object).unwrap_or_default()
}

fn split_ready(mut ready: Object) -> Vec<(&'static str, Object)> {
   let guilds = take_list(&mut ready, "guilds");
   ready.retain(|key, _| READY_FIELDS.contains(&key.as_str()));
   let mut later = Vec::new();
   let mut named = Vec::new();
   for (at, guild) in guilds.into_iter().enumerate() {
      let mut guild = match guild {
         Value::Object(guild) => guild,
         // `merged_members` goes by the place in the list.
         unknown => {
            named.push(unknown);
            continue;
         },
      };
      let mut name: Object = guild
         .iter()
         .filter(|(key, _)| !GUILD_LISTS.contains(&key.as_str()))
         .map(|(key, value)| (key.clone(), value.clone()))
         .collect();
      if name.insert("unavailable".into(), true.into()) != Some(Value::Bool(true)) {
         guild
            .entry("members")
            .or_insert_with(|| own_membership(&ready, at).into());
         later.push(("GUILD_CREATE", guild));
      }
      named.push(Value::Object(name));
   }
   ready.insert("guilds".into(), named.into());
   let mut parts = vec![("READY", ready)];
   parts.append(&mut later);
   parts
}

/// What `READY` keeps in `merged_members` for the server at `at`, the way a
/// server that comes by itself brings it.
fn own_membership(ready: &Object, at: usize) -> Vec<Value> {
   // With name and avatar, or plugins take the account for one that has none.
   let mut me = ready.get("user").cloned().map(object).unwrap_or_default();
   me.retain(|key, _| USER_FIELDS.contains(&key.as_str()));
   ready
      .get("merged_members")
      .and_then(|servers| servers.get(at)?.as_array())
      .into_iter()
      .flatten()
      .filter_map(Value::as_object)
      .cloned()
      .map(|mut member| {
         if member
            .get("user_id")
            .is_some_and(|id| me.get("id") == Some(id))
         {
            member.remove("user_id");
            member.insert("user".into(), me.clone().into());
         }
         member.into()
      })
      .collect()
}

/// Leaves only `fields` of the objects in `list`.
fn keep_only(payload: &mut Object, list: &str, fields: &[&str]) -> bool {
   let Some(Value::Array(items)) = payload.get_mut(list) else {
      return false;
   };
   for item in items.iter_mut().filter_map(Value::as_object_mut) {
      item.retain(|key, _| fields.contains(&key.as_str()));
   }
   true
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
