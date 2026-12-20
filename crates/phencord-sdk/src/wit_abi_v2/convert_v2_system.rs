//! Pure-safe conversions for ABI v2 presence, system policy, navigation, media, RPC, and notifier.

#![forbid(unsafe_code)]

use super::bindings_v2::phencord::plugin0_2_0::{host_presence as wh_pres, host_system as wh_sys};
use crate::types_v2_system as st;

impl From<st::UserStatus> for wh_pres::UserStatus {
    fn from(s: st::UserStatus) -> Self {
        match s {
            st::UserStatus::Online => Self::Online,
            st::UserStatus::Idle => Self::Idle,
            st::UserStatus::Dnd => Self::Dnd,
            st::UserStatus::Invisible => Self::Invisible,
        }
    }
}

impl From<&st::MessageAlertPolicy> for wh_pres::MessageAlertPolicy {
    fn from(p: &st::MessageAlertPolicy) -> Self {
        Self {
            enabled: p.enabled,
            channel_to_affect: p.channel_to_affect.clone(),
            allow_mentions: p.allow_mentions,
            allow_everyone: p.allow_everyone,
        }
    }
}

impl From<&st::PresenceFilterPolicy> for wh_pres::PresenceFilterPolicy {
    fn from(p: &st::PresenceFilterPolicy) -> Self {
        Self {
            hide_all_games: p.hide_all_games,
            ignore_playing: p.ignore_playing,
            ignore_streaming: p.ignore_streaming,
            ignore_listening: p.ignore_listening,
            ignore_watching: p.ignore_watching,
            ignore_competing: p.ignore_competing,
            ignored_app_ids: p.ignored_app_ids.clone(),
            ignored_names: p.ignored_names.clone(),
            whitelist_mode: p.whitelist_mode,
        }
    }
}

impl From<&st::AutoDndPolicy> for wh_pres::AutoDndPolicy {
    fn from(p: &st::AutoDndPolicy) -> Self {
        Self {
            enabled: p.enabled,
            exclude_invisible: p.exclude_invisible,
            target_status: p.target_status.into(),
        }
    }
}

impl From<st::CustomIdlePolicy> for wh_pres::CustomIdlePolicy {
    fn from(p: st::CustomIdlePolicy) -> Self {
        Self {
            disable_auto_idle: p.disable_auto_idle,
            timeout_ms: p.timeout_ms,
        }
    }
}

impl From<&st::ClientUiPolicyPatch> for wh_sys::ClientUiPolicyPatch {
    fn from(p: &st::ClientUiPolicyPatch) -> Self {
        match p {
            st::ClientUiPolicyPatch::NoMosaic(v) => Self::NoMosaic(*v),
            st::ClientUiPolicyPatch::ShowAllMessageButtons(cfg) => {
                Self::ShowAllMessageButtons(cfg.as_ref().map(|c| wh_sys::ShowAllButtonsConfig {
                    no_delete_safety: c.no_delete_safety,
                    hide_reactions: c.hide_reactions,
                }))
            }
            st::ClientUiPolicyPatch::LoadingQuote(q) => Self::LoadingQuote(q.clone()),
            st::ClientUiPolicyPatch::MotionFadeDisabled(v) => Self::MotionFadeDisabled(*v),
            st::ClientUiPolicyPatch::SearchQueryPolicy(cfg) => {
                Self::SearchQueryPolicy(cfg.as_ref().map(|c| wh_sys::SearchQueryPolicy {
                    strip_default_filters: c.strip_default_filters,
                    preserve_user_filters: c.preserve_user_filters,
                    include_nsfw: c.include_nsfw,
                    default_sort: c.default_sort,
                }))
            }
            st::ClientUiPolicyPatch::NoUnblockToJump(v) => Self::NoUnblockToJump(*v),
            st::ClientUiPolicyPatch::NoMaskedUrlPaste(v) => Self::NoMaskedUrlPaste(*v),
            st::ClientUiPolicyPatch::QuickReactionCount(c) => Self::QuickReactionCount(*c),
            st::ClientUiPolicyPatch::SuperReactionPolicy(cfg) => {
                Self::SuperReactionPolicy(cfg.as_ref().map(|c| wh_sys::SuperReactionConfig {
                    disable_super_reaction_by_default: c.disable_super_reaction_by_default,
                    unlimited_super_reaction_playing: c.unlimited_super_reaction_playing,
                    super_reaction_playing_limit: c.super_reaction_playing_limit,
                }))
            }
            st::ClientUiPolicyPatch::TypingAnimationDisabled(v) => Self::TypingAnimationDisabled(*v),
            st::ClientUiPolicyPatch::AlwaysExpandRoles(v) => Self::AlwaysExpandRoles(*v),
        }
    }
}

