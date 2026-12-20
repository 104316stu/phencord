//! Safe conversions for ABI v2 composer, REST allowlist, store snapshot, and async types.

#![forbid(unsafe_code)]

use phencord_sdk::types_v2_rest as st;

use crate::bindings_v2::exports::phencord::plugin0_2_0::{
    guest_async as wg_async, guest_composer as wg_comp,
};
use crate::bindings_v2::phencord::plugin0_2_0::{host_composer as wh_comp, host_rest as wh_rest};

pub(crate) fn upload_filename_policy_from_wit(
    p: wh_comp::UploadFilenamePolicy,
) -> st::UploadFilenamePolicy {
    let mode = match p.mode {
        wh_comp::FilenameAnonymiseMode::RandomAlnum => st::FilenameAnonymiseMode::RandomAlnum,
        wh_comp::FilenameAnonymiseMode::Consistent => st::FilenameAnonymiseMode::Consistent,
        wh_comp::FilenameAnonymiseMode::Timestamp => st::FilenameAnonymiseMode::Timestamp,
    };
    st::UploadFilenamePolicy {
        mode,
        name_length: p.name_length,
        consistent_name: p.consistent_name,
        anonymise_by_default: p.anonymise_by_default,
    }
}

pub(crate) fn picker_send_event_to_wit(ev: &st::PickerSendEvent) -> wg_comp::PickerSendEvent {
    match ev {
        st::PickerSendEvent::GifUrl(u) => wg_comp::PickerSendEvent::GifUrl(u.clone()),
        st::PickerSendEvent::StickerId(id) => wg_comp::PickerSendEvent::StickerId(id.clone()),
    }
}

pub(crate) fn picker_verdict_from_wit(v: wg_comp::PickerVerdict) -> st::PickerVerdict {
    match v {
        wg_comp::PickerVerdict::Pass => st::PickerVerdict::Pass,
        wg_comp::PickerVerdict::InsertIntoComposer(s) => st::PickerVerdict::InsertIntoComposer(s),
        wg_comp::PickerVerdict::Block => st::PickerVerdict::Block,
    }
}

pub(crate) fn rest_route_from_wit(r: wh_rest::RestRoute) -> st::RestRoute {
    match r {
        wh_rest::RestRoute::GetReactions(g) => st::RestRoute::GetReactions(st::GetReactionsRoute {
            channel_id: g.channel_id,
            message_id: g.message_id,
            emoji: g.emoji,
            limit: g.limit,
            kind: match g.kind {
                wh_rest::ReactionKind::Normal => st::ReactionKind::Normal,
                wh_rest::ReactionKind::Burst => st::ReactionKind::Burst,
            },
        }),
        wh_rest::RestRoute::GetAuthSessions => st::RestRoute::GetAuthSessions,
        wh_rest::RestRoute::GetMessage(m) => st::RestRoute::GetMessage(st::GetMessageRoute {
            channel_id: m.channel_id,
            message_id: m.message_id,
        }),
        wh_rest::RestRoute::PatchMessageEmbeds(p) => {
            st::RestRoute::PatchMessageEmbeds(st::PatchMessageEmbedsRoute {
                channel_id: p.channel_id,
                message_id: p.message_id,
                suppress_embeds: p.suppress_embeds,
            })
        }
        wh_rest::RestRoute::PatchGuildSettings(g) => {
            st::RestRoute::PatchGuildSettings(st::PatchGuildSettingsRoute {
                guild_id: g.guild_id,
                patch: st::GuildNotificationPatch {
                    suppress_everyone: g.patch.suppress_everyone,
                    suppress_roles: g.patch.suppress_roles,
                    muted: g.patch.muted,
                    message_notifications: g.patch.message_notifications,
                    mobile_push: g.patch.mobile_push,
                    mute_scheduled_events: g.patch.mute_scheduled_events,
                    notify_highlights: g.patch.notify_highlights,
                    flags: g.patch.flags,
                },
            })
        }
        wh_rest::RestRoute::GetUser(uid) => st::RestRoute::GetUser(uid),
        wh_rest::RestRoute::GetUserProfile((uid, gid)) => st::RestRoute::GetUserProfile(uid, gid),
        wh_rest::RestRoute::ListFriendInvites => st::RestRoute::ListFriendInvites,
        wh_rest::RestRoute::CreateFriendInvite => st::RestRoute::CreateFriendInvite,
        wh_rest::RestRoute::RevokeFriendInvite(code) => st::RestRoute::RevokeFriendInvite(code),
        wh_rest::RestRoute::PutGuildIncidents((gid, inv, dms)) => {
            st::RestRoute::PutGuildIncidents(gid, inv, dms)
        }
        wh_rest::RestRoute::GreetChannel((cid, sid, reply)) => {
            st::RestRoute::GreetChannel(cid, sid, reply)
        }
    }
}

