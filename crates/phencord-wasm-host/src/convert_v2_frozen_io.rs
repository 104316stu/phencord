//! Pure-safe adapters between frozen `@0.2.0` and `@0.3.0` WIT types for
//! `host-composer`/`guest-composer`, `host-rest`/`guest-async`,
//! `host-presence`, and `host-system`.

#![forbid(unsafe_code)]

use crate::{
   bindings_v2::{
      exports::phencord::plugin0_2_0::{
         guest_async as g2_async,
         guest_composer as g2_comp,
      },
      phencord::plugin0_2_0::{
         host_composer as h2_comp,
         host_presence as h2_pres,
         host_rest as h2_rest,
         host_system as h2_sys,
      },
   },
   bindings_v3::{
      exports::phencord::plugin0_3_0::{
         guest_async as g3_async,
         guest_composer as g3_comp,
      },
      phencord::plugin0_3_0::{
         host_composer as h3_comp,
         host_presence as h3_pres,
         host_rest as h3_rest,
         host_system as h3_sys,
      },
   },
};

pub(crate) fn upload_filename_policy_v2_to_v3(
   p: h2_comp::UploadFilenamePolicy,
) -> h3_comp::UploadFilenamePolicy {
   let mode = match p.mode {
      h2_comp::FilenameAnonymiseMode::RandomAlnum => h3_comp::FilenameAnonymiseMode::RandomAlnum,
      h2_comp::FilenameAnonymiseMode::Consistent => h3_comp::FilenameAnonymiseMode::Consistent,
      h2_comp::FilenameAnonymiseMode::Timestamp => h3_comp::FilenameAnonymiseMode::Timestamp,
   };
   h3_comp::UploadFilenamePolicy {
      mode,
      name_length: p.name_length,
      consistent_name: p.consistent_name,
      anonymise_by_default: p.anonymise_by_default,
   }
}

pub(crate) fn picker_send_event_v3_to_v2(
   ev: &g3_comp::PickerSendEvent,
) -> g2_comp::PickerSendEvent {
   match ev {
      g3_comp::PickerSendEvent::GifUrl(u) => g2_comp::PickerSendEvent::GifUrl(u.clone()),
      g3_comp::PickerSendEvent::StickerId(id) => g2_comp::PickerSendEvent::StickerId(id.clone()),
   }
}

pub(crate) fn picker_verdict_v2_to_v3(v: g2_comp::PickerVerdict) -> g3_comp::PickerVerdict {
   match v {
      g2_comp::PickerVerdict::Pass => g3_comp::PickerVerdict::Pass,
      g2_comp::PickerVerdict::InsertIntoComposer(s) => {
         g3_comp::PickerVerdict::InsertIntoComposer(s)
      },
      g2_comp::PickerVerdict::Block => g3_comp::PickerVerdict::Block,
   }
}

