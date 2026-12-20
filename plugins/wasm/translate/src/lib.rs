//! WASM `@0.2.0` port of `Translate` (`translate`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod api;
pub mod parse;
pub mod settings;

use std::collections::BTreeMap;

use api::{build_translate_request, parse_translate_response, TranslateService};
use parse::{
    ancestor_message_id, clamp_tooltip, is_snowflake, parse_message_payload, sanitize_text,
    truncate_utf8_bytes, MAX_DISPLAY_BYTES, MAX_MSG_CACHE, MAX_TRANSLATION_CACHE,
};
use phencord_sdk::{
    BoundedCache, Cx, CxV2, DynamicMenuItem, HostError, HttpResponseEvent, MenuKind,
    MenuTarget, MouseButton, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, ToastKind, UiButtonSpec, UiColor, UiElement, UiLeafElement, UiLeafTarget,
    UiMouseEvent, UiMouseVerdict, UiNodeSnapshot, UiOp, UiTarget, UiTextSpec, Verdict,
};
pub use settings::TranslateSettings;

const MAX_IN_FLIGHT_HTTP: usize = 2;
const MAX_PENDING_COMPOSER: usize = 8;
const CHAT_BAR_ACTION: &str = "translate.chatbar";
const DISMISS_ACTION: &str = "translate.dismiss";
const MENU_TRANSLATE_ID: &str = "translate.msg";
const MENU_DISMISS_ID: &str = "translate.dismiss";
const RATE_LIMIT_BACKOFF_MS: u64 = 15_000;

#[derive(Clone, Debug)]
struct CachedTranslation {
    text: String,
    detected_source: Option<String>,
    service: TranslateService,
}

#[derive(Clone, Debug)]
enum PendingKind {
    Message { msg_id: String },
    Draft { cache_key: String },
    AutoPreview { cache_key: String },
}

#[derive(Clone, Debug)]
struct PendingFetch {
    kind: PendingKind,
    service: TranslateService,
}

/// Verified UI targets for `Translate` (single flat list, zero nested duplicates).
pub fn translate_ui_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("chat-bar-panel".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            "message-accessories-after".to_owned(),
        )),
    ]
}

#[phencord_sdk::plugin_v2(
    id = "translate",
    name = "Translate",
    description = "Translate messages with Google Translate, DeepL or Kagi.",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, IncomingMessage, Notifications, DynamicTheme, Time],
    needs_v2 = [HttpFetch, ContextMenus, UiTapLayout, UiTapMouse, ComposerRead, ComposerWrite],
    hooks = [OutgoingMessage, IncomingMessage, UiLayout, UiMouse, MenuContributor, AsyncCallbacks, HttpResponse],
)]
#[derive(Debug)]
pub struct Translate {
    enabled: bool,
    auto_override: Option<bool>,
    msg_texts: BoundedCache<String>,
    translations: BoundedCache<CachedTranslation>,
    draft_cache: BoundedCache<String>,
    pending_http: BTreeMap<u64, PendingFetch>,
    pending_composer: BTreeMap<u64, ()>,
    backoff_until_ms: Option<u64>,
}

impl Default for Translate {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_override: None,
            msg_texts: BoundedCache::new(MAX_MSG_CACHE),
            translations: BoundedCache::new(MAX_TRANSLATION_CACHE),
            draft_cache: BoundedCache::new(MAX_TRANSLATION_CACHE),
            pending_http: BTreeMap::new(),
            pending_composer: BTreeMap::new(),
            backoff_until_ms: None,
        }
    }
}

impl Translate {
    pub fn cached_translation(&self, msg_id: &str) -> Option<&str> {
        self.translations.get(msg_id).map(|c| c.text.as_str())
    }

    pub fn auto_translate_active(&self, settings: &TranslateSettings) -> bool {
        self.auto_override.unwrap_or(settings.auto_translate)
    }

    fn dispatch_fetch(
        &mut self,
        cx: &mut CxV2<'_, TranslateSettings>,
        text: &str,
        kind: PendingKind,
        src_lang: &str,
        dst_lang: &str,
    ) {
        let now_ms = cx.time().now_ms().unwrap_or(0);
        if self
            .backoff_until_ms
            .is_some_and(|until| now_ms < until)
        {
            return;
        }
        if self.pending_http.len() >= MAX_IN_FLIGHT_HTTP {
            return;
        }
        let settings = cx.settings().clone();
        let service = TranslateService::from_setting(&settings.service);
        let req = match build_translate_request(&settings, text, src_lang, dst_lang) {
            Ok(req) => req,
            Err(msg) => {
                let _ = cx.system().show_typed_toast(msg, ToastKind::Warning);
                return;
            }
        };
        if !cx.http().is_allowed_http_url(&req.url) {
            return;
        }
        match cx.http().http_fetch(&req) {
            Ok(req_id) => {
                self.pending_http
                    .insert(req_id, PendingFetch { kind, service });
            }
            Err(HostError::LimitExceeded) => {
                self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
            }
            Err(_) => {
                cx.log().warn("translate request failed to queue");
            }
        }
    }

