//! Grant-filtered and hook-gated ABI v2 event dispatch helpers for [`WasmPluginHost`].

#![forbid(unsafe_code)]

use std::sync::atomic::Ordering;

use phencord_sdk::types::{HostError, Verdict};
use phencord_sdk::types_v2::{GrantV2, ImplementedHooks, OpenUrlRequest, UrlVerdict};
use phencord_sdk::types_v2_rest::{
    AttachmentPayload, PickerSendEvent, PickerVerdict, RestInterceptEvent, RestResponse,
    StoreSnapshotEntry,
};
use phencord_sdk::types_v2_ui::{
    DynamicMenuItem, MenuTarget, UiMouseEvent, UiMouseVerdict, UiNodeSnapshot, UiOp, UiTextOp,
    UiTextSnapshot,
};
use phencord_sdk::types_v2_wave3::{HttpResponseEvent, KeybindEvent};

use super::dispatch::max_modified_message_len;
use super::WasmPluginHost;
use crate::security_v2::{
    validate_url_verdict, MAX_ATTACHMENT_BYTES, MAX_COMPOSER_INSERT_BYTES,
    MAX_REST_INTERCEPT_BODY_BYTES,
};
use crate::security_v2_ops::{
    sanitize_upload_filename, validate_and_bound_ui_ops, validate_and_bound_ui_text_ops,
    MAX_DYNAMIC_MENU_ITEMS, MAX_UI_TEXT_BYTES,
};
use crate::security_v2_validate::is_valid_dynamic_menu_item;

