//! Safe conversions for ABI v2 presence, client UI policy, navigation, media,
//! RPC, and notifier.

#![forbid(unsafe_code)]

use phencord_sdk::types_v2_system as st;

use crate::bindings_v2::phencord::plugin0_2_0::{
   host_presence as wh_pres,
   host_system as wh_sys,
};

pub(crate) fn user_status_from_wit(s: wh_pres::UserStatus) -> st::UserStatus {
   match s {
      wh_pres::UserStatus::Online => st::UserStatus::Online,
      wh_pres::UserStatus::Idle => st::UserStatus::Idle,
      wh_pres::UserStatus::Dnd => st::UserStatus::Dnd,
      wh_pres::UserStatus::Invisible => st::UserStatus::Invisible,
   }
}

pub(crate) fn message_alert_policy_from_wit(
   p: wh_pres::MessageAlertPolicy,
) -> st::MessageAlertPolicy {
   st::MessageAlertPolicy {
      enabled:           p.enabled,
      channel_to_affect: p.channel_to_affect,
      allow_mentions:    p.allow_mentions,
      allow_everyone:    p.allow_everyone,
   }
}

pub(crate) fn presence_filter_policy_from_wit(
   p: wh_pres::PresenceFilterPolicy,
) -> st::PresenceFilterPolicy {
   st::PresenceFilterPolicy {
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

pub(crate) fn auto_dnd_policy_from_wit(p: wh_pres::AutoDndPolicy) -> st::AutoDndPolicy {
   st::AutoDndPolicy {
      enabled:           p.enabled,
      exclude_invisible: p.exclude_invisible,
      target_status:     user_status_from_wit(p.target_status),
   }
}

pub(crate) fn custom_idle_policy_from_wit(p: wh_pres::CustomIdlePolicy) -> st::CustomIdlePolicy {
   st::CustomIdlePolicy {
      disable_auto_idle: p.disable_auto_idle,
      timeout_ms:        p.timeout_ms,
   }
}

pub(crate) fn client_ui_policy_patch_from_wit(
   p: wh_sys::ClientUiPolicyPatch,
) -> st::ClientUiPolicyPatch {
   match p {
      wh_sys::ClientUiPolicyPatch::NoMosaic(v) => st::ClientUiPolicyPatch::NoMosaic(v),
      wh_sys::ClientUiPolicyPatch::ShowAllMessageButtons(cfg) => {
         st::ClientUiPolicyPatch::ShowAllMessageButtons(cfg.map(|c| {
            st::ShowAllButtonsConfig {
               no_delete_safety: c.no_delete_safety,
               hide_reactions:   c.hide_reactions,
            }
         }))
      },
      wh_sys::ClientUiPolicyPatch::LoadingQuote(q) => st::ClientUiPolicyPatch::LoadingQuote(q),
      wh_sys::ClientUiPolicyPatch::MotionFadeDisabled(v) => {
         st::ClientUiPolicyPatch::MotionFadeDisabled(v)
      },
      wh_sys::ClientUiPolicyPatch::SearchQueryPolicy(cfg) => {
         st::ClientUiPolicyPatch::SearchQueryPolicy(cfg.map(|c| {
            st::SearchQueryPolicy {
               strip_default_filters: c.strip_default_filters,
               preserve_user_filters: c.preserve_user_filters,
               include_nsfw:          c.include_nsfw,
               default_sort:          c.default_sort,
            }
         }))
      },
      wh_sys::ClientUiPolicyPatch::NoUnblockToJump(v) => {
         st::ClientUiPolicyPatch::NoUnblockToJump(v)
      },
      wh_sys::ClientUiPolicyPatch::NoMaskedUrlPaste(v) => {
         st::ClientUiPolicyPatch::NoMaskedUrlPaste(v)
      },
      wh_sys::ClientUiPolicyPatch::QuickReactionCount(c) => {
         st::ClientUiPolicyPatch::QuickReactionCount(c)
      },
      wh_sys::ClientUiPolicyPatch::SuperReactionPolicy(cfg) => {
         st::ClientUiPolicyPatch::SuperReactionPolicy(cfg.map(|c| {
            st::SuperReactionConfig {
               disable_super_reaction_by_default: c.disable_super_reaction_by_default,
               unlimited_super_reaction_playing:  c.unlimited_super_reaction_playing,
               super_reaction_playing_limit:      c.super_reaction_playing_limit,
            }
         }))
      },
      wh_sys::ClientUiPolicyPatch::TypingAnimationDisabled(v) => {
         st::ClientUiPolicyPatch::TypingAnimationDisabled(v)
      },
      wh_sys::ClientUiPolicyPatch::AlwaysExpandRoles(v) => {
         st::ClientUiPolicyPatch::AlwaysExpandRoles(v)
      },
   }
}

pub(crate) fn nav_route_from_wit(r: wh_sys::NavRoute) -> st::NavRoute {
   match r {
      wh_sys::NavRoute::GuildChannel((g, c)) => st::NavRoute::GuildChannel(g, c),
      wh_sys::NavRoute::DmChannel(c) => st::NavRoute::DmChannel(c),
      wh_sys::NavRoute::GuildMessage((g, c, m)) => st::NavRoute::GuildMessage(g, c, m),
      wh_sys::NavRoute::DmMessage((c, m)) => st::NavRoute::DmMessage(c, m),
      wh_sys::NavRoute::SettingsSection(s) => st::NavRoute::SettingsSection(s),
   }
}

pub(crate) fn navigate_status_to_wit(s: st::NavigateStatus) -> wh_sys::NavigateStatus {
   match s {
      st::NavigateStatus::Navigated => wh_sys::NavigateStatus::Navigated,
      st::NavigateStatus::AlreadyThere => wh_sys::NavigateStatus::AlreadyThere,
      st::NavigateStatus::Unavailable => wh_sys::NavigateStatus::Unavailable,
   }
}

pub(crate) fn media_command_from_wit(c: wh_sys::MediaCommand) -> st::MediaCommand {
   match c {
      wh_sys::MediaCommand::Previous => st::MediaCommand::Previous,
      wh_sys::MediaCommand::PlayPause => st::MediaCommand::PlayPause,
      wh_sys::MediaCommand::Next => st::MediaCommand::Next,
   }
}

pub(crate) fn media_track_snapshot_to_wit(m: st::MediaTrackSnapshot) -> wh_sys::MediaTrackSnapshot {
   wh_sys::MediaTrackSnapshot {
      is_playing:  m.is_playing,
      title:       m.title,
      artist:      m.artist,
      album:       m.album,
      duration_ms: m.duration_ms,
      position_ms: m.position_ms,
      track_url:   m.track_url,
   }
}

pub(crate) fn custom_rpc_snapshot_from_wit(r: wh_sys::CustomRpcSnapshot) -> st::CustomRpcSnapshot {
   st::CustomRpcSnapshot {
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
            st::RpcButton {
               label: b.label,
               url:   b.url,
            }
         })
         .collect(),
   }
}

pub(crate) fn music_rpc_snapshot_from_wit(r: wh_sys::MusicRpcSnapshot) -> st::MusicRpcSnapshot {
   st::MusicRpcSnapshot {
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

pub(crate) fn local_overlay_request_from_wit(
   r: wh_sys::LocalOverlayRequest,
) -> st::LocalOverlayRequest {
   st::LocalOverlayRequest {
      transport:    match r.transport {
         wh_sys::LocalOverlayTransport::UdpLoopback => st::LocalOverlayTransport::UdpLoopback,
         wh_sys::LocalOverlayTransport::WsLoopback => st::LocalOverlayTransport::WsLoopback,
      },
      port:         r.port,
      payload_json: r.payload_json,
   }
}

pub(crate) fn telemetry_policy_from_wit(p: wh_sys::TelemetryPolicy) -> st::TelemetryPolicy {
   st::TelemetryPolicy {
      block_uploads:       p.block_uploads,
      block_crash_reports: p.block_crash_reports,
   }
}
