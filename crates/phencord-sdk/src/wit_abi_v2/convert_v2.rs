//! Pure-safe conversions for ABI v2 manifest, grants, colors, toasts, and URLs.

#![forbid(unsafe_code)]

use super::bindings_v2::exports::phencord::plugin0_2_0::guest_urls as wg_urls;
use super::bindings_v2::phencord::plugin0_2_0::{host_urls as wh_urls, types_v2 as wt2};
use crate::types_v2 as st2;

impl From<st2::GrantV2> for wt2::GrantV2 {
    fn from(value: st2::GrantV2) -> Self {
        match value {
            st2::GrantV2::OpenUrl => Self::OpenUrl,
            st2::GrantV2::UiTapLayout => Self::UiTapLayout,
            st2::GrantV2::UiTapText => Self::UiTapText,
            st2::GrantV2::UiTapMouse => Self::UiTapMouse,
            st2::GrantV2::ContextMenus => Self::ContextMenus,
            st2::GrantV2::SettingsPanelSnapshot => Self::SettingsPanelSnapshot,
            st2::GrantV2::ComposerRead => Self::ComposerRead,
            st2::GrantV2::ComposerWrite => Self::ComposerWrite,
            st2::GrantV2::PickerSend => Self::PickerSend,
            st2::GrantV2::UploadFilename => Self::UploadFilename,
            st2::GrantV2::DiscordRestRead => Self::DiscordRestRead,
            st2::GrantV2::DiscordRestWrite => Self::DiscordRestWrite,
            st2::GrantV2::DiscordRestIntercept => Self::DiscordRestIntercept,
            st2::GrantV2::AttachmentFetch => Self::AttachmentFetch,
            st2::GrantV2::DiscordStoreRead => Self::DiscordStoreRead,
            st2::GrantV2::ClientUiPolicy => Self::ClientUiPolicy,
            st2::GrantV2::ClientExperiments => Self::ClientExperiments,
            st2::GrantV2::InputPolicy => Self::InputPolicy,
            st2::GrantV2::TypingPolicy => Self::TypingPolicy,
            st2::GrantV2::MessageAlertPolicy => Self::MessageAlertPolicy,
            st2::GrantV2::PresenceControl => Self::PresenceControl,
            st2::GrantV2::SystemBadge => Self::SystemBadge,
            st2::GrantV2::ClipboardWrite => Self::ClipboardWrite,
            st2::GrantV2::Navigation => Self::Navigation,
            st2::GrantV2::LocalTimezone => Self::LocalTimezone,
            st2::GrantV2::Timers => Self::Timers,
            st2::GrantV2::MediaControl => Self::MediaControl,
            st2::GrantV2::RpcIpc => Self::RpcIpc,
            st2::GrantV2::LocalNotifier => Self::LocalNotifier,
            st2::GrantV2::TelemetryPolicy => Self::TelemetryPolicy,
            st2::GrantV2::HttpFetch => Self::HttpFetch,
            st2::GrantV2::MessageActions => Self::MessageActions,
            st2::GrantV2::ReadStateActions => Self::ReadStateActions,
            st2::GrantV2::Keybind => Self::Keybind,
            st2::GrantV2::DownloadsWrite => Self::DownloadsWrite,
            st2::GrantV2::ClientPolicy => Self::ClientPolicy,
        }
    }
}

pub(super) fn hooks_to_wit(hooks: st2::ImplementedHooks) -> wt2::ImplementedHooks {
    wt2::ImplementedHooks::from_bits_truncate(hooks.bits() & st2::ImplementedHooks::ALL_MASK)
}

impl From<st2::PluginManifestV2> for wt2::PluginManifestV2 {
    fn from(m: st2::PluginManifestV2) -> Self {
        Self {
            base: m.base.into(),
            needs_v2: m.needs_v2.into_iter().map(Into::into).collect(),
            gateway_events: m.gateway_events,
            hooks: hooks_to_wit(m.hooks),
        }
    }
}

impl From<st2::UiColor> for wt2::UiColor {
    fn from(c: st2::UiColor) -> Self {
        match c {
            st2::UiColor::Rgba(v) => Self::Rgba(v),
            st2::UiColor::SemanticToken(s) => Self::SemanticToken(s),
        }
    }
}

impl From<st2::ToastKind> for wt2::ToastKind {
    fn from(k: st2::ToastKind) -> Self {
        match k {
            st2::ToastKind::Info => Self::Info,
            st2::ToastKind::Success => Self::Success,
            st2::ToastKind::Warning => Self::Warning,
            st2::ToastKind::Failure => Self::Failure,
        }
    }
}

pub(super) fn url_confirm_policy_to_wit(p: &st2::UrlConfirmPolicy) -> wh_urls::UrlConfirmPolicy {
    wh_urls::UrlConfirmPolicy {
        trusted_domains: p.trusted_domains.clone(),
        trust_all_public_https: p.trust_all_public_https,
    }
}

impl From<wg_urls::OpenUrlRequest> for st2::OpenUrlRequest {
    fn from(r: wg_urls::OpenUrlRequest) -> Self {
        Self {
            url: r.url,
            scheme: r.scheme,
            host: r.host,
        }
    }
}

impl From<st2::UrlVerdict> for wg_urls::UrlVerdict {
    fn from(v: st2::UrlVerdict) -> Self {
        match v {
            st2::UrlVerdict::Pass => Self::Pass,
            st2::UrlVerdict::Rewrite(url) => Self::Rewrite(url),
            st2::UrlVerdict::Confirm(p) => Self::Confirm(wg_urls::UrlConfirmPrompt {
                title: p.title,
                body: p.body,
                proceed_url: p.proceed_url,
            }),
            st2::UrlVerdict::Block => Self::Block,
        }
    }
}
