//! WASM `@0.2.0` port of `Decor` (`decor`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod api;

use std::collections::BTreeMap;

use api::{
    clamp_tooltip, is_snowflake, parse_presets_response, parse_user_decorations_map,
    user_decoration_url, validate_decoration_target, PresetDecoration, DECOR_CDN_BASE,
    DECOR_OAUTH_URL, DECOR_PRESETS_URL, MAX_DECORATIONS, MAX_USER_DECORS,
};
use phencord_sdk::{
    BoundedCache, Cx, CxV2, HostError, HttpMethod, HttpRequest, HttpResponseEvent, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue, Settings, UiBadge,
    UiBoxSpec, UiButtonSpec, UiColor, UiElement, UiLeafElement, UiLeafTarget, UiMouseEvent,
    UiMouseVerdict, UiNodeSnapshot, UiOp, UiSurfaceKind, UiTarget, UiTextSpec,
};

const MAX_IN_FLIGHT_HTTP: usize = 2;
const RATE_LIMIT_BACKOFF_MS: u64 = 15_000;
const ACTION_AUTH: &str = "decor.auth";
const BADGE_ID: &str = "decor-active";
const PROFILE_PREFIXES: &[&str] = &["profile-body-", "user-profile-", "member-row-"];

/// Exact 2 catalog settings from `plugins/catalog/entries_a.rs`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct DecorSettings {
    #[setting(
        key = "changeDecoration",
        label = "Change Decoration",
        description = "",
        default = "",
        placeholder = "Decor preset hash or asset URL",
        requires_restart = false
    )]
    pub change_decoration: String,
    #[setting(
        key = "agreedToGuidelines",
        label = "Agreed To Guidelines",
        description = "Agreed to guidelines",
        default = false,
        requires_restart = false
    )]
    pub agreed_to_guidelines: bool,
}

/// Single verified `"profile-body"` anchor (no nested duplicate targets).
pub fn decor_ui_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
        "profile-body".to_owned(),
    ))]
}

fn resolve_profile_user_id(node: &UiNodeSnapshot) -> Option<String> {
    if let Some(n) = node.id_number.filter(|&n| n != 0) {
        let s = n.to_string();
        if is_snowflake(&s) {
            return Some(s);
        }
    }
    for anc in &node.ancestors {
        for raw in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            for prefix in PROFILE_PREFIXES {
                if let Some(rest) = raw.strip_prefix(prefix) {
                    let head = rest.split(['-', '.']).next().unwrap_or("");
                    if is_snowflake(head) {
                        return Some(head.to_owned());
                    }
                }
            }
        }
        if let Some(n) = anc.id_number.filter(|&n| n != 0) {
            let s = n.to_string();
            if is_snowflake(&s) {
                return Some(s);
            }
        }
    }
    None
}

fn build_css(settings: &DecorSettings, preset_count: usize) -> String {
    let agreed = u8::from(settings.agreed_to_guidelines);
    let url = validate_decoration_target(&settings.change_decoration).unwrap_or_default();
    if url.is_empty() {
        format!(
            ":root {{ --phencord-decor-presets: {preset_count}; --phencord-decor-agreed: {agreed}; }}"
        )
    } else {
        format!(
            ":root {{ --phencord-decor-presets: {preset_count}; --phencord-decor-agreed: {agreed}; --phencord-decor-active-url: url(\"{url}\"); }}"
        )
    }
}

#[derive(Clone, Debug)]
enum PendingKind {
    Presets,
    Users { user_id: String },
}

#[phencord_sdk::plugin_v2(
    id = "decor",
    name = "Decor",
    description = "Create and use your own custom avatar decorations, or pick your favorite from the presets.",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme, UiSurface, Time],
    needs_v2 = [HttpFetch, OpenUrl, UiTapLayout, UiTapMouse],
    hooks = [UiLayout, UiMouse, HttpResponse],
)]
#[derive(Debug)]
pub struct Decor {
    enabled: bool,
    presets: Vec<PresetDecoration>,
    user_decorations: BoundedCache<Option<String>>,
    pending_http: BTreeMap<u64, PendingKind>,
    backoff_until_ms: Option<u64>,
}

impl Default for Decor {
    fn default() -> Self {
        Self {
            enabled: false,
            presets: Vec::new(),
            user_decorations: BoundedCache::new(MAX_USER_DECORS),
            pending_http: BTreeMap::new(),
            backoff_until_ms: None,
        }
    }
}

impl Decor {
    pub fn preset_count(&self) -> usize {
        self.presets.len()
    }

    pub fn user_decoration_url(&self, user_id: &str) -> Option<String> {
        let hash = self.user_decorations.get(user_id)?.as_deref()?;
        Some(format!("{DECOR_CDN_BASE}/{hash}.png"))
    }