impl From<&st::NavRoute> for wh_sys::NavRoute {
    fn from(r: &st::NavRoute) -> Self {
        match r {
            st::NavRoute::GuildChannel(g, c) => Self::GuildChannel((g.clone(), c.clone())),
            st::NavRoute::DmChannel(c) => Self::DmChannel(c.clone()),
            st::NavRoute::GuildMessage(g, c, m) => {
                Self::GuildMessage((g.clone(), c.clone(), m.clone()))
            }
            st::NavRoute::DmMessage(c, m) => Self::DmMessage((c.clone(), m.clone())),
            st::NavRoute::SettingsSection(s) => Self::SettingsSection(s.clone()),
        }
    }
}

impl From<wh_sys::NavigateStatus> for st::NavigateStatus {
    fn from(s: wh_sys::NavigateStatus) -> Self {
        match s {
            wh_sys::NavigateStatus::Navigated => Self::Navigated,
            wh_sys::NavigateStatus::AlreadyThere => Self::AlreadyThere,
            wh_sys::NavigateStatus::Unavailable => Self::Unavailable,
        }
    }
}

impl From<st::MediaCommand> for wh_sys::MediaCommand {
    fn from(c: st::MediaCommand) -> Self {
        match c {
            st::MediaCommand::Previous => Self::Previous,
            st::MediaCommand::PlayPause => Self::PlayPause,
            st::MediaCommand::Next => Self::Next,
        }
    }
}

impl From<wh_sys::MediaTrackSnapshot> for st::MediaTrackSnapshot {
    fn from(m: wh_sys::MediaTrackSnapshot) -> Self {
        Self {
            is_playing: m.is_playing,
            title: m.title,
            artist: m.artist,
            album: m.album,
            duration_ms: m.duration_ms,
            position_ms: m.position_ms,
            track_url: m.track_url,
        }
    }
}

impl From<&st::CustomRpcSnapshot> for wh_sys::CustomRpcSnapshot {
    fn from(r: &st::CustomRpcSnapshot) -> Self {
        Self {
            app_id: r.app_id.clone(),
            app_name: r.app_name.clone(),
            activity_type: r.activity_type,
            details: r.details.clone(),
            state: r.state.clone(),
            large_image_key: r.large_image_key.clone(),
            large_image_text: r.large_image_text.clone(),
            small_image_key: r.small_image_key.clone(),
            small_image_text: r.small_image_text.clone(),
            start_timestamp_ms: r.start_timestamp_ms,
            end_timestamp_ms: r.end_timestamp_ms,
            buttons: r
                .buttons
                .iter()
                .map(|b| wh_sys::RpcButton {
                    label: b.label.clone(),
                    url: b.url.clone(),
                })
                .collect(),
        }
    }
}

impl From<&st::MusicRpcSnapshot> for wh_sys::MusicRpcSnapshot {
    fn from(r: &st::MusicRpcSnapshot) -> Self {
        Self {
            provider: r.provider.clone(),
            username: r.username.clone(),
            api_base: r.api_base.clone(),
            api_key: r.api_key.clone(),
            share_username: r.share_username,
            clickable_links: r.clickable_links,
            status_display_type: r.status_display_type,
            name_format: r.name_format,
            missing_art: r.missing_art,
            show_logo: r.show_logo,
            show_album_cover: r.show_album_cover,
            app_name: r.app_name.clone(),
            activity_type: r.activity_type,
            hide_when_paused: r.hide_when_paused,
            show_timestamps: r.show_timestamps,
            use_listening_status: r.use_listening_status,
        }
    }
}

impl From<&st::LocalOverlayRequest> for wh_sys::LocalOverlayRequest {
    fn from(r: &st::LocalOverlayRequest) -> Self {
        Self {
            transport: match r.transport {
                st::LocalOverlayTransport::UdpLoopback => {
                    wh_sys::LocalOverlayTransport::UdpLoopback
                }
                st::LocalOverlayTransport::WsLoopback => wh_sys::LocalOverlayTransport::WsLoopback,
            },
            port: r.port,
            payload_json: r.payload_json.clone(),
        }
    }
}

impl From<st::TelemetryPolicy> for wh_sys::TelemetryPolicy {
    fn from(p: st::TelemetryPolicy) -> Self {
        Self {
            block_uploads: p.block_uploads,
            block_crash_reports: p.block_crash_reports,
        }
    }
}
