//! Pure-safe conversions for ABI v2 composer, REST allowlist, store snapshot,
//! and async types.

#![forbid(unsafe_code)]

use super::bindings_v2::{
   exports::phencord::plugin0_3_0::{
      guest_async as wg_async,
      guest_composer as wg_comp,
   },
   phencord::plugin0_3_0::{
      host_composer as wh_comp,
      host_rest as wh_rest,
   },
};
use crate::{
   types::HostError,
   types_v2_rest as st,
};

impl From<&st::UploadFilenamePolicy> for wh_comp::UploadFilenamePolicy {
   fn from(p: &st::UploadFilenamePolicy) -> Self {
      let mode = match p.mode {
         st::FilenameAnonymiseMode::RandomAlnum => wh_comp::FilenameAnonymiseMode::RandomAlnum,
         st::FilenameAnonymiseMode::Consistent => wh_comp::FilenameAnonymiseMode::Consistent,
         st::FilenameAnonymiseMode::Timestamp => wh_comp::FilenameAnonymiseMode::Timestamp,
      };
      Self {
         mode,
         name_length: p.name_length,
         consistent_name: p.consistent_name.clone(),
         anonymise_by_default: p.anonymise_by_default,
      }
   }
}

impl From<wg_comp::PickerSendEvent> for st::PickerSendEvent {
   fn from(ev: wg_comp::PickerSendEvent) -> Self {
      match ev {
         wg_comp::PickerSendEvent::GifUrl(u) => Self::GifUrl(u),
         wg_comp::PickerSendEvent::StickerId(id) => Self::StickerId(id),
      }
   }
}

impl From<st::PickerVerdict> for wg_comp::PickerVerdict {
   fn from(v: st::PickerVerdict) -> Self {
      match v {
         st::PickerVerdict::Pass => Self::Pass,
         st::PickerVerdict::InsertIntoComposer(s) => Self::InsertIntoComposer(s),
         st::PickerVerdict::Block => Self::Block,
      }
   }
}

/// Fails for a route that has a host function of its own.
impl TryFrom<&st::RestRoute> for wh_rest::RestRoute {
   type Error = HostError;

   fn try_from(r: &st::RestRoute) -> Result<Self, Self::Error> {
      Ok(match r {
         st::RestRoute::GetReactions(g) => {
            Self::GetReactions(wh_rest::GetReactionsRoute {
               channel_id: g.channel_id.clone(),
               message_id: g.message_id.clone(),
               emoji:      g.emoji.clone(),
               limit:      g.limit,
               kind:       match g.kind {
                  st::ReactionKind::Normal => wh_rest::ReactionKind::Normal,
                  st::ReactionKind::Burst => wh_rest::ReactionKind::Burst,
               },
            })
         },
         st::RestRoute::GetAuthSessions => Self::GetAuthSessions,
         st::RestRoute::GetMessage(m) => {
            Self::GetMessage(wh_rest::GetMessageRoute {
               channel_id: m.channel_id.clone(),
               message_id: m.message_id.clone(),
            })
         },
         st::RestRoute::PatchMessageEmbeds(p) => {
            Self::PatchMessageEmbeds(wh_rest::PatchMessageEmbedsRoute {
               channel_id:      p.channel_id.clone(),
               message_id:      p.message_id.clone(),
               suppress_embeds: p.suppress_embeds,
            })
         },
         st::RestRoute::PatchGuildSettings(g) => {
            Self::PatchGuildSettings(wh_rest::PatchGuildSettingsRoute {
               guild_id: g.guild_id.clone(),
               patch:    wh_rest::GuildNotificationPatch {
                  suppress_everyone:     g.patch.suppress_everyone,
                  suppress_roles:        g.patch.suppress_roles,
                  muted:                 g.patch.muted,
                  message_notifications: g.patch.message_notifications,
                  mobile_push:           g.patch.mobile_push,
                  mute_scheduled_events: g.patch.mute_scheduled_events,
                  notify_highlights:     g.patch.notify_highlights,
                  flags:                 g.patch.flags,
               },
            })
         },
         st::RestRoute::GetUser(uid) => Self::GetUser(uid.clone()),
         st::RestRoute::GetUserProfile(uid, gid) => {
            Self::GetUserProfile((uid.clone(), gid.clone()))
         },
         st::RestRoute::ListFriendInvites => Self::ListFriendInvites,
         st::RestRoute::CreateFriendInvite => Self::CreateFriendInvite,
         st::RestRoute::RevokeFriendInvite(code) => Self::RevokeFriendInvite(code.clone()),
         st::RestRoute::PutGuildIncidents(gid, inv, dms) => {
            Self::PutGuildIncidents((gid.clone(), inv.clone(), dms.clone()))
         },
         st::RestRoute::GreetChannel(cid, sid, reply) => {
            Self::GreetChannel((cid.clone(), sid.clone(), reply.clone()))
         },
         st::RestRoute::RingCall(..) => return Err(HostError::InvalidArgument),
      })
   }
}