pub(crate) fn rest_route_v2_to_v3(r: h2_rest::RestRoute) -> h3_rest::RestRoute {
   match r {
      h2_rest::RestRoute::GetReactions(g) => {
         h3_rest::RestRoute::GetReactions(h3_rest::GetReactionsRoute {
            channel_id: g.channel_id,
            message_id: g.message_id,
            emoji:      g.emoji,
            limit:      g.limit,
            kind:       match g.kind {
               h2_rest::ReactionKind::Normal => h3_rest::ReactionKind::Normal,
               h2_rest::ReactionKind::Burst => h3_rest::ReactionKind::Burst,
            },
         })
      },
      h2_rest::RestRoute::GetAuthSessions => h3_rest::RestRoute::GetAuthSessions,
      h2_rest::RestRoute::GetMessage(m) => {
         h3_rest::RestRoute::GetMessage(h3_rest::GetMessageRoute {
            channel_id: m.channel_id,
            message_id: m.message_id,
         })
      },
      h2_rest::RestRoute::PatchMessageEmbeds(p) => {
         h3_rest::RestRoute::PatchMessageEmbeds(h3_rest::PatchMessageEmbedsRoute {
            channel_id:      p.channel_id,
            message_id:      p.message_id,
            suppress_embeds: p.suppress_embeds,
         })
      },
      h2_rest::RestRoute::PatchGuildSettings(g) => {
         h3_rest::RestRoute::PatchGuildSettings(h3_rest::PatchGuildSettingsRoute {
            guild_id: g.guild_id,
            patch:    h3_rest::GuildNotificationPatch {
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
   }
}

pub(crate) fn rest_intercept_class_v2_to_v3(
   c: h2_rest::RestInterceptClass,
) -> h3_rest::RestInterceptClass {
   match c {
      h2_rest::RestInterceptClass::ChannelMessages => h3_rest::RestInterceptClass::ChannelMessages,
      h2_rest::RestInterceptClass::MessageReactions => {
         h3_rest::RestInterceptClass::MessageReactions
      },
      h2_rest::RestInterceptClass::GuildProfile => h3_rest::RestInterceptClass::GuildProfile,
      h2_rest::RestInterceptClass::UserProfile => h3_rest::RestInterceptClass::UserProfile,
   }
}

fn rest_intercept_class_v3_to_v2(c: h3_rest::RestInterceptClass) -> h2_rest::RestInterceptClass {
   match c {
      h3_rest::RestInterceptClass::ChannelMessages => h2_rest::RestInterceptClass::ChannelMessages,
      h3_rest::RestInterceptClass::MessageReactions => {
         h2_rest::RestInterceptClass::MessageReactions
      },
      h3_rest::RestInterceptClass::GuildProfile => h2_rest::RestInterceptClass::GuildProfile,
      h3_rest::RestInterceptClass::UserProfile => h2_rest::RestInterceptClass::UserProfile,
   }
}

pub(crate) fn store_query_v2_to_v3(q: h2_rest::StoreQuery) -> h3_rest::StoreQuery {
   match q {
      h2_rest::StoreQuery::User(id) => h3_rest::StoreQuery::User(id),
      h2_rest::StoreQuery::Member(v) => h3_rest::StoreQuery::Member(v),
      h2_rest::StoreQuery::Role(v) => h3_rest::StoreQuery::Role(v),
      h2_rest::StoreQuery::Guild(g) => h3_rest::StoreQuery::Guild(g),
      h2_rest::StoreQuery::GuildRoles(g) => h3_rest::StoreQuery::GuildRoles(g),
      h2_rest::StoreQuery::Channel(c) => h3_rest::StoreQuery::Channel(c),
      h2_rest::StoreQuery::Relationship(u) => h3_rest::StoreQuery::Relationship(u),
      h2_rest::StoreQuery::ReadState(c) => h3_rest::StoreQuery::ReadState(c),
      h2_rest::StoreQuery::VoiceState(v) => h3_rest::StoreQuery::VoiceState(v),
      h2_rest::StoreQuery::GuildList => h3_rest::StoreQuery::GuildList,
   }
}

pub(crate) fn rest_response_v3_to_v2(r: &g3_async::RestResponse) -> g2_async::RestResponse {
   g2_async::RestResponse {
      status_code: r.status_code,
      body_json:   r.body_json.clone(),
   }
}

pub(crate) fn rest_intercept_event_v3_to_v2(
   e: &g3_async::RestInterceptEvent,
) -> g2_async::RestInterceptEvent {
   g2_async::RestInterceptEvent {
      class:       rest_intercept_class_v3_to_v2(e.class),
      status_code: e.status_code,
      channel_id:  e.channel_id.clone(),
      guild_id:    e.guild_id.clone(),
      body_json:   e.body_json.clone(),
   }
}

pub(crate) fn attachment_payload_v3_to_v2(
   p: &g3_async::AttachmentPayload,
) -> g2_async::AttachmentPayload {
   g2_async::AttachmentPayload {
      content_type: p.content_type.clone(),
      bytes:        p.bytes.clone(),
   }
}

pub(crate) fn store_snapshot_entry_v3_to_v2(
   e: &g3_async::StoreSnapshotEntry,
) -> g2_async::StoreSnapshotEntry {
   g2_async::StoreSnapshotEntry {
      query_index:   e.query_index,
      found:         e.found,
      snapshot_json: e.snapshot_json.clone(),
   }
}

pub(crate) fn user_status_v2_to_v3(s: h2_pres::UserStatus) -> h3_pres::UserStatus {
   match s {
      h2_pres::UserStatus::Online => h3_pres::UserStatus::Online,
      h2_pres::UserStatus::Idle => h3_pres::UserStatus::Idle,
      h2_pres::UserStatus::Dnd => h3_pres::UserStatus::Dnd,
      h2_pres::UserStatus::Invisible => h3_pres::UserStatus::Invisible,
   }
}

pub(crate) fn message_alert_policy_v2_to_v3(
   p: h2_pres::MessageAlertPolicy,
) -> h3_pres::MessageAlertPolicy {
   h3_pres::MessageAlertPolicy {
      enabled:           p.enabled,
      channel_to_affect: p.channel_to_affect,
      allow_mentions:    p.allow_mentions,
      allow_everyone:    p.allow_everyone,
   }
}

pub(crate) fn custom_idle_policy_v2_to_v3(
   p: h2_pres::CustomIdlePolicy,
) -> h3_pres::CustomIdlePolicy {
   h3_pres::CustomIdlePolicy {
      disable_auto_idle: p.disable_auto_idle,
      timeout_ms:        p.timeout_ms,
   }
}

pub(crate) fn presence_filter_policy_v2_to_v3(
   p: h2_pres::PresenceFilterPolicy,
) -> h3_pres::PresenceFilterPolicy {
   h3_pres::PresenceFilterPolicy {
      hide_all_games:   p.hide_all_games,
      ignore_playing:   p.ignore_playing,
      ignore_streaming: p.ignore_streaming,
      ignore_listening: p.ignore_listening,
      ignore_watching:  p.ignore_watching,
      ignore_competing: p.ignore_competing,
      ignored_app_ids:  p.ignored_app_ids,
      ignored_names:    p.ignored_names,
      whitelist_mode:   p.whitelist_mode,
   }
}

pub(crate) fn auto_dnd_policy_v2_to_v3(p: h2_pres::AutoDndPolicy) -> h3_pres::AutoDndPolicy {
   h3_pres::AutoDndPolicy {
      enabled:           p.enabled,
      exclude_invisible: p.exclude_invisible,
      target_status:     user_status_v2_to_v3(p.target_status),
   }
}

pub(crate) fn client_ui_policy_patch_v2_to_v3(
   p: h2_sys::ClientUiPolicyPatch,
) -> h3_sys::ClientUiPolicyPatch {
   match p {
      h2_sys::ClientUiPolicyPatch::NoMosaic(v) => h3_sys::ClientUiPolicyPatch::NoMosaic(v),
      h2_sys::ClientUiPolicyPatch::ShowAllMessageButtons(cfg) => {
         h3_sys::ClientUiPolicyPatch::ShowAllMessageButtons(cfg.map(|c| {
            h3_sys::ShowAllButtonsConfig {
               no_delete_safety: c.no_delete_safety,
               hide_reactions:   c.hide_reactions,
            }
         }))
      },
      h2_sys::ClientUiPolicyPatch::LoadingQuote(q) => h3_sys::ClientUiPolicyPatch::LoadingQuote(q),
      h2_sys::ClientUiPolicyPatch::MotionFadeDisabled(v) => {
         h3_sys::ClientUiPolicyPatch::MotionFadeDisabled(v)
      },
      h2_sys::ClientUiPolicyPatch::SearchQueryPolicy(cfg) => {
         h3_sys::ClientUiPolicyPatch::SearchQueryPolicy(cfg.map(|c| {
            h3_sys::SearchQueryPolicy {
               strip_default_filters: c.strip_default_filters,
               preserve_user_filters: c.preserve_user_filters,
               include_nsfw:          c.include_nsfw,
               default_sort:          c.default_sort,
            }
         }))
      },
      h2_sys::ClientUiPolicyPatch::NoUnblockToJump(v) => {
         h3_sys::ClientUiPolicyPatch::NoUnblockToJump(v)
      },
      h2_sys::ClientUiPolicyPatch::NoMaskedUrlPaste(v) => {
         h3_sys::ClientUiPolicyPatch::NoMaskedUrlPaste(v)
      },
      h2_sys::ClientUiPolicyPatch::QuickReactionCount(c) => {
         h3_sys::ClientUiPolicyPatch::QuickReactionCount(c)
      },
      h2_sys::ClientUiPolicyPatch::SuperReactionPolicy(cfg) => {
         h3_sys::ClientUiPolicyPatch::SuperReactionPolicy(cfg.map(|c| {
            h3_sys::SuperReactionConfig {
               disable_super_reaction_by_default: c.disable_super_reaction_by_default,
               unlimited_super_reaction_playing:  c.unlimited_super_reaction_playing,
               super_reaction_playing_limit:      c.super_reaction_playing_limit,
            }
         }))
      },
      h2_sys::ClientUiPolicyPatch::TypingAnimationDisabled(v) => {
         h3_sys::ClientUiPolicyPatch::TypingAnimationDisabled(v)
      },
      h2_sys::ClientUiPolicyPatch::AlwaysExpandRoles(v) => {
         h3_sys::ClientUiPolicyPatch::AlwaysExpandRoles(v)
      },
   }
}

pub(crate) fn nav_route_v2_to_v3(r: h2_sys::NavRoute) -> h3_sys::NavRoute {
   match r {
      h2_sys::NavRoute::GuildChannel(v) => h3_sys::NavRoute::GuildChannel(v),
      h2_sys::NavRoute::DmChannel(c) => h3_sys::NavRoute::DmChannel(c),
      h2_sys::NavRoute::GuildMessage(v) => h3_sys::NavRoute::GuildMessage(v),
      h2_sys::NavRoute::DmMessage(v) => h3_sys::NavRoute::DmMessage(v),
      h2_sys::NavRoute::SettingsSection(s) => h3_sys::NavRoute::SettingsSection(s),
   }
}

pub(crate) fn navigate_status_v3_to_v2(s: h3_sys::NavigateStatus) -> h2_sys::NavigateStatus {
   match s {
      h3_sys::NavigateStatus::Navigated => h2_sys::NavigateStatus::Navigated,
      h3_sys::NavigateStatus::AlreadyThere => h2_sys::NavigateStatus::AlreadyThere,
      h3_sys::NavigateStatus::Unavailable => h2_sys::NavigateStatus::Unavailable,
   }
}

pub(crate) fn media_command_v2_to_v3(c: h2_sys::MediaCommand) -> h3_sys::MediaCommand {
   match c {
      h2_sys::MediaCommand::Previous => h3_sys::MediaCommand::Previous,
      h2_sys::MediaCommand::PlayPause => h3_sys::MediaCommand::PlayPause,
      h2_sys::MediaCommand::Next => h3_sys::MediaCommand::Next,
   }
}

pub(crate) fn media_track_snapshot_v3_to_v2(
   m: h3_sys::MediaTrackSnapshot,
) -> h2_sys::MediaTrackSnapshot {
   h2_sys::MediaTrackSnapshot {
      is_playing:  m.is_playing,
      title:       m.title,
      artist:      m.artist,
      album:       m.album,
      duration_ms: m.duration_ms,
      position_ms: m.position_ms,
      track_url:   m.track_url,
   }
}

pub(crate) fn custom_rpc_snapshot_v2_to_v3(
   r: h2_sys::CustomRpcSnapshot,
) -> h3_sys::CustomRpcSnapshot {
   h3_sys::CustomRpcSnapshot {
      app_id:             r.app_id,
      app_name:           r.app_name,
      activity_type:      r.activity_type,
      details:            r.details,
      state:              r.state,
      large_image_key:    r.large_image_key,
      large_image_text:   r.large_image_text,
      small_image_key:    r.small_image_key,
      small_image_text:   r.small_image_text,
      start_timestamp_ms: r.start_timestamp_ms,
      end_timestamp_ms:   r.end_timestamp_ms,
      buttons:            r
         .buttons
         .into_iter()
         .map(|b| {
            h3_sys::RpcButton {
               label: b.label,
               url:   b.url,
            }
         })
         .collect(),
   }
}

pub(crate) fn music_rpc_snapshot_v2_to_v3(r: h2_sys::MusicRpcSnapshot) -> h3_sys::MusicRpcSnapshot {
   h3_sys::MusicRpcSnapshot {
      provider:             r.provider,
      username:             r.username,
      api_base:             r.api_base,
      api_key:              r.api_key,
      share_username:       r.share_username,
      clickable_links:      r.clickable_links,
      status_display_type:  r.status_display_type,
      name_format:          r.name_format,
      missing_art:          r.missing_art,
      show_logo:            r.show_logo,
      show_album_cover:     r.show_album_cover,
      app_name:             r.app_name,
      activity_type:        r.activity_type,
      hide_when_paused:     r.hide_when_paused,
      show_timestamps:      r.show_timestamps,
      use_listening_status: r.use_listening_status,
   }
}

pub(crate) fn local_overlay_request_v2_to_v3(
   r: h2_sys::LocalOverlayRequest,
) -> h3_sys::LocalOverlayRequest {
   h3_sys::LocalOverlayRequest {
      transport:    match r.transport {
         h2_sys::LocalOverlayTransport::UdpLoopback => h3_sys::LocalOverlayTransport::UdpLoopback,
         h2_sys::LocalOverlayTransport::WsLoopback => h3_sys::LocalOverlayTransport::WsLoopback,
      },
      port:         r.port,
      payload_json: r.payload_json,
   }
}
