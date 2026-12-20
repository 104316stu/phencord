//! Safe conversions for ABI v2 manifest, grants, colors, toasts, and URLs.

#![forbid(unsafe_code)]

use phencord_sdk::types_v2 as st2;

use crate::{
   bindings_v2::{
      exports::phencord::plugin0_2_0::guest_urls as wg_urls,
      phencord::plugin0_2_0::{
         host_urls as wh_urls,
         types_v2 as wt2,
      },
   },
   convert::manifest_from_wit,
};

pub(crate) fn grant_v2_from_wit(value: wt2::GrantV2) -> st2::GrantV2 {
   match value {
      wt2::GrantV2::OpenUrl => st2::GrantV2::OpenUrl,
      wt2::GrantV2::UiTapLayout => st2::GrantV2::UiTapLayout,
      wt2::GrantV2::UiTapText => st2::GrantV2::UiTapText,
      wt2::GrantV2::UiTapMouse => st2::GrantV2::UiTapMouse,
      wt2::GrantV2::ContextMenus => st2::GrantV2::ContextMenus,
      wt2::GrantV2::SettingsPanelSnapshot => st2::GrantV2::SettingsPanelSnapshot,
      wt2::GrantV2::ComposerRead => st2::GrantV2::ComposerRead,
      wt2::GrantV2::ComposerWrite => st2::GrantV2::ComposerWrite,
      wt2::GrantV2::PickerSend => st2::GrantV2::PickerSend,
      wt2::GrantV2::UploadFilename => st2::GrantV2::UploadFilename,
      wt2::GrantV2::DiscordRestRead => st2::GrantV2::DiscordRestRead,
      wt2::GrantV2::DiscordRestWrite => st2::GrantV2::DiscordRestWrite,
      wt2::GrantV2::DiscordRestIntercept => st2::GrantV2::DiscordRestIntercept,
      wt2::GrantV2::AttachmentFetch => st2::GrantV2::AttachmentFetch,
      wt2::GrantV2::DiscordStoreRead => st2::GrantV2::DiscordStoreRead,
      wt2::GrantV2::ClientUiPolicy => st2::GrantV2::ClientUiPolicy,
      wt2::GrantV2::ClientExperiments => st2::GrantV2::ClientExperiments,
      wt2::GrantV2::InputPolicy => st2::GrantV2::InputPolicy,
      wt2::GrantV2::TypingPolicy => st2::GrantV2::TypingPolicy,
      wt2::GrantV2::MessageAlertPolicy => st2::GrantV2::MessageAlertPolicy,
      wt2::GrantV2::PresenceControl => st2::GrantV2::PresenceControl,
      wt2::GrantV2::SystemBadge => st2::GrantV2::SystemBadge,
      wt2::GrantV2::ClipboardWrite => st2::GrantV2::ClipboardWrite,
      wt2::GrantV2::Navigation => st2::GrantV2::Navigation,
      wt2::GrantV2::LocalTimezone => st2::GrantV2::LocalTimezone,
      wt2::GrantV2::Timers => st2::GrantV2::Timers,
      wt2::GrantV2::MediaControl => st2::GrantV2::MediaControl,
      wt2::GrantV2::RpcIpc => st2::GrantV2::RpcIpc,
      wt2::GrantV2::LocalNotifier => st2::GrantV2::LocalNotifier,
      wt2::GrantV2::TelemetryPolicy => st2::GrantV2::TelemetryPolicy,
      wt2::GrantV2::HttpFetch => st2::GrantV2::HttpFetch,
      wt2::GrantV2::MessageActions => st2::GrantV2::MessageActions,
      wt2::GrantV2::ReadStateActions => st2::GrantV2::ReadStateActions,
      wt2::GrantV2::Keybind => st2::GrantV2::Keybind,
      wt2::GrantV2::DownloadsWrite => st2::GrantV2::DownloadsWrite,
      wt2::GrantV2::ClientPolicy => st2::GrantV2::ClientPolicy,
   }
}

pub(crate) fn manifest_v2_from_wit(m: wt2::PluginManifestV2) -> st2::PluginManifestV2 {
   st2::PluginManifestV2 {
      base:           manifest_from_wit(m.base),
      needs_v2:       m.needs_v2.into_iter().map(grant_v2_from_wit).collect(),
      gateway_events: m.gateway_events,
      hooks:          hooks_from_wit(m.hooks),
   }
}