    fn dispatch_get(&mut self, cx: &mut CxV2<'_, DecorSettings>, url: &str, kind: PendingKind) {
        if self.pending_http.len() >= MAX_IN_FLIGHT_HTTP {
            return;
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        if self.backoff_until_ms.is_some_and(|u| now_ms < u) {
            return;
        }
        if !cx.http().is_allowed_http_url(url) {
            return;
        }
        let req = HttpRequest {
            method: HttpMethod::Get,
            url: url.to_owned(),
            headers: Vec::new(),
            body: None,
            timeout_ms: Some(8_000),
        };
        match cx.http().http_fetch(&req) {
            Ok(req_id) => {
                self.pending_http.insert(req_id, kind);
            }
            Err(HostError::LimitExceeded) => {
                self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
            }
            Err(_) => {}
        }
    }

    fn maybe_fetch_user(&mut self, cx: &mut CxV2<'_, DecorSettings>, user_id: &str) {
        if self.user_decorations.contains_key(user_id)
            || self
                .pending_http
                .values()
                .any(|k| matches!(k, PendingKind::Users { user_id: u } if u == user_id))
        {
            return;
        }
        if let Some(url) = user_decoration_url(user_id) {
            self.dispatch_get(
                cx,
                &url,
                PendingKind::Users {
                    user_id: user_id.to_owned(),
                },
            );
        }
    }
}

impl Plugin for Decor {
    type Settings = DecorSettings;

    fn manifest() -> PluginManifest {
        Decor::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
    }
}

impl PluginV2 for Decor {
    fn manifest_v2() -> PluginManifestV2 {
        Decor::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.backoff_until_ms = None;
        cx.ui_tap().set_ui_targets(&decor_ui_targets())?;
        let css = build_css(cx.settings(), self.presets.len());
        let _ = cx.ui().set_css(&css);
        self.dispatch_get(cx, DECOR_PRESETS_URL, PendingKind::Presets);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let ids: Vec<u64> = self.pending_http.keys().copied().collect();
        for id in ids {
            let _ = cx.http().cancel_http(id);
        }
        self.pending_http.clear();
        self.presets.clear();
        self.user_decorations.clear();
        self.backoff_until_ms = None;
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().remove_badge(BADGE_ID);
        let _ = cx.ui().clear_css();
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        let css = build_css(cx.settings(), self.presets.len());
        let _ = cx.ui().set_css(&css);
        let _ = cx.ui().request_refresh();
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled {
            return Vec::new();
        }
        let anchor = node.id_name.as_deref().or(node.automation_id.as_deref());
        if anchor != Some("profile-body") {
            return Vec::new();
        }
        let Some(uid) = resolve_profile_user_id(node) else {
            return Vec::new();
        };
        if !self.user_decorations.contains_key(&uid) {
            self.maybe_fetch_user(cx, &uid);
        }
        let settings = cx.settings().clone();
        let active_url = self.user_decoration_url(&uid).or_else(|| {
            settings
                .agreed_to_guidelines
                .then(|| validate_decoration_target(&settings.change_decoration))
                .flatten()
        });
        let mut children = Vec::new();
        if let Some(url) = active_url {
            let tip = clamp_tooltip(&format!("Decor asset: {url}"));
            let _ = cx.ui().upsert_badge(&UiBadge {
                id: BADGE_ID.to_owned(),
                target_id: uid,
                surface: UiSurfaceKind::UserProfile,
                text: "Decor".to_owned(),
                tooltip: Some(tip.clone()),
                color_hex: Some("#5865F2".to_owned()),
            });
            children.push(UiLeafElement::Text(UiTextSpec {
                text: "Decor Active".to_owned(),
                color: Some(UiColor::SemanticToken("muted".to_owned())),
                font_size_px: Some(11.0),
                bold: false,
                tooltip: Some(tip),
            }));
        } else if !settings.agreed_to_guidelines {
            children.push(UiLeafElement::Text(UiTextSpec {
                text: "Agree to Decor guidelines to customize.".to_owned(),
                color: Some(UiColor::SemanticToken("muted".to_owned())),
                font_size_px: Some(11.0),
                bold: false,
                tooltip: Some(clamp_tooltip("Enable Agreed To Guidelines in Decor settings")),
            }));
        }
        children.push(UiLeafElement::Button(UiButtonSpec {
            action_id: ACTION_AUTH.to_owned(),
            label: "Authorize Decor".to_owned(),
            tooltip: Some(clamp_tooltip("Open Decor OAuth authorization in browser")),
            target_id: None,
            payload_json: None,
        }));
        vec![UiOp::PushElement(UiElement::Row(UiBoxSpec {
            gap_px: Some(6.0),
            padding_px: Some(4.0),
            children,
        }))]
    }

    fn on_ui_mouse_action(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &UiMouseEvent,
    ) -> UiMouseVerdict {
        if !self.enabled || ev.action_id != ACTION_AUTH {
            return UiMouseVerdict::default();
        }
        let _ = cx.system().open_url(DECOR_OAUTH_URL);
        UiMouseVerdict {
            stop_propagation: true,
        }
    }

    fn on_http_response(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &HttpResponseEvent) {
        let Some(kind) = self.pending_http.remove(&ev.req_id) else {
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
        match kind {
            PendingKind::Presets => {
                let mut parsed = parse_presets_response(&ev.body);
                parsed.truncate(MAX_DECORATIONS);
                self.presets = parsed;
                let css = build_css(cx.settings(), self.presets.len());
                let _ = cx.ui().set_css(&css);
                let _ = cx.ui().request_refresh();
            }
            PendingKind::Users { user_id } => {
                let rows = parse_user_decorations_map(&ev.body);
                let mut matched = None;
                for (uid, hash) in rows {
                    if uid == user_id {
                        matched = hash.clone();
                    }
                    self.user_decorations.insert(uid, hash);
                }
                if !self.user_decorations.contains_key(&user_id) {
                    self.user_decorations.insert(user_id, matched);
                }
                let _ = cx.ui().request_refresh();
            }
        }
    }
}

#[cfg(test)]
mod tests;