pub(crate) fn rest_intercept_class_from_wit(
    c: wh_rest::RestInterceptClass,
) -> st::RestInterceptClass {
    match c {
        wh_rest::RestInterceptClass::ChannelMessages => st::RestInterceptClass::ChannelMessages,
        wh_rest::RestInterceptClass::MessageReactions => st::RestInterceptClass::MessageReactions,
        wh_rest::RestInterceptClass::GuildProfile => st::RestInterceptClass::GuildProfile,
        wh_rest::RestInterceptClass::UserProfile => st::RestInterceptClass::UserProfile,
    }
}

pub(crate) fn rest_intercept_class_to_wit(
    c: st::RestInterceptClass,
) -> wh_rest::RestInterceptClass {
    match c {
        st::RestInterceptClass::ChannelMessages => wh_rest::RestInterceptClass::ChannelMessages,
        st::RestInterceptClass::MessageReactions => wh_rest::RestInterceptClass::MessageReactions,
        st::RestInterceptClass::GuildProfile => wh_rest::RestInterceptClass::GuildProfile,
        st::RestInterceptClass::UserProfile => wh_rest::RestInterceptClass::UserProfile,
    }
}

pub(crate) fn store_query_from_wit(q: wh_rest::StoreQuery) -> st::StoreQuery {
    match q {
        wh_rest::StoreQuery::User(id) => st::StoreQuery::User(id),
        wh_rest::StoreQuery::Member((g, u)) => st::StoreQuery::Member(g, u),
        wh_rest::StoreQuery::Role((g, r)) => st::StoreQuery::Role(g, r),
        wh_rest::StoreQuery::Guild(g) => st::StoreQuery::Guild(g),
        wh_rest::StoreQuery::GuildRoles(g) => st::StoreQuery::GuildRoles(g),
        wh_rest::StoreQuery::Channel(c) => st::StoreQuery::Channel(c),
        wh_rest::StoreQuery::Relationship(u) => st::StoreQuery::Relationship(u),
        wh_rest::StoreQuery::ReadState(c) => st::StoreQuery::ReadState(c),
        wh_rest::StoreQuery::VoiceState((g, u)) => st::StoreQuery::VoiceState(g, u),
        wh_rest::StoreQuery::GuildList => st::StoreQuery::GuildList,
    }
}

pub(crate) fn rest_response_to_wit(r: &st::RestResponse) -> wg_async::RestResponse {
    wg_async::RestResponse {
        status_code: r.status_code,
        body_json: r.body_json.clone(),
    }
}

pub(crate) fn rest_intercept_event_to_wit(
    e: &st::RestInterceptEvent,
) -> wg_async::RestInterceptEvent {
    wg_async::RestInterceptEvent {
        class: rest_intercept_class_to_wit(e.class),
        status_code: e.status_code,
        channel_id: e.channel_id.clone(),
        guild_id: e.guild_id.clone(),
        body_json: e.body_json.clone(),
    }
}

pub(crate) fn attachment_payload_to_wit(p: &st::AttachmentPayload) -> wg_async::AttachmentPayload {
    wg_async::AttachmentPayload {
        content_type: p.content_type.clone(),
        bytes: p.bytes.clone(),
    }
}

pub(crate) fn store_snapshot_entry_to_wit(
    e: &st::StoreSnapshotEntry,
) -> wg_async::StoreSnapshotEntry {
    wg_async::StoreSnapshotEntry {
        query_index: e.query_index,
        found: e.found,
        snapshot_json: e.snapshot_json.clone(),
    }
}
