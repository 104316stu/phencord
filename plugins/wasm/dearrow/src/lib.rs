//! WASM `@0.2.0` port of `Dearrow` (`dearrow`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod json_rewrite;
mod lenient;
pub mod youtube;

use std::collections::{BTreeMap, HashMap};

use json_rewrite::{rewrite_youtube_embeds, scan_youtube_embeds};
use phencord_sdk::{
    BoundedCache, Cx, CxV2, HostError, HttpMethod, HttpRequest, HttpResponseEvent, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue, Settings,
    UiButtonSpec, UiElement, UiLeafElement, UiLeafTarget, UiMouseEvent, UiMouseVerdict,
    UiNodeSnapshot, UiOp, UiTarget, UiTextOp, UiTextSnapshot, Verdict,
};
use youtube::{
    branding_url, clamp_tooltip, is_valid_video_id, parse_branding_response, DearrowEntry,
    MAX_CACHE_ENTRIES,
};

const MAX_IN_FLIGHT_HTTP: usize = 2;
const RATE_LIMIT_BACKOFF_MS: u64 = 15_000;
const TOGGLE_ACTION: &str = "dearrow.toggle";
const EMBED_TITLE_PREFIX: &str = "embed-title-";

/// Exact 3 catalog settings from `plugins/catalog/entries_a.rs`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct DearrowSettings {
    #[setting(
        key = "hideButton",
        label = "Hide Button",
        description = "Hides the Dearrow button from YouTube embeds",
        default = false,
        requires_restart = true
    )]
    pub hide_button: bool,
    #[setting(
        key = "replaceElements",
        label = "Replace Elements",
        description = "Choose which elements of the embed will be replaced",
        default = "0",
        options = [
            ("Everything (Titles & Thumbnails)", "0"),
            ("Titles", "1"),
            ("Thumbnails", "2"),
        ],
        requires_restart = true
    )]
    pub replace_elements: String,
    #[setting(
        key = "dearrowByDefault",
        label = "Dearrow By Default",
        description = "Dearrow videos automatically",
        default = true,
        requires_restart = false
    )]
    pub dearrow_by_default: bool,
}

fn replace_flags(settings: &DearrowSettings) -> (bool, bool) {
    match settings.replace_elements.as_str() {
        "1" => (true, false),
        "2" => (false, true),
        _ => (true, true),
    }
}

/// Verified `embed-title-*` text scope.
pub fn dearrow_text_scopes() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
        EMBED_TITLE_PREFIX.to_owned(),
    ))]
}

#[phencord_sdk::plugin_v2(
    id = "dearrow",
    name = "Dearrow",
    description = "Makes YouTube embed titles and thumbnails less sensationalist, powered by Dearrow",
    authors = ["aerosstube"],
    tags = ["Media", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, DynamicTheme, Time],
    needs_v2 = [HttpFetch, UiTapLayout, UiTapText, UiTapMouse],
    hooks = [IncomingMessage, UiLayout, UiText, UiMouse, HttpResponse],
)]
#[derive(Debug)]
pub struct Dearrow {
    enabled: bool,
    entries: BoundedCache<DearrowEntry>,
    title_to_video: BoundedCache<String>,
    toggled_original: BoundedCache<bool>,
    pending_http: BTreeMap<u64, String>,
    backoff_until_ms: Option<u64>,
}

impl Default for Dearrow {
    fn default() -> Self {
        Self {
            enabled: false,
            entries: BoundedCache::new(MAX_CACHE_ENTRIES),
            title_to_video: BoundedCache::new(MAX_CACHE_ENTRIES),
            toggled_original: BoundedCache::new(MAX_CACHE_ENTRIES),
            pending_http: BTreeMap::new(),
            backoff_until_ms: None,
        }
    }
}

impl Dearrow {
    pub fn cached_entry(&self, video_id: &str) -> Option<&DearrowEntry> {
        self.entries.get(video_id)
    }

    fn is_showing_dearrow(&self, video_id: &str, settings: &DearrowSettings) -> bool {
        let user_orig = self.toggled_original.get(video_id).copied();
        match user_orig {
            Some(show_original) => !show_original,
            None => settings.dearrow_by_default,
        }
    }

    fn resolve_video_from_anchor(&self, raw: &str) -> Option<String> {
        let suffix = raw.strip_prefix(EMBED_TITLE_PREFIX)?;
        let candidate = suffix.split(['-', '.']).next().unwrap_or(suffix);
        if is_valid_video_id(candidate) {
            return Some(candidate.to_owned());
        }
        None
    }

    fn maybe_fetch_video(&mut self, cx: &mut CxV2<'_, DearrowSettings>, video_id: &str) {
        if self.entries.contains_key(video_id)
            || self.pending_http.values().any(|v| v == video_id)
            || self.pending_http.len() >= MAX_IN_FLIGHT_HTTP
        {
            return;
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        if self.backoff_until_ms.is_some_and(|u| now_ms < u) {
            return;
        }
        let Some(url) = branding_url(video_id) else {
            return;
        };
        if !cx.http().is_allowed_http_url(&url) {
            return;
        }
        let req = HttpRequest {
            method: HttpMethod::Get,
            url,
            headers: Vec::new(),
            body: None,
            timeout_ms: Some(6_000),
        };
        match cx.http().http_fetch(&req) {
            Ok(req_id) => {
                self.pending_http.insert(req_id, video_id.to_owned());
            }
            Err(HostError::LimitExceeded) => {
                self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
            }
            Err(_) => {}
        }
    }

    fn apply_ui_targets(&self, cx: &mut CxV2<'_, DearrowSettings>) -> Result<(), PluginError> {
        let scopes = dearrow_text_scopes();
        cx.ui_tap().set_ui_text_scopes(&scopes)?;
        if cx.settings().hide_button {
            cx.ui_tap().set_ui_targets(&[])?;
        } else {
            cx.ui_tap().set_ui_targets(&scopes)?;
        }
        Ok(())
    }
}

impl Plugin for Dearrow {
    type Settings = DearrowSettings;