impl WasmPluginHost {
    pub(crate) fn eligible_ids_for_v2_hook(
        &self,
        grant: GrantV2,
        hook: ImplementedHooks,
    ) -> Vec<String> {
        self.slots
            .iter()
            .filter(|(_, s)| {
                s.grants.contains_v2(grant)
                    && Self::slot_implements_hook(s, hook)
                    && (s.active.is_some() || s.breaker.needs_restart())
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn is_live_with_any_grant(&self, id: &str, grants: &[GrantV2]) -> bool {
        self.slots
            .get(id)
            .is_some_and(|s| s.active.is_some() && s.grants.has_any_v2(grants))
    }

    /// Evaluates an `OPEN_URL` request across active `open-url` plugins, re-validating every rewrite.
    pub fn dispatch_open_url(&mut self, req: &OpenUrlRequest) -> UrlVerdict {
        for id in self.eligible_ids_for_v2_hook(GrantV2::OpenUrl, ImplementedHooks::URL_EVAL) {
            if !self.prepare_dispatch(&id) {
                continue;
            }
            if let Some(raw) = self.invoke_on_slot(&id, |i, wd| i.call_evaluate_open_url(wd, req)) {
                let checked = validate_url_verdict(raw);
                if !matches!(checked, UrlVerdict::Pass) {
                    return checked;
                }
            }
        }
        UrlVerdict::Pass
    }

    /// Dispatches a UI layout snapshot to `id`, enforcing per-node, per-frame, and mouse-grant caps.
    pub fn dispatch_ui(
        &mut self,
        id: &str,
        node: &UiNodeSnapshot,
        frame_ops_used: &mut usize,
    ) -> Vec<UiOp> {
        let Some(slot) = self.slots.get(id) else {
            return Vec::new();
        };
        if !slot.grants.contains_v2(GrantV2::UiTapLayout)
            || !Self::slot_implements_hook(slot, ImplementedHooks::UI_LAYOUT)
        {
            return Vec::new();
        }
        let allow_mouse = slot.grants.contains_v2(GrantV2::UiTapMouse);
        if !self.prepare_dispatch(id) {
            return Vec::new();
        }
        let Some(ops) = self.invoke_on_slot(id, |i, wd| i.call_on_ui(wd, node)) else {
            return Vec::new();
        };
        match validate_and_bound_ui_ops(ops, allow_mouse, frame_ops_used) {
            Ok(valid) => valid,
            Err(HostError::PermissionDenied) => {
                if let Some(slot) = self.slots.get(id) {
                    slot.permission_denials.fetch_add(1, Ordering::Relaxed);
                }
                self.bump_revision();
                log::warn!("wasm plugin `{id}` denied ungranted UI mouse op");
                Vec::new()
            }
            Err(err) => {
                log::warn!("wasm plugin `{id}` returned invalid UI ops: {err:?}");
                Vec::new()
            }
        }
    }

    /// Dispatches a UI text snapshot to `id`, enforcing slot/grant checks, snapshot byte,
    /// `<= 64` ops, and token bounds.
    pub fn dispatch_ui_text(&mut self, id: &str, snap: &UiTextSnapshot) -> Vec<UiTextOp> {
        if !self.slots.get(id).is_some_and(|s| {
            s.grants.contains_v2(GrantV2::UiTapText)
                && Self::slot_implements_hook(s, ImplementedHooks::UI_TEXT)
                && (s.active.is_some() || s.breaker.needs_restart())
        }) {
            return Vec::new();
        }
        if snap.text.len() > MAX_UI_TEXT_BYTES {
            log::warn!(
                "skipping ui text dispatch for `{id}`: {} bytes exceeds {MAX_UI_TEXT_BYTES}",
                snap.text.len()
            );
            return Vec::new();
        }
        if !self.prepare_dispatch(id) {
            return Vec::new();
        }
        let Some(ops) = self.invoke_on_slot(id, |i, wd| i.call_on_ui_text(wd, snap)) else {
            return Vec::new();
        };
        match validate_and_bound_ui_text_ops(ops) {
            Ok(valid) => valid,
            Err(err) => {
                log::warn!("wasm plugin `{id}` returned invalid UI text ops: {err:?}");
                Vec::new()
            }
        }
    }

    /// Dispatches a mouse action event to `id` if it holds `GrantV2::UiTapMouse`.
    pub fn dispatch_ui_mouse_action(&mut self, id: &str, ev: &UiMouseEvent) -> UiMouseVerdict {
        if !self.slots.get(id).is_some_and(|s| {
            s.grants.contains_v2(GrantV2::UiTapMouse)
                && Self::slot_implements_hook(s, ImplementedHooks::UI_MOUSE)
        }) {
            return UiMouseVerdict::default();
        }
        if !self.prepare_dispatch(id) {
            return UiMouseVerdict::default();
        }
        self.invoke_on_slot(id, |i, wd| i.call_on_ui_mouse_action(wd, ev))
            .unwrap_or_default()
    }

    /// Collects up to `16` strictly bounded context menu items from `id`.
    pub fn dispatch_build_menu_items(
        &mut self,
        id: &str,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.slots.get(id).is_some_and(|s| {
            s.grants.contains_v2(GrantV2::ContextMenus)
                && Self::slot_implements_hook(s, ImplementedHooks::MENU_CONTRIBUTOR)
        }) {
            return Vec::new();
        }
        if !self.prepare_dispatch(id) {
            return Vec::new();
        }
        let items = self
            .invoke_on_slot(id, |i, wd| i.call_build_menu_items(wd, target))
            .unwrap_or_default();
        items
            .into_iter()
            .filter(is_valid_dynamic_menu_item)
            .take(MAX_DYNAMIC_MENU_ITEMS)
            .collect()
    }

    pub fn dispatch_menu_click(&mut self, id: &str, item_id: &str, target: &MenuTarget) {
        if !self.slots.get(id).is_some_and(|s| {
            s.grants.contains_v2(GrantV2::ContextMenus)
                && Self::slot_implements_hook(s, ImplementedHooks::MENU_CONTRIBUTOR)
        }) || !self.prepare_dispatch(id)
        {
            return;
        }
        self.invoke_on_slot(id, |i, wd| i.call_on_menu_click(wd, item_id, target));
    }

    /// Runs `on-picker-send` for a single plugin, enforcing `<= MAX_COMPOSER_INSERT_BYTES`.
    pub fn dispatch_picker_send_for(&mut self, id: &str, ev: &PickerSendEvent) -> PickerVerdict {
        if !self.slots.get(id).is_some_and(|s| {
            s.grants.contains_v2(GrantV2::PickerSend)
                && Self::slot_implements_hook(s, ImplementedHooks::PICKER_SEND)
                && (s.active.is_some() || s.breaker.needs_restart())
        }) || !self.prepare_dispatch(id)
        {
            return PickerVerdict::Pass;
        }
        let Some(v) = self.invoke_on_slot(id, |i, wd| i.call_on_picker_send(wd, ev)) else {
            return PickerVerdict::Pass;
        };
        match v {
            PickerVerdict::InsertIntoComposer(ref text)
                if text.len() > MAX_COMPOSER_INSERT_BYTES =>
            {
                log::warn!(
                    "wasm plugin `{id}` picker insert exceeded {MAX_COMPOSER_INSERT_BYTES} bytes"
                );
                PickerVerdict::Pass
            }
            other => other,
        }
    }

    /// Runs `on-picker-send`, enforcing `<= MAX_COMPOSER_INSERT_BYTES` on composer insertions.
    pub fn dispatch_picker_send(&mut self, ev: &PickerSendEvent) -> PickerVerdict {
        for id in self.eligible_ids_for_v2_hook(GrantV2::PickerSend, ImplementedHooks::PICKER_SEND)
        {
            let verdict = self.dispatch_picker_send_for(&id, ev);
            if !matches!(verdict, PickerVerdict::Pass) {
                return verdict;
            }
        }
        PickerVerdict::Pass
    }

    /// Runs `rewrite-upload-filename` for a single plugin with strict sanitization.
    pub fn dispatch_rewrite_upload_filename_for(
        &mut self,
        id: &str,
        original_name: &str,
    ) -> Option<String> {
        if !self.slots.get(id).is_some_and(|s| {
            s.grants.contains_v2(GrantV2::UploadFilename)
                && Self::slot_implements_hook(s, ImplementedHooks::UPLOAD_FILENAME)
                && (s.active.is_some() || s.breaker.needs_restart())
        }) || !self.prepare_dispatch(id)
        {
            return None;
        }
        let raw = self
            .invoke_on_slot(id, |i, wd| i.call_rewrite_upload_filename(wd, original_name))??;
        sanitize_upload_filename(&raw)
    }

    /// Runs `rewrite-upload-filename` across active `upload-filename` plugins with strict sanitization.
    pub fn dispatch_rewrite_upload_filename(&mut self, original_name: &str) -> Option<String> {
        for id in self
            .eligible_ids_for_v2_hook(GrantV2::UploadFilename, ImplementedHooks::UPLOAD_FILENAME)
        {
            if let Some(clean) = self.dispatch_rewrite_upload_filename_for(&id, original_name) {
                return Some(clean);
            }
        }
        None
    }

    /// Delivers a REST completion strictly to an already-live instance holding
    /// REST read/write, message-action, or downloads-write grants.
    pub fn dispatch_rest_response(
        &mut self,
        id: &str,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        if self.is_live_with_any_grant(
            id,
            &[
                GrantV2::DiscordRestRead,
                GrantV2::DiscordRestWrite,
                GrantV2::MessageActions,
                GrantV2::DownloadsWrite,
            ],
        ) {
            self.invoke_on_slot(id, |i, wd| i.call_on_rest_response(wd, req_id, res));
        }
    }

    /// Runs `on-rest-intercept` for a single plugin with strict input and `Verdict::Modified` bounds.
    pub fn dispatch_rest_intercept_for(&mut self, id: &str, ev: &RestInterceptEvent) -> Verdict {
        if !self.slots.get(id).is_some_and(|s| {
            s.grants.contains_v2(GrantV2::DiscordRestIntercept)
                && Self::slot_implements_hook(s, ImplementedHooks::ASYNC_CALLBACKS)
                && (s.active.is_some() || s.breaker.needs_restart())
        }) {
            return Verdict::Pass;
        }
        if ev.body_json.len() > MAX_REST_INTERCEPT_BODY_BYTES {
            log::warn!(
                "skipping rest intercept for `{id}`: body {} bytes exceeds {MAX_REST_INTERCEPT_BODY_BYTES}",
                ev.body_json.len()
            );
            return Verdict::Pass;
        }
        if !self.prepare_dispatch(id) {
            return Verdict::Pass;
        }
        let max_out = max_modified_message_len(ev.body_json.len());
        let Some(v) = self.invoke_on_slot(id, |i, wd| i.call_on_rest_intercept(wd, ev)) else {
            return Verdict::Pass;
        };
        match v {
            Verdict::Modified(ref next) if next.len() > max_out => {
                log::warn!("wasm plugin `{id}` rest intercept output exceeded {max_out} bytes");
                Verdict::Pass
            }
            other => other,
        }
    }

    /// Runs `on-rest-intercept` with strict input and `Verdict::Modified` output bounds.
    pub fn dispatch_rest_intercept(&mut self, ev: &RestInterceptEvent) -> Verdict {
        if ev.body_json.len() > MAX_REST_INTERCEPT_BODY_BYTES {
            log::warn!(
                "skipping rest intercept: body {} bytes exceeds {MAX_REST_INTERCEPT_BODY_BYTES}",
                ev.body_json.len()
            );
            return Verdict::Pass;
        }
        for id in self.eligible_ids_for_v2_hook(
            GrantV2::DiscordRestIntercept,
            ImplementedHooks::ASYNC_CALLBACKS,
        ) {
            let verdict = self.dispatch_rest_intercept_for(&id, ev);
            if !matches!(verdict, Verdict::Pass) {
                return verdict;
            }
        }
        Verdict::Pass
    }

    /// Delivers an attachment fetch completion strictly to a live instance holding `AttachmentFetch`,
    /// enforcing `MAX_ATTACHMENT_BYTES`.
    pub fn dispatch_attachment_response(
        &mut self,
        id: &str,
        req_id: u64,
        res: Result<&AttachmentPayload, HostError>,
    ) {
        if !self.is_live_with_any_grant(id, &[GrantV2::AttachmentFetch]) {
            return;
        }
        let checked = match res {
            Ok(payload) if payload.bytes.len() > MAX_ATTACHMENT_BYTES => {
                Err(HostError::LimitExceeded)
            }
            other => other,
        };
        self.invoke_on_slot(id, |i, wd| i.call_on_attachment_response(wd, req_id, checked));
    }

    /// Delivers a store-read completion strictly to a live instance holding `DiscordStoreRead`.
    pub fn dispatch_store_response(
        &mut self,
        id: &str,
        req_id: u64,
        res: Result<&[StoreSnapshotEntry], HostError>,
    ) {
        if self.is_live_with_any_grant(id, &[GrantV2::DiscordStoreRead]) {
            self.invoke_on_slot(id, |i, wd| i.call_on_store_response(wd, req_id, res));
        }
    }

    /// Delivers a composer-text completion strictly to a live instance holding `ComposerRead`.
    pub fn dispatch_composer_text(&mut self, id: &str, req_id: u64, text: Option<&str>) {
        if self.is_live_with_any_grant(id, &[GrantV2::ComposerRead]) {
            self.invoke_on_slot(id, |i, wd| i.call_on_composer_text(wd, req_id, text));
        }
    }

    /// Delivers a visible-channel completion strictly to a live instance holding `Navigation`.
    pub fn dispatch_visible_channel(&mut self, id: &str, req_id: u64, channel_id: Option<&str>) {
        if self.is_live_with_any_grant(id, &[GrantV2::Navigation]) {
            self.invoke_on_slot(id, |i, wd| {
                i.call_on_visible_channel(wd, req_id, channel_id)
            });
        }
    }

    /// Fires a timer strictly on an already-live instance holding `Timers` and `TIMER_CALLBACK`.
    pub fn dispatch_timer(&mut self, id: &str, timer_id: u64, now_ms: u64) {
        let eligible = self.slots.get(id).is_some_and(|s| {
            s.active.is_some()
                && s.grants.contains_v2(GrantV2::Timers)
                && Self::slot_implements_hook(s, ImplementedHooks::TIMER_CALLBACK)
        });
        if eligible {
            self.invoke_on_slot(id, |i, wd| i.call_on_timer(wd, timer_id, now_ms));
        }
    }

    /// Delivers a public HTTPS response strictly to an already-live instance holding `HttpFetch`.
    pub fn dispatch_http_response(&mut self, id: &str, ev: &HttpResponseEvent) {
        if self.is_live_with_any_grant(id, &[GrantV2::HttpFetch]) {
            self.invoke_on_slot(id, |i, wd| i.call_on_http_response(wd, ev));
        }
    }

    /// Fires a subscribed keybind chord strictly on `id` when it holds `Keybind` and `KEYBIND`.
    pub fn dispatch_keybind(&mut self, id: &str, ev: &KeybindEvent) {
        if !self.slots.get(id).is_some_and(|s| {
            s.grants.contains_v2(GrantV2::Keybind)
                && Self::slot_implements_hook(s, ImplementedHooks::KEYBIND)
                && (s.active.is_some() || s.breaker.needs_restart())
        }) {
            return;
        }
        if !self.prepare_dispatch(id) {
            return;
        }
        self.invoke_on_slot(id, |i, wd| i.call_on_keybind(wd, ev));
    }
}
