//! Pure-safe REST route builder and declarative `StoreQuery` JSON serializer
//! for `wasm_v2_io`.

#![forbid(unsafe_code)]
// Glue entrypoints consumed by `wasm_bridge` after Stage 0C-1 merges.
#![cfg_attr(not(test), allow(dead_code))]

use std::collections::HashMap;

use phencord_sdk::{
   types::HostError,
   types_v2_rest::{
      GetReactionsRoute,
      GuildNotificationPatch,
      ReactionKind,
      RestInterceptClass,
      RestResponse,
      RestRoute,
      StoreQuery,
      StoreSnapshotEntry,
   },
};
use phencord_wasm_host::security_v2::MAX_STORE_READ_BATCH;
use serde_json::{
   Map,
   Value,
   json,
};

use crate::{
   plugins::api::actions::{
      Method,
      StoreChannel,
      StoreGuild,
      StoreMember,
      StoreReadState,
      StoreRelationship,
      StoreRole,
      StoreUser,
      StoreView,
      StoreVoiceState,
   },
   rest_intercept::RestInterceptClass as HostInterceptClass,
};

const MSG_FLAG_SUPPRESS_EMBEDS: u64 = 1 << 2;
const UNKNOWN_MESSAGE: &str = r#"{"message":"Unknown Message","code":10008}"#;
const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
pub(crate) const MAX_STORE_ENTRY_BYTES: usize = 256 * 1024;
pub(crate) const MAX_STORE_BATCH_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_GUILD_ROLES: usize = 256;
pub(crate) const MAX_GUILD_CHANNELS: usize = 512;
pub(crate) const MAX_GUILD_LIST: usize = 512;
pub(crate) const MAX_MEMBER_ROLES: usize = 256;
pub(crate) const MAX_CHANNEL_RECIPIENTS: usize = 128;

/// Minimal owned raw snapshot copied under Discord's `StoreReadGuard` before
/// releasing the lock and serializing JSON.
#[cfg_attr(test, derive(Clone))]
pub(crate) enum RawStoreResult {
   User(Option<StoreUser>),
   Member(Option<StoreMember>),
   Role(Option<StoreRole>),
   Guild(Option<StoreGuild>),
   GuildRoles(Vec<StoreRole>),
   Channel(Option<StoreChannel>),
   Relationship(Option<StoreRelationship>),
   ReadState(Option<StoreReadState>),
   VoiceState(Option<StoreVoiceState>),
   GuildList(Vec<u64>),
}

pub(crate) fn encode_reaction_emoji_segment(emoji: &str) -> String {
   let mut out = String::with_capacity(emoji.len());
   for &b in emoji.as_bytes() {
      if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b':') {
         out.push(b as char);
      } else {
         out.push('%');
         out.push(HEX_UPPER[(b >> 4) as usize] as char);
         out.push(HEX_UPPER[(b & 0x0F) as usize] as char);
      }
   }
   out
}

pub(crate) fn rest_intercept_class_bit(class: RestInterceptClass) -> u32 {
   match class {
      RestInterceptClass::ChannelMessages => HostInterceptClass::ChannelMessages.bit(),
      RestInterceptClass::MessageReactions => HostInterceptClass::MessageReactions.bit(),
      RestInterceptClass::GuildProfile => HostInterceptClass::GuildProfile.bit(),
      RestInterceptClass::UserProfile => HostInterceptClass::UserProfile.bit(),
   }
}

fn guild_patch_to_json(patch: &GuildNotificationPatch) -> Value {
   let mut obj = Map::new();
   if let Some(v) = patch.suppress_everyone {
      obj.insert("suppress_everyone".to_owned(), Value::Bool(v));
   }
   if let Some(v) = patch.suppress_roles {
      obj.insert("suppress_roles".to_owned(), Value::Bool(v));
   }
   if let Some(v) = patch.muted {
      obj.insert("muted".to_owned(), Value::Bool(v));
   }
   if let Some(v) = patch.message_notifications {
      obj.insert("message_notifications".to_owned(), Value::from(v));
   }
   if let Some(v) = patch.mobile_push {
      obj.insert("mobile_push".to_owned(), Value::Bool(v));
   }
   if let Some(v) = patch.mute_scheduled_events {
      obj.insert("mute_scheduled_events".to_owned(), Value::Bool(v));
   }
   if let Some(v) = patch.notify_highlights {
      obj.insert("notify_highlights".to_owned(), Value::from(v));
   }
   if let Some(v) = patch.flags {
      obj.insert("flags".to_owned(), Value::from(v));
   }
   Value::Object(obj)
}