    fn draft_cache_key(settings: &TranslateSettings, text: &str) -> String {
        format!(
            "{}:{}:{}:{}",
            TranslateService::from_setting(&settings.service).as_str(),
            settings.sent_input.trim(),
            settings.sent_output.trim(),
            truncate_utf8_bytes(text.trim(), 256)
        )
    }

    fn build_chat_bar_button(&self, settings: &TranslateSettings) -> UiOp {
        let service = TranslateService::from_setting(&settings.service);
        let auto_on = self.auto_translate_active(settings);
        let tip = if settings.show_auto_translate_tooltip && auto_on {
            format!(
                "Translate ({} • {}->{}) • Auto-translate ON",
                service.display_name(),
                settings.sent_input.trim(),
                settings.sent_output.trim()
            )
        } else {
            format!(
                "Translate draft via {} ({}->{})",
                service.display_name(),
                settings.sent_input.trim(),
                settings.sent_output.trim()
            )
        };
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Button(UiButtonSpec {
            action_id: CHAT_BAR_ACTION.to_owned(),
            label: "Language".to_owned(),
            tooltip: Some(clamp_tooltip(&tip)),
            target_id: None,
            payload_json: None,
        })))
    }
}

impl Plugin for Translate {
    type Settings = TranslateSettings;

    fn manifest() -> PluginManifest {
        Translate::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
    }
}

impl PluginV2 for Translate {
    fn manifest_v2() -> PluginManifestV2 {
        Translate::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.auto_override = None;
        self.backoff_until_ms = None;
        cx.ui_tap().register_menu_contributor(&[MenuKind::Message])?;
        cx.ui_tap().set_ui_targets(&translate_ui_targets())?;
        let _ = cx
            .ui()
            .set_css(".vc-translate-chip { font-size: 12px; opacity: 0.9; }");
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let ids: Vec<u64> = self.pending_http.keys().copied().collect();
        for id in ids {
            let _ = cx.http().cancel_http(id);
        }
        self.pending_http.clear();
        self.pending_composer.clear();
        self.msg_texts.clear();
        self.translations.clear();
        self.draft_cache.clear();
        self.auto_override = None;
        self.backoff_until_ms = None;
        let _ = cx.ui_tap().unregister_menu_contributors();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().clear_css();
    }

    fn on_setting_changed_v2(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if key == "autoTranslate" {
            self.auto_override = None;
        }
    }

    fn on_incoming_message_v2(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        if let Some(msg) = parse_message_payload(payload_json) {
            if let Some(id) = msg.id.filter(|s| is_snowflake(s)) {
                if !msg.content.trim().is_empty() {
                    self.msg_texts.insert(id, msg.content);
                }
            }
        }
        Verdict::Pass
    }