    fn manifest() -> PluginManifest {
        Dearrow::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
    }
}

impl PluginV2 for Dearrow {
    fn manifest_v2() -> PluginManifestV2 {
        Dearrow::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.backoff_until_ms = None;
        self.apply_ui_targets(cx)?;
        let _ = cx
            .ui()
            .set_css(".vc-dearrow-btn { font-size: 11px; opacity: 0.85; }");
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let ids: Vec<u64> = self.pending_http.keys().copied().collect();
        for id in ids {
            let _ = cx.http().cancel_http(id);
        }
        self.pending_http.clear();
        self.entries.clear();
        self.title_to_video.clear();
        self.toggled_original.clear();
        self.backoff_until_ms = None;
        let _ = cx.ui_tap().set_ui_text_scopes(&[]);
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().clear_css();
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        if key == "hideButton" {
            let _ = self.apply_ui_targets(cx);
        }
        let _ = cx.ui().request_refresh();
    }

    fn on_incoming_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled || !payload_json.contains("youtu") {
            return Verdict::Pass;
        }
        let embeds = scan_youtube_embeds(payload_json);
        if embeds.is_empty() {
            return Verdict::Pass;
        }
        let settings = cx.settings().clone();
        let (rep_titles, rep_thumbs) = replace_flags(&settings);
        let mut active: HashMap<&str, &DearrowEntry> = HashMap::new();
        for emb in &embeds {
            if let Some(ref orig) = emb.original_title {
                let key = orig.trim();
                if !key.is_empty() {
                    self.title_to_video
                        .insert(key.to_owned(), emb.video_id.clone());
                }
            }
            if settings.dearrow_by_default && !self.entries.contains_key(&emb.video_id) {
                self.maybe_fetch_video(cx, &emb.video_id);
            }
        }
        for emb in &embeds {
            if self.is_showing_dearrow(&emb.video_id, &settings) {
                if let Some(entry) = self.entries.get(&emb.video_id) {
                    active.insert(emb.video_id.as_str(), entry);
                }
            }
        }
        match rewrite_youtube_embeds(payload_json, &active, rep_titles, rep_thumbs) {
            Some(next) => Verdict::Modified(next),
            None => Verdict::Pass,
        }
    }

    fn on_ui_text(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        snap: &UiTextSnapshot,
    ) -> Vec<UiTextOp> {
        if !self.enabled {
            return Vec::new();
        }
        let settings = cx.settings().clone();
        let (rep_titles, _) = replace_flags(&settings);
        if !rep_titles {
            return Vec::new();
        }
        let vid = snap
            .id_path
            .iter()
            .find_map(|id| self.resolve_video_from_anchor(id))
            .or_else(|| self.title_to_video.get(snap.text.trim()).cloned());
        let Some(video_id) = vid else {
            return Vec::new();
        };
        if !self.is_showing_dearrow(&video_id, &settings) {
            return Vec::new();
        }
        let Some(entry) = self.entries.get(&video_id) else {
            return Vec::new();
        };
        match entry.title.as_deref() {
            Some(title) if !title.is_empty() && title != snap.text => {
                vec![UiTextOp::SetText(title.to_owned())]
            }
            _ => Vec::new(),
        }
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || cx.settings().hide_button {
            return Vec::new();
        }
        let anchor = node.id_name.as_deref().or(node.automation_id.as_deref());
        let Some(video_id) = anchor.and_then(|a| self.resolve_video_from_anchor(a)) else {
            return Vec::new();
        };
        let settings = cx.settings().clone();
        let showing = self.is_showing_dearrow(&video_id, &settings);
        let label = if showing { "Original" } else { "Dearrow" };
        let tip = if showing {
            clamp_tooltip("Show original YouTube title and thumbnail")
        } else {
            clamp_tooltip("Show Dearrow replacement title and thumbnail")
        };
        vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Button(
            UiButtonSpec {
                action_id: TOGGLE_ACTION.to_owned(),
                label: label.to_owned(),
                tooltip: Some(tip),
                target_id: Some(video_id),
                payload_json: None,
            },
        )))]
    }

    fn on_ui_mouse_action(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &UiMouseEvent,
    ) -> UiMouseVerdict {
        if !self.enabled || ev.action_id != TOGGLE_ACTION {
            return UiMouseVerdict::default();
        }
        if let Some(vid) = ev.target_id.as_deref().filter(|s| is_valid_video_id(s)) {
            let currently_dearrow = self.is_showing_dearrow(vid, cx.settings());
            self.toggled_original
                .insert(vid.to_owned(), currently_dearrow);
            if currently_dearrow && !self.entries.contains_key(vid) {
                self.maybe_fetch_video(cx, vid);
            }
            let _ = cx.ui().request_refresh();
        }
        UiMouseVerdict {
            stop_propagation: true,
        }
    }

    fn on_http_response(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &HttpResponseEvent) {
        let Some(video_id) = self.pending_http.remove(&ev.req_id) else {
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
            return;
        }
        if let Some(entry) = parse_branding_response(&video_id, &ev.body) {
            self.entries.insert(video_id, entry);
            let _ = cx.ui().request_refresh();
        }
    }
}

#[cfg(test)]
mod tests;