/// Takes the message a plugin asked for out of the list Discord answers with.
/// The list holds the nearest message when the wanted one is gone, that is told
/// as `404`.
pub(crate) fn pick_message(message_id: &str, resp: RestResponse) -> RestResponse {
   if !(200..300).contains(&resp.status_code) {
      return resp;
   }
   let found = serde_json::from_str::<Vec<Value>>(&resp.body_json)
      .unwrap_or_default()
      .into_iter()
      .find(|m| m.get("id").and_then(Value::as_str) == Some(message_id));
   match found {
      Some(message) => {
         RestResponse {
            body_json: message.to_string(),
            ..resp
         }
      },
      None => {
         RestResponse {
            status_code: 404,
            body_json:   UNKNOWN_MESSAGE.to_owned(),
         }
      },
   }
}

/// Converts a validated `RestRoute` into `(Method, path, optional_json_body)`
/// and enforces `rest_intercept::is_blacklisted_path` on non-`@me`/non-auth
/// typed routes.
pub(crate) fn build_rest_request(
   route: &RestRoute,
) -> Result<(Method, String, Option<Value>), HostError> {
   match route {
      RestRoute::GetReactions(GetReactionsRoute {
         channel_id,
         message_id,
         emoji,
         limit,
         kind,
      }) => {
         let encoded = encode_reaction_emoji_segment(emoji);
         if encoded.is_empty() {
            return Err(HostError::InvalidArgument);
         }
         let query_kind = match kind {
            ReactionKind::Normal => "",
            ReactionKind::Burst => "&type=1",
         };
         let path = format!(
            "/channels/{channel_id}/messages/{message_id}/reactions/{encoded}?limit={limit}{query_kind}"
         );
         if crate::rest_intercept::is_blacklisted_path(&path) {
            return Err(HostError::PermissionDenied);
         }
         Ok((Method::Get, path, None))
      },
      RestRoute::GetAuthSessions => Ok((Method::Get, "/auth/sessions".to_owned(), None)),
      RestRoute::GetMessage(m) => {
         // Discord gives a message by its address only to bots.
         let path = format!(
            "/channels/{}/messages?limit=1&around={}",
            m.channel_id, m.message_id
         );
         if crate::rest_intercept::is_blacklisted_path(&path) {
            return Err(HostError::PermissionDenied);
         }
         Ok((Method::Get, path, None))
      },
      RestRoute::PatchMessageEmbeds(p) => {
         let path = format!("/channels/{}/messages/{}", p.channel_id, p.message_id);
         if crate::rest_intercept::is_blacklisted_path(&path) {
            return Err(HostError::PermissionDenied);
         }
         let flags = if p.suppress_embeds {
            MSG_FLAG_SUPPRESS_EMBEDS
         } else {
            0
         };
         Ok((Method::Patch, path, Some(json!({ "flags": flags }))))
      },
      RestRoute::PatchGuildSettings(g) => {
         let path = format!("/users/@me/guilds/{}/settings", g.guild_id);
         Ok((Method::Patch, path, Some(guild_patch_to_json(&g.patch))))
      },
      RestRoute::GetUser(uid) => {
         let path = format!("/users/{uid}");
         if crate::rest_intercept::is_blacklisted_path(&path) {
            return Err(HostError::PermissionDenied);
         }
         Ok((Method::Get, path, None))
      },
      RestRoute::GetUserProfile(uid, gid) => {
         let path = match gid {
            Some(g) => format!("/users/{uid}/profile?guild_id={g}"),
            None => format!("/users/{uid}/profile"),
         };
         if crate::rest_intercept::is_blacklisted_path(&path) {
            return Err(HostError::PermissionDenied);
         }
         Ok((Method::Get, path, None))
      },
      RestRoute::ListFriendInvites => Ok((Method::Get, "/users/@me/invites".to_owned(), None)),
      RestRoute::CreateFriendInvite => {
         Ok((
            Method::Post,
            "/users/@me/invites".to_owned(),
            Some(json!({})),
         ))
      },
      RestRoute::RevokeFriendInvite(code) => {
         Ok((Method::Delete, format!("/users/@me/invites/{code}"), None))
      },
      RestRoute::PutGuildIncidents(gid, inv, dms) => {
         let path = format!("/guilds/{gid}/incident-actions");
         if crate::rest_intercept::is_blacklisted_path(&path) {
            return Err(HostError::PermissionDenied);
         }
         let body = json!({
            "invites_disabled_until": inv,
            "dms_disabled_until": dms,
         });
         Ok((Method::Put, path, Some(body)))
      },
      RestRoute::GreetChannel(cid, sid, reply) => {
         let path = format!("/channels/{cid}/greet");
         if crate::rest_intercept::is_blacklisted_path(&path) {
            return Err(HostError::PermissionDenied);
         }
         let mut body = json!({
            "sticker_ids": [sid],
         });
         if let (Some(reply_id), Some(obj)) = (reply, body.as_object_mut()) {
            obj.insert(
               "allowed_mentions".to_owned(),
               json!({ "parse": [], "replied_user": false }),
            );
            obj.insert(
               "message_reference".to_owned(),
               json!({
                  "channel_id": cid,
                  "message_id": reply_id,
                  "fail_if_not_exists": false,
               }),
            );
         }
         Ok((Method::Post, path, Some(body)))
      },
      RestRoute::RingCall(cid, recipients) => {
         let path = format!("/channels/{cid}/call/ring");
         if crate::rest_intercept::is_blacklisted_path(&path) {
            return Err(HostError::PermissionDenied);
         }
         Ok((
            Method::Post,
            path,
            Some(json!({ "recipients": recipients })),
         ))
      },
   }
}