    fn on_outgoing_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let settings = cx.settings().clone();
        if !self.auto_translate_active(&settings) {
            return Verdict::Pass;
        }
        if let Some(msg) = parse_message_payload(payload_json) {
            if !msg.content.trim().is_empty() {
                let cache_key = Self::draft_cache_key(&settings, &msg.content);
                if self.draft_cache.get(&cache_key).is_none() {
                    self.dispatch_fetch(
                        cx,
                        &msg.content,
                        PendingKind::AutoPreview { cache_key },
                        &settings.sent_input,
                        &settings.sent_output,
                    );
                }
            }
        }
        Verdict::Pass
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.enabled || target.kind != MenuKind::Message {
            return Vec::new();
        }
        let Some(msg_id) = target.message_id.as_deref().filter(|id| is_snowflake(id)) else {
            return Vec::new();
        };
        if self.translations.contains_key(msg_id) {
            return vec![DynamicMenuItem {
                item_id: MENU_DISMISS_ID.to_owned(),
                label: "Dismiss Translation".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            }];
        }
        if self.msg_texts.contains_key(msg_id) {
            return vec![DynamicMenuItem {
                item_id: MENU_TRANSLATE_ID.to_owned(),
                label: "Translate".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            }];
        }
        Vec::new()
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        if !self.enabled || target.kind != MenuKind::Message {
            return;
        }
        let Some(msg_id) = target.message_id.as_deref().filter(|id| is_snowflake(id)) else {
            return;
        };
        match item_id {
            MENU_DISMISS_ID => {
                self.translations.remove(msg_id);
                let _ = cx.ui().request_refresh();
            }
            MENU_TRANSLATE_ID => {
                let Some(text) = self.msg_texts.get(msg_id).cloned() else {
                    return;
                };
                let settings = cx.settings().clone();
                self.dispatch_fetch(
                    cx,
                    &text,
                    PendingKind::Message {
                        msg_id: msg_id.to_owned(),
                    },
                    &settings.received_input,
                    &settings.received_output,
                );
            }
            _ => {}
        }
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled {
            return Vec::new();
        }
        let anchor = node.id_name.as_deref().or(node.automation_id.as_deref());
        match anchor {
            Some("chat-bar-panel") => {
                let settings = cx.settings().clone();
                vec![self.build_chat_bar_button(&settings)]
            }
            Some("message-accessories-after") => {
                let Some(msg_id) = ancestor_message_id(&node.ancestors) else {
                    return Vec::new();
                };
                let Some(cached) = self.translations.get(&msg_id) else {
                    return Vec::new();
                };
                let src = cached.detected_source.as_deref().unwrap_or("auto");
                let tip = clamp_tooltip(&format!(
                    "Translated from {src} using {}",
                    cached.service.display_name()
                ));
                let display = truncate_utf8_bytes(&sanitize_text(&cached.text, false), MAX_DISPLAY_BYTES);
                vec![UiOp::PushElement(UiElement::Row(phencord_sdk::UiBoxSpec {
                    gap_px: Some(6.0),
                    padding_px: Some(2.0),
                    children: vec![
                        UiLeafElement::Text(UiTextSpec {
                            text: display,
                            color: Some(UiColor::SemanticToken("muted".to_owned())),
                            font_size_px: Some(12.0),
                            bold: false,
                            tooltip: Some(tip),
                        }),
                        UiLeafElement::Button(UiButtonSpec {
                            action_id: DISMISS_ACTION.to_owned(),
                            label: "Dismiss".to_owned(),
                            tooltip: Some("Dismiss translation".to_owned()),
                            target_id: Some(msg_id),
                            payload_json: None,
                        }),
                    ],
                }))]
            }
            _ => Vec::new(),
        }
    }

    fn on_ui_mouse_action(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &UiMouseEvent,
    ) -> UiMouseVerdict {
        if !self.enabled {
            return UiMouseVerdict::default();
        }
        match ev.action_id.as_str() {
            CHAT_BAR_ACTION => {
                if ev.shift || ev.button == MouseButton::Right {
                    let next = !self.auto_translate_active(cx.settings());
                    self.auto_override = Some(next);
                    let _ = cx.ui().request_refresh();
                } else if self.pending_composer.len() < MAX_PENDING_COMPOSER {
                    if let Ok(req_id) = cx.composer().request_composer_text() {
                        self.pending_composer.insert(req_id, ());
                    }
                }
                UiMouseVerdict {
                    stop_propagation: true,
                }
            }
            DISMISS_ACTION => {
                if let Some(msg_id) = ev.target_id.as_deref() {
                    self.translations.remove(msg_id);
                    let _ = cx.ui().request_refresh();
                }
                UiMouseVerdict {
                    stop_propagation: true,
                }
            }
            _ => UiMouseVerdict::default(),
        }
    }

    fn on_composer_text(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        text: Option<&str>,
    ) {
        if self.pending_composer.remove(&req_id).is_none() || !self.enabled {
            return;
        }
        let Some(draft) = text.map(str::trim).filter(|s| !s.is_empty()) else {
            return;
        };
        let settings = cx.settings().clone();
        let cache_key = Self::draft_cache_key(&settings, draft);
        if let Some(cached) = self.draft_cache.get(&cache_key).cloned() {
            let _ = cx.composer().composer_replace(&cached);
            return;
        }
        self.dispatch_fetch(
            cx,
            draft,
            PendingKind::Draft { cache_key },
            &settings.sent_input,
            &settings.sent_output,
        );
    }

    fn on_http_response(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &HttpResponseEvent) {
        let Some(pending) = self.pending_http.remove(&ev.req_id) else {
            return;
        };
        if !self.enabled {
            return;
        }
        if ev.status == 429 || matches!(ev.error, Some(HostError::LimitExceeded)) {
            let now_ms = cx.time().now_ms().unwrap_or(0);
            self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
            return;
        }
        if ev.error.is_some() || !(200..300).contains(&ev.status) {
            let _ = cx
                .system()
                .show_typed_toast("Translation failed", ToastKind::Failure);
            return;
        }
        let Some(parsed) = parse_translate_response(pending.service, &ev.body) else {
            return;
        };
        match pending.kind {
            PendingKind::Message { msg_id } => {
                self.translations.insert(
                    msg_id,
                    CachedTranslation {
                        text: parsed.text,
                        detected_source: parsed.detected_source,
                        service: pending.service,
                    },
                );
                let _ = cx.ui().request_refresh();
            }
            PendingKind::Draft { cache_key } => {
                let settings = cx.settings().clone();
                self.draft_cache.insert(cache_key, parsed.text.clone());
                let _ = cx.composer().composer_replace(&parsed.text);
                if settings.show_auto_translate_tooltip {
                    let _ = cx.system().show_typed_toast(
                        "Draft translated",
                        ToastKind::Success,
                    );
                }
            }
            PendingKind::AutoPreview { cache_key } => {
                let settings = cx.settings().clone();
                self.draft_cache.insert(cache_key, parsed.text.clone());
                if settings.show_auto_translate_tooltip {
                    let preview =
                        truncate_utf8_bytes(&sanitize_text(&parsed.text, false), MAX_DISPLAY_BYTES);
                    let notice = clamp_tooltip(&format!("Auto-translate preview: {preview}"));
                    let _ = cx.system().show_typed_toast(&notice, ToastKind::Info);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