fn hooks_from_wit(raw: wt2::ImplementedHooks) -> st2::ImplementedHooks {
   let mut out = st2::ImplementedHooks::EMPTY;
   let map = [
      (
         wt2::ImplementedHooks::GATEWAY_EVENT,
         st2::ImplementedHooks::GATEWAY_EVENT,
      ),
      (
         wt2::ImplementedHooks::OUTGOING_MESSAGE,
         st2::ImplementedHooks::OUTGOING_MESSAGE,
      ),
      (
         wt2::ImplementedHooks::EDIT_MESSAGE,
         st2::ImplementedHooks::EDIT_MESSAGE,
      ),
      (
         wt2::ImplementedHooks::INCOMING_MESSAGE,
         st2::ImplementedHooks::INCOMING_MESSAGE,
      ),
      (
         wt2::ImplementedHooks::VOICE_EVENT,
         st2::ImplementedHooks::VOICE_EVENT,
      ),
      (
         wt2::ImplementedHooks::UI_ACTION,
         st2::ImplementedHooks::UI_ACTION,
      ),
      (wt2::ImplementedHooks::TICK, st2::ImplementedHooks::TICK),
      (
         wt2::ImplementedHooks::URL_EVAL,
         st2::ImplementedHooks::URL_EVAL,
      ),
      (
         wt2::ImplementedHooks::UI_LAYOUT,
         st2::ImplementedHooks::UI_LAYOUT,
      ),
      (
         wt2::ImplementedHooks::UI_TEXT,
         st2::ImplementedHooks::UI_TEXT,
      ),
      (
         wt2::ImplementedHooks::UI_MOUSE,
         st2::ImplementedHooks::UI_MOUSE,
      ),
      (
         wt2::ImplementedHooks::PICKER_SEND,
         st2::ImplementedHooks::PICKER_SEND,
      ),
      (
         wt2::ImplementedHooks::UPLOAD_FILENAME,
         st2::ImplementedHooks::UPLOAD_FILENAME,
      ),
      (
         wt2::ImplementedHooks::ASYNC_CALLBACKS,
         st2::ImplementedHooks::ASYNC_CALLBACKS,
      ),
      (
         wt2::ImplementedHooks::MENU_CONTRIBUTOR,
         st2::ImplementedHooks::MENU_CONTRIBUTOR,
      ),
      (
         wt2::ImplementedHooks::TIMER_CALLBACK,
         st2::ImplementedHooks::TIMER_CALLBACK,
      ),
      (
         wt2::ImplementedHooks::HTTP_RESPONSE,
         st2::ImplementedHooks::HTTP_RESPONSE,
      ),
      (
         wt2::ImplementedHooks::KEYBIND,
         st2::ImplementedHooks::KEYBIND,
      ),
   ];
   for (wit_flag, sdk_flag) in map {
      if raw.contains(wit_flag) {
         out.insert(sdk_flag);
      }
   }
   out
}

pub(crate) fn ui_color_from_wit(c: wt2::UiColor) -> st2::UiColor {
   match c {
      wt2::UiColor::Rgba(v) => st2::UiColor::Rgba(v),
      wt2::UiColor::SemanticToken(s) => st2::UiColor::SemanticToken(s),
   }
}

pub(crate) fn toast_kind_from_wit(k: wt2::ToastKind) -> st2::ToastKind {
   match k {
      wt2::ToastKind::Info => st2::ToastKind::Info,
      wt2::ToastKind::Success => st2::ToastKind::Success,
      wt2::ToastKind::Warning => st2::ToastKind::Warning,
      wt2::ToastKind::Failure => st2::ToastKind::Failure,
   }
}

pub(crate) fn url_confirm_policy_from_wit(p: wh_urls::UrlConfirmPolicy) -> st2::UrlConfirmPolicy {
   st2::UrlConfirmPolicy {
      trusted_domains:        p.trusted_domains,
      trust_all_public_https: p.trust_all_public_https,
   }
}

pub(crate) fn open_url_request_to_wit(r: &st2::OpenUrlRequest) -> wg_urls::OpenUrlRequest {
   wg_urls::OpenUrlRequest {
      url:    r.url.clone(),
      scheme: r.scheme.clone(),
      host:   r.host.clone(),
   }
}

pub(crate) fn url_verdict_from_wit(v: wg_urls::UrlVerdict) -> st2::UrlVerdict {
   match v {
      wg_urls::UrlVerdict::Pass => st2::UrlVerdict::Pass,
      wg_urls::UrlVerdict::Rewrite(u) => st2::UrlVerdict::Rewrite(u),
      wg_urls::UrlVerdict::Confirm(p) => {
         st2::UrlVerdict::Confirm(st2::UrlConfirmPrompt {
            title:       p.title,
            body:        p.body,
            proceed_url: p.proceed_url,
         })
      },
      wg_urls::UrlVerdict::Block => st2::UrlVerdict::Block,
   }
}