/// Copies minimal bounded raw snapshots while `StoreReadGuard` is held,
/// caching repeated guild/relationship/voice-state table reads across the
/// batch and performing ZERO JSON serialization under the lock.
pub(crate) fn snapshot_store_queries(
   view: &StoreView<'_>,
   queries: &[StoreQuery],
) -> Vec<RawStoreResult> {
   let mut out = Vec::with_capacity(queries.len().min(MAX_STORE_READ_BATCH));
   let mut roles_cache: HashMap<u64, Vec<StoreRole>> = HashMap::new();
   let mut voice_cache: HashMap<u64, Vec<StoreVoiceState>> = HashMap::new();
   let mut rel_cache: Option<Vec<StoreRelationship>> = None;

   for query in queries.iter().take(MAX_STORE_READ_BATCH) {
      let item = match query {
         StoreQuery::User(id) => {
            let uid = id.parse::<u64>().unwrap_or(0);
            RawStoreResult::User(view.user(uid))
         },
         StoreQuery::Member(gid, uid) => {
            let (g, u) = (gid.parse().unwrap_or(0), uid.parse().unwrap_or(0));
            RawStoreResult::Member(view.member(g, u).map(|mut m| {
               m.roles.truncate(MAX_MEMBER_ROLES);
               m
            }))
         },
         StoreQuery::Role(gid, rid) => {
            let (g, r) = (gid.parse().unwrap_or(0), rid.parse().unwrap_or(0));
            let roles = roles_cache.entry(g).or_insert_with(|| view.roles(g));
            RawStoreResult::Role(roles.iter().find(|role| role.id == r).cloned())
         },
         StoreQuery::Guild(gid) => {
            let g = gid.parse().unwrap_or(0);
            RawStoreResult::Guild(view.guild(g).map(|mut guild| {
               guild.channel_ids.truncate(MAX_GUILD_CHANNELS);
               guild
            }))
         },
         StoreQuery::GuildRoles(gid) => {
            let g = gid.parse().unwrap_or(0);
            let roles = roles_cache.entry(g).or_insert_with(|| view.roles(g));
            RawStoreResult::GuildRoles(roles.iter().take(MAX_GUILD_ROLES).cloned().collect())
         },
         StoreQuery::Channel(cid) => {
            let c = cid.parse().unwrap_or(0);
            RawStoreResult::Channel(view.channel(c).map(|mut ch| {
               ch.recipients.truncate(MAX_CHANNEL_RECIPIENTS);
               ch.permission_overwrites.truncate(128);
               ch
            }))
         },
         StoreQuery::Relationship(uid) => {
            let u = uid.parse().unwrap_or(0);
            let rels = rel_cache.get_or_insert_with(|| view.relationships());
            RawStoreResult::Relationship(rels.iter().find(|r| r.user_id == u).cloned())
         },
         StoreQuery::ReadState(cid) => {
            let c = cid.parse().unwrap_or(0);
            RawStoreResult::ReadState(view.read_state(c))
         },
         StoreQuery::VoiceState(gid, uid) => {
            let (g, u) = (gid.parse().unwrap_or(0), uid.parse().unwrap_or(0));
            let states = voice_cache.entry(g).or_insert_with(|| view.voice_states(g));
            RawStoreResult::VoiceState(states.iter().find(|vs| vs.user_id == u).cloned())
         },
         StoreQuery::GuildList => {
            let mut ids = view.guild_ids();
            ids.truncate(MAX_GUILD_LIST);
            RawStoreResult::GuildList(ids)
         },
      };
      out.push(item);
   }
   out
}

fn role_to_json(role: &StoreRole) -> Value {
   json!({
      "id": role.id.to_string(),
      "name": role.name,
      "permissions": role.permissions.to_string(),
      "icon": role.icon,
      "unicode_emoji": role.unicode_emoji,
      "color": role.color,
      "primary_color": role.primary_color,
      "position": role.position,
      "hoist": role.hoist,
   })
}

