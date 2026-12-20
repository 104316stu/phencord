//! WASM `@0.2.0` port of `DirectFileDownload` (`directFileDownload.desktop`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;

use std::collections::{BTreeMap, VecDeque};

use decode::{
    clamp_utf8, filename_hint_from_url, is_attachment_cdn_path, is_valid_snowflake,
    parse_cached_attachments, CachedAttachment, SavedDownloadPayload, MAX_URL_BYTES,
};
use phencord_sdk::{
    Cx, CxV2, DynamicMenuItem, HostError, MenuKind, MenuTarget, NoSettings, OpenUrlRequest, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, RestResponse, ToastKind, UrlVerdict,
    Verdict,
};

pub const ITEM_DIRECT_DOWNLOAD: &str = "direct-download";
pub const MAX_MSG_CACHE: usize = 256;
pub const MAX_DOWNLOAD_QUEUE: usize = 16;
pub const MAX_LABEL_BYTES: usize = 128;
pub const MAX_SUBLABEL_BYTES: usize = 128;
pub const MAX_TOAST_BYTES: usize = 256;
const MAX_CONCURRENT_DOWNLOADS: usize = 2;

#[phencord_sdk::plugin_v2(
    id = "directFileDownload.desktop",
    name = "DirectFileDownload",
    description = "Directly download files from Discord instead of opening them in the browser",
    authors = ["aerosstube"],
    tags = [],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, Notifications],
    needs_v2 = [DownloadsWrite, ContextMenus, OpenUrl],
    hooks = [IncomingMessage, MenuContributor, UrlEval, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct DirectFileDownload {
    enabled: bool,
    cache: BTreeMap<u64, Vec<CachedAttachment>>,
    cache_order: VecDeque<u64>,
    pending: BTreeMap<u64, String>,
    queue: VecDeque<CachedAttachment>,
}

impl DirectFileDownload {
    fn toast(&self, cx: &mut CxV2<'_, NoSettings>, body: &str, kind: ToastKind) {
        let _ = cx
            .system()
            .show_typed_toast(&clamp_utf8(body, MAX_TOAST_BYTES), kind);
    }

    fn cache_insert(&mut self, msg_id: u64, items: Vec<CachedAttachment>) {
        if !self.cache.contains_key(&msg_id) {
            while self.cache_order.len() >= MAX_MSG_CACHE {
                if let Some(oldest) = self.cache_order.pop_front() {
                    self.cache.remove(&oldest);
                }
            }
            self.cache_order.push_back(msg_id);
        }
        self.cache.insert(msg_id, items);
    }

    fn resolve_target_attachments(
        &self,
        cx: &mut CxV2<'_, NoSettings>,
        target: &MenuTarget,
    ) -> Vec<CachedAttachment> {
        if let Some(url) = target.url.as_deref() {
            if url.len() <= MAX_URL_BYTES && cx.rest().is_valid_attachment_url(url) {
                if let Some(hint) = filename_hint_from_url(url) {
                    return vec![CachedAttachment {
                        url: url.to_owned(),
                        filename_hint: hint,
                    }];
                }
            }
        }
        if target.kind == MenuKind::Message {
            if let Some(msg_id) = target
                .message_id
                .as_deref()
                .filter(|s| is_valid_snowflake(s))
                .and_then(|s| s.parse::<u64>().ok())
            {
                if let Some(items) = self.cache.get(&msg_id) {
                    return items.clone();
                }
            }
        }
        Vec::new()
    }

    fn start_or_enqueue(&mut self, cx: &mut CxV2<'_, NoSettings>, item: CachedAttachment) -> bool {
        if self.pending.len() < MAX_CONCURRENT_DOWNLOADS {
            match cx
                .actions()
                .save_attachment_to_downloads(&item.url, Some(&item.filename_hint))
            {
                Ok(req_id) => {
                    self.pending.insert(req_id, item.filename_hint);
                    return true;
                }
                Err(HostError::LimitExceeded) => {}
                Err(_) => {
                    self.toast(
                        cx,
                        &format!("Failed to start download: {}", item.filename_hint),
                        ToastKind::Failure,
                    );
                    return false;
                }
            }
        }
        if self.queue.len() >= MAX_DOWNLOAD_QUEUE {
            self.toast(cx, "Download queue is full", ToastKind::Warning);
            return false;
        }
        self.queue.push_back(item);
        true
    }

    fn pump_queue(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        while self.pending.len() < MAX_CONCURRENT_DOWNLOADS {
            let Some(next) = self.queue.pop_front() else {
                break;
            };
            match cx
                .actions()
                .save_attachment_to_downloads(&next.url, Some(&next.filename_hint))
            {
                Ok(req_id) => {
                    self.pending.insert(req_id, next.filename_hint);
                }
                Err(HostError::LimitExceeded) => {
                    self.queue.push_front(next);
                    break;
                }
                Err(_) => {
                    self.toast(
                        cx,
                        &format!("Failed to download {}", next.filename_hint),
                        ToastKind::Failure,
                    );
                }
            }
        }
    }
}

impl Plugin for DirectFileDownload {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        DirectFileDownload::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for DirectFileDownload {
    fn manifest_v2() -> PluginManifestV2 {
        DirectFileDownload::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.ui_tap().register_menu_contributor(&[
            MenuKind::Message,
            MenuKind::ChatImage,
            MenuKind::MediaViewer,
        ])?;
        cx.urls().set_url_intercept_enabled(true)?;
        self.enabled = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let ids: Vec<u64> = self.pending.keys().copied().collect();
        self.pending.clear();
        self.queue.clear();
        self.cache.clear();
        self.cache_order.clear();
        for id in ids {
            let _ = cx.rest().cancel_request(id);
        }
        let _ = cx.ui_tap().unregister_menu_contributors();
        let _ = cx.urls().set_url_intercept_enabled(false);
    }

    fn on_incoming_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if self.enabled && payload_json.contains("attachments") {
            if let Some((msg_id, items)) =
                parse_cached_attachments(payload_json, |u| cx.rest().is_valid_attachment_url(u))
            {
                self.cache_insert(msg_id, items);
            }
        }
        Verdict::Pass
    }

    fn evaluate_open_url(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req: &OpenUrlRequest,
    ) -> UrlVerdict {
        if !self.enabled || req.url.len() > MAX_URL_BYTES {
            return UrlVerdict::Pass;
        }
        if !cx.rest().is_valid_attachment_url(&req.url) || !is_attachment_cdn_path(&req.url) {
            return UrlVerdict::Pass;
        }
        let Some(hint) = filename_hint_from_url(&req.url) else {
            return UrlVerdict::Pass;
        };
        let item = CachedAttachment {
            url: req.url.clone(),
            filename_hint: hint.clone(),
        };
        if self.start_or_enqueue(cx, item) {
            self.toast(cx, &format!("Downloading {hint}..."), ToastKind::Info);
            UrlVerdict::Block
        } else {
            UrlVerdict::Pass
        }
    }

    fn build_menu_items(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.enabled
            || !matches!(
                target.kind,
                MenuKind::Message | MenuKind::ChatImage | MenuKind::MediaViewer
            )
        {
            return Vec::new();
        }
        let items = self.resolve_target_attachments(cx, target);
        let Some(first) = items.first() else {
            return Vec::new();
        };
        let label = if items.len() == 1 {
            "Direct Download".to_owned()
        } else {
            format!("Direct Download ({})", items.len())
        };
        vec![DynamicMenuItem {
            item_id: ITEM_DIRECT_DOWNLOAD.to_owned(),
            label: clamp_utf8(&label, MAX_LABEL_BYTES),
            sublabel: Some(clamp_utf8(&first.filename_hint, MAX_SUBLABEL_BYTES)),
            danger: false,
            disabled: false,
        }]
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        if !self.enabled || item_id != ITEM_DIRECT_DOWNLOAD {
            return;
        }
        let items = self.resolve_target_attachments(cx, target);
        if items.is_empty() {
            self.toast(cx, "No downloadable Discord attachment found", ToastKind::Warning);
            return;
        }
        let mut started = 0usize;
        for item in items {
            if self.start_or_enqueue(cx, item) {
                started = started.saturating_add(1);
            }
        }
        if started > 0 {
            let msg = if started == 1 {
                "Saving attachment to Downloads...".to_owned()
            } else {
                format!("Saving {started} attachments to Downloads...")
            };
            self.toast(cx, &msg, ToastKind::Info);
        }
    }

    fn on_rest_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        let Some(filename) = self.pending.remove(&req_id) else {
            return;
        };
        if !self.enabled {
            return;
        }
        let saved_ok = match res {
            Ok(resp) if (200..300).contains(&resp.status_code) => {
                serde_json::from_str::<SavedDownloadPayload>(&resp.body_json)
                    .ok()
                    .and_then(|p| p.saved)
                    .unwrap_or(true)
            }
            _ => false,
        };
        if saved_ok {
            self.toast(cx, &format!("Saved {filename} to Downloads"), ToastKind::Success);
        } else {
            self.toast(cx, &format!("Failed to download {filename}"), ToastKind::Failure);
        }
        self.pump_queue(cx);
    }
}

#[cfg(test)]
mod tests;
