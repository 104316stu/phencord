//! WASM `@0.2.0` port of `USRBG` (`usrbg`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod db;
mod lenient;

use std::collections::BTreeMap;

use db::{
    clamp_tooltip, is_snowflake, parse_profile_banner, parse_usrbg_database, UsrbgDatabase,
    MAX_NITRO_TRACKED, USRBG_DB_URL,
};
use phencord_sdk::{
    BoundedCache, Cx, CxV2, HostError, HttpMethod, HttpRequest, HttpResponseEvent, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, RestInterceptClass,
    RestInterceptEvent, SettingValue, Settings, UiBadge, UiColor, UiElement, UiLeafElement,
    UiLeafTarget, UiNodeSnapshot, UiOp, UiSurfaceKind, UiTarget, UiTextSpec, Verdict,
};

const RATE_LIMIT_BACKOFF_MS: u64 = 15_000;
const PROFILE_PREFIXES: &[&str] = &["profile-body-", "user-profile-", "member-row-"];
const BADGE_ID: &str = "usrbg-active";

/// Exact 2 catalog settings from `plugins/catalog/entries_c.rs`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct UsrbgSettings {
    #[setting(
        key = "nitroFirst",
        label = "Nitro First",
        description = "Banner to use if both Nitro and USRBG banners are present",
        default = "true",
        options = [
            ("Nitro banner", "true"),
            ("USRBG banner", "false"),
        ],
        requires_restart = false
    )]
    pub nitro_first: String,
    #[setting(
        key = "voiceBackground",
        label = "Voice Background",
        description = "Use USRBG banners as voice chat backgrounds",
        default = true,
        requires_restart = true
    )]
    pub voice_background: bool,
}

/// Single verified `"profile-body"` anchor (no nested duplicate targets).
pub fn usrbg_ui_targets() -> Vec<UiTarget> {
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

fn build_css(settings: &UsrbgSettings, db_count: usize) -> String {
    let voice = if settings.voice_background { "1" } else { "0" };
    let nitro_first = if settings.nitro_first == "true" {
        "1"
    } else {
        "0"
    };
    let voice_rule = if settings.voice_background {
        ".vc-usrbg-voice { background-size: cover; background-position: center; }"
    } else {
        ".vc-usrbg-voice { background-image: none; }"
    };
    format!(
        ":root {{ --phencord-usrbg-entries: {db_count}; --phencord-usrbg-nitro-first: {nitro_first}; --phencord-usrbg-voice: {voice}; }}\n{voice_rule}"
    )
}

#[phencord_sdk::plugin_v2(
    id = "usrbg",
    name = "USRBG",
    description = "Displays user banners from USRBG, allowing anyone to get a banner without Nitro",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme, UiSurface, Time],
    needs_v2 = [HttpFetch, DiscordRestIntercept, UiTapLayout],
    hooks = [UiLayout, AsyncCallbacks, HttpResponse],
)]
#[derive(Debug)]
pub struct Usrbg {
    enabled: bool,
    db: UsrbgDatabase,
    nitro_banners: BoundedCache<bool>,
    pending_http: BTreeMap<u64, ()>,
    backoff_until_ms: Option<u64>,
}

impl Default for Usrbg {
    fn default() -> Self {
        Self {
            enabled: false,
            db: UsrbgDatabase::default(),
            nitro_banners: BoundedCache::new(MAX_NITRO_TRACKED),
            pending_http: BTreeMap::new(),
            backoff_until_ms: None,
        }
    }
}

impl Usrbg {
    pub fn banner_count(&self) -> usize {
        self.db.banners.len()
    }

    /// Resolves effective banner URL for `user_id` honoring `nitroFirst`.
    pub fn resolve_banner(&self, user_id: &str, settings: &UsrbgSettings) -> Option<&str> {
        let nitro_first = settings.nitro_first != "false";
        let has_nitro = self.nitro_banners.get(user_id).copied().unwrap_or(false);
        if nitro_first && has_nitro {
            return None;
        }
        self.db.banners.get(user_id).map(String::as_str)
    }

    fn fetch_database(&mut self, cx: &mut CxV2<'_, UsrbgSettings>) {
        if !self.pending_http.is_empty() {
            return;
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        if self.backoff_until_ms.is_some_and(|u| now_ms < u) {
            return;
        }
        if !cx.http().is_allowed_http_url(USRBG_DB_URL) {
            return;
        }
        let req = HttpRequest {
            method: HttpMethod::Get,
            url: USRBG_DB_URL.to_owned(),
            headers: Vec::new(),
            body: None,
            timeout_ms: Some(10_000),
        };
        match cx.http().http_fetch(&req) {
            Ok(req_id) => {
                self.pending_http.insert(req_id, ());
            }
            Err(HostError::LimitExceeded) => {
                self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
            }
            Err(_) => {}
        }
    }
}

impl Plugin for Usrbg {
    type Settings = UsrbgSettings;

    fn manifest() -> PluginManifest {
        Usrbg::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
    }
}

impl PluginV2 for Usrbg {
    fn manifest_v2() -> PluginManifestV2 {
        Usrbg::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.backoff_until_ms = None;
        cx.rest()
            .subscribe_rest_responses(&[RestInterceptClass::UserProfile])?;
        cx.ui_tap().set_ui_targets(&usrbg_ui_targets())?;
        let css = build_css(cx.settings(), self.db.banners.len());
        let _ = cx.ui().set_css(&css);
        self.fetch_database(cx);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        let ids: Vec<u64> = self.pending_http.keys().copied().collect();
        for id in ids {
            let _ = cx.http().cancel_http(id);
        }
        self.pending_http.clear();
        self.db.banners.clear();
        self.nitro_banners.clear();
        self.backoff_until_ms = None;
        let _ = cx.rest().subscribe_rest_responses(&[]);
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
        let css = build_css(cx.settings(), self.db.banners.len());
        let _ = cx.ui().set_css(&css);
        let _ = cx.ui().request_refresh();
    }

    fn on_rest_intercept(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if !self.enabled || ev.class != RestInterceptClass::UserProfile {
            return Verdict::Pass;
        }
        if let Some((uid, has_banner)) = parse_profile_banner(&ev.body_json) {
            self.nitro_banners.insert(uid, has_banner);
        }
        Verdict::Pass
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
        let settings = cx.settings().clone();
        let Some(url) = self.resolve_banner(&uid, &settings) else {
            return Vec::new();
        };
        let tip = clamp_tooltip(&format!("USRBG banner: {url}"));
        let _ = cx.ui().upsert_badge(&UiBadge {
            id: BADGE_ID.to_owned(),
            target_id: uid,
            surface: UiSurfaceKind::UserProfile,
            text: "USRBG".to_owned(),
            tooltip: Some(tip.clone()),
            color_hex: Some("#5865F2".to_owned()),
        });
        vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
            UiTextSpec {
                text: "USRBG Banner".to_owned(),
                color: Some(UiColor::SemanticToken("muted".to_owned())),
                font_size_px: Some(11.0),
                bold: false,
                tooltip: Some(tip),
            },
        )))]
    }

    fn on_http_response(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &HttpResponseEvent) {
        if self.pending_http.remove(&ev.req_id).is_none() || !self.enabled {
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
        if let Some(db) = parse_usrbg_database(&ev.body) {
            self.db = db;
            let css = build_css(cx.settings(), self.db.banners.len());
            let _ = cx.ui().set_css(&css);
            let _ = cx.ui().request_refresh();
        }
    }
}

#[cfg(test)]
mod tests;