/// Serializes raw store snapshots strictly AFTER `StoreReadGuard` is released,
/// enforcing per-entry (`256 KiB`) and total-batch (`1 MiB`) JSON byte caps.
pub(crate) fn serialize_store_snapshots(
   raw: Vec<RawStoreResult>,
) -> Result<Vec<StoreSnapshotEntry>, HostError> {
   let mut out = Vec::with_capacity(raw.len());
   let mut total_bytes = 0usize;

   for (idx, item) in raw.into_iter().enumerate() {
      let val =
         match item {
            RawStoreResult::User(u) => {
               u.map(|u| {
                  json!({
                     "id": u.id.to_string(),
                     "username": u.username,
                     "global_name": u.global_name,
                     "avatar": u.avatar,
                     "banner": u.banner,
                     "avatar_decoration_asset": u.avatar_decoration_asset,
                     "bot": u.bot,
                     "discriminator": u.discriminator,
                     "public_flags": u.public_flags,
                  })
               })
            },
            RawStoreResult::Member(m) => {
               m.map(|m| {
                  json!({
                     "user_id": m.user_id.to_string(),
                     "nick": m.nick,
                     "roles": m.roles.iter().map(u64::to_string).collect::<Vec<_>>(),
                     "joined_at_us": m.joined_at_us,
                     "communication_disabled_until_us": m.communication_disabled_until_us,
                  })
               })
            },
            RawStoreResult::Role(r) => r.as_ref().map(role_to_json),
            RawStoreResult::Guild(g) => g.map(|guild| {
               json!({
                  "id": guild.id.to_string(),
                  "name": guild.name,
                  "owner_id": guild.owner_id.to_string(),
                  "icon": guild.icon,
                  "banner": guild.banner,
                  "preferred_locale": guild.preferred_locale,
                  "premium_tier": guild.premium_tier,
                  "member_count": guild.member_count,
                  "joined_at_ms": guild.joined_at_ms,
                  "channel_ids": guild.channel_ids.iter().map(u64::to_string).collect::<Vec<_>>(),
               })
            }),
            RawStoreResult::GuildRoles(roles) => {
               Some(Value::Array(roles.iter().map(role_to_json).collect()))
            },
            RawStoreResult::Channel(c) => {
               c.map(|ch| {
                  json!({
                     "id": ch.id.to_string(),
                     "guild_id": ch.guild_id.map(|id| id.to_string()),
                     "parent_id": ch.parent_id.map(|id| id.to_string()),
                     "last_message_id": ch.last_message_id.map(|id| id.to_string()),
                     "owner_id": ch.owner_id.map(|id| id.to_string()),
                     "name": ch.name,
                     "icon": ch.icon,
                     "recipients": ch.recipients.iter().map(u64::to_string).collect::<Vec<_>>(),
                     "permission_overwrites": ch.permission_overwrites.iter().map(|ow| {
                        json!({
                           "id": ow.id.to_string(),
                           "kind": ow.kind,
                           "allow": ow.allow.to_string(),
                           "deny": ow.deny.to_string(),
                        })
                     }).collect::<Vec<_>>(),
                     "position": ch.position,
                     "kind": ch.kind,
                     "nsfw": ch.nsfw,
                  })
               })
            },
            RawStoreResult::Relationship(r) => {
               r.map(|r| {
                  json!({
                     "user_id": r.user_id.to_string(),
                     "kind": r.kind,
                     "nickname": r.nickname,
                     "since": r.since,
                  })
               })
            },
            RawStoreResult::ReadState(rs) => {
               rs.map(|rs| {
                  json!({
                     "channel_id": rs.channel_id.to_string(),
                     "last_message_id": rs.last_message_id.map(|id| id.to_string()),
                     "last_pin_us": rs.last_pin_us,
                     "mention_count": rs.mention_count,
                  })
               })
            },
            RawStoreResult::VoiceState(vs) => {
               vs.map(|vs| {
                  json!({
                     "user_id": vs.user_id.to_string(),
                     "channel_id": vs.channel_id.to_string(),
                     "self_mute": vs.self_mute,
                     "self_stream": vs.self_stream,
                  })
               })
            },
            RawStoreResult::GuildList(ids) => {
               let strs: Vec<String> = ids.into_iter().map(|id| id.to_string()).collect();
               Some(json!(strs))
            },
         };
      let (found, snapshot_json) = match val {
         Some(v) => {
            let json_str = serde_json::to_string(&v).map_err(|_| HostError::Internal)?;
            if json_str.len() > MAX_STORE_ENTRY_BYTES {
               return Err(HostError::LimitExceeded);
            }
            total_bytes = total_bytes.saturating_add(json_str.len());
            if total_bytes > MAX_STORE_BATCH_BYTES {
               return Err(HostError::LimitExceeded);
            }
            (true, Some(json_str))
         },
         None => (false, None),
      };
      out.push(StoreSnapshotEntry {
         query_index: u16::try_from(idx).unwrap_or(u16::MAX),
         found,
         snapshot_json,
      });
   }
   Ok(out)
}