impl From<st::RestInterceptClass> for wh_rest::RestInterceptClass {
   fn from(c: st::RestInterceptClass) -> Self {
      match c {
         st::RestInterceptClass::ChannelMessages => Self::ChannelMessages,
         st::RestInterceptClass::MessageReactions => Self::MessageReactions,
         st::RestInterceptClass::GuildProfile => Self::GuildProfile,
         st::RestInterceptClass::UserProfile => Self::UserProfile,
      }
   }
}

impl From<wh_rest::RestInterceptClass> for st::RestInterceptClass {
   fn from(c: wh_rest::RestInterceptClass) -> Self {
      match c {
         wh_rest::RestInterceptClass::ChannelMessages => Self::ChannelMessages,
         wh_rest::RestInterceptClass::MessageReactions => Self::MessageReactions,
         wh_rest::RestInterceptClass::GuildProfile => Self::GuildProfile,
         wh_rest::RestInterceptClass::UserProfile => Self::UserProfile,
      }
   }
}

impl From<&st::StoreQuery> for wh_rest::StoreQuery {
   fn from(q: &st::StoreQuery) -> Self {
      match q {
         st::StoreQuery::User(id) => Self::User(id.clone()),
         st::StoreQuery::Member(g, u) => Self::Member((g.clone(), u.clone())),
         st::StoreQuery::Role(g, r) => Self::Role((g.clone(), r.clone())),
         st::StoreQuery::Guild(g) => Self::Guild(g.clone()),
         st::StoreQuery::GuildRoles(g) => Self::GuildRoles(g.clone()),
         st::StoreQuery::Channel(c) => Self::Channel(c.clone()),
         st::StoreQuery::Relationship(u) => Self::Relationship(u.clone()),
         st::StoreQuery::ReadState(c) => Self::ReadState(c.clone()),
         st::StoreQuery::VoiceState(g, u) => Self::VoiceState((g.clone(), u.clone())),
         st::StoreQuery::GuildList => Self::GuildList,
      }
   }
}

impl From<wg_async::RestResponse> for st::RestResponse {
   fn from(r: wg_async::RestResponse) -> Self {
      Self {
         status_code: r.status_code,
         body_json:   r.body_json,
      }
   }
}

impl From<wg_async::RestInterceptEvent> for st::RestInterceptEvent {
   fn from(e: wg_async::RestInterceptEvent) -> Self {
      Self {
         class:       e.class.into(),
         status_code: e.status_code,
         channel_id:  e.channel_id,
         guild_id:    e.guild_id,
         body_json:   e.body_json,
      }
   }
}

impl From<wg_async::AttachmentPayload> for st::AttachmentPayload {
   fn from(p: wg_async::AttachmentPayload) -> Self {
      Self {
         content_type: p.content_type,
         bytes:        p.bytes,
      }
   }
}

impl From<wg_async::StoreSnapshotEntry> for st::StoreSnapshotEntry {
   fn from(e: wg_async::StoreSnapshotEntry) -> Self {
      Self {
         query_index:   e.query_index,
         found:         e.found,
         snapshot_json: e.snapshot_json,
      }
   }
}
