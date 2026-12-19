//! `replaceGoogleSearch` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod host_matchers;
mod url_helpers;

#[cfg(test)]
mod tests;

use phencord_sdk::{
    read_select, read_string, Cx, CxV2, OpenUrlRequest, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2, SelectChoice, SelectSpec, SettingDef, SettingKind, SettingReader,
    SettingValue, Settings, StringSpec, UrlVerdict,
};

use crate::host_matchers::is_google_host;
use crate::url_helpers::{
    get_query_param, is_valid_public_hostname, parse_http_url, percent_decode, percent_encode,
};

const MAX_URL_BYTES: usize = 2_048;

const ENGINE_CHOICES: &[(&str, &str)] = &[
    ("Off", "off"),
    ("Custom Engine", "custom"),
    ("Google", "Google"),
    ("DuckDuckGo", "DuckDuckGo"),
    ("Brave", "Brave"),
    ("Bing", "Bing"),
    ("Yahoo", "Yahoo"),
    ("Yandex", "Yandex"),
    ("GitHub", "GitHub"),
    ("Reddit", "Reddit"),
    ("Wikipedia", "Wikipedia"),
    ("Startpage", "Startpage"),
    ("Kagi", "Kagi"),
];

const ENGINE_VALUES: &[&str] = &[
    "off",
    "custom",
    "Google",
    "DuckDuckGo",
    "Brave",
    "Bing",
    "Yahoo",
    "Yandex",
    "GitHub",
    "Reddit",
    "Wikipedia",
    "Startpage",
    "Kagi",
];

/// Settings schema for `replaceGoogleSearch`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplaceGoogleSearchSettings {
    pub custom_engine_url: String,
    pub replacement_engine: String,
}

impl Settings for ReplaceGoogleSearchSettings {
    fn schema() -> Vec<SettingDef> {
        vec![
            SettingDef {
                key: "customEngineURL".to_owned(),
                label: "Custom Engine URL".to_owned(),
                description: "The URL of your Engine".to_owned(),
                kind: SettingKind::String(StringSpec {
                    default_val: String::new(),
                    placeholder: "https://example.com/search?q=".to_owned(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "replacementEngine".to_owned(),
                label: "Replacement Engine".to_owned(),
                description: "Search engine that opens instead of Google when you open a Google search link".to_owned(),
                kind: SettingKind::Select(SelectSpec {
                    default_val: "off".to_owned(),
                    options: ENGINE_CHOICES
                        .iter()
                        .map(|&(label, value)| SelectChoice {
                            label: label.to_owned(),
                            value: value.to_owned(),
                        })
                        .collect(),
                }),
                requires_restart: false,
            },
        ]
    }

    fn load(reader: &dyn SettingReader) -> Self {
        let custom_engine_url = read_string(reader, "customEngineURL", "");
        let primary = read_select(reader, "replacementEngine", "off", ENGINE_VALUES);
        // Preserve migrated configs that still store the legacy `engine` key.
        let replacement_engine = if primary != "off" {
            primary
        } else {
            read_select(reader, "engine", "off", ENGINE_VALUES)
        };
        Self {
            custom_engine_url,
            replacement_engine,
        }
    }
}

impl Default for ReplaceGoogleSearchSettings {
    fn default() -> Self {
        Self {
            custom_engine_url: String::new(),
            replacement_engine: "off".to_owned(),
        }
    }
}

/// Replaces Google search links with a configured search engine when opened.
#[phencord_sdk::plugin_v2(
    id = "replaceGoogleSearch",
    name = "ReplaceGoogleSearch",
    description = "Replaces the Google search with different Engine(s)",
    authors = ["aerosstube"],
    tags = ["Utility", "Customisation"],
    needs_v2 = [OpenUrl],
    hooks = [UrlEval],
)]
#[derive(Default)]
pub struct ReplaceGoogleSearchPlugin;

fn is_valid_custom_engine_url(trimmed: &str) -> bool {
    let Some(rest) = trimmed
        .get(..8)
        .filter(|p| p.eq_ignore_ascii_case("https://"))
        .map(|_| &trimmed[8..])
    else {
        return false;
    };
    let Some(authority_end) = rest.find(['/', '?', '#']) else {
        return false;
    };
    let authority = &rest[..authority_end];
    // Reject placeholders, percent-escapes, userinfo, and backslashes in the authority segment.
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('\\')
        || authority.contains("{query}")
        || authority.contains("%s")
        || authority.contains(['%', '{', '}'])
    {
        return false;
    }
    let probe = trimmed.replace("{query}", "q").replace("%s", "q");
    if probe.len() > MAX_URL_BYTES {
        return false;
    }
    let Some(parts) = parse_http_url(&probe) else {
        return false;
    };
    is_valid_public_hostname(&parts.host_lower)
}

fn engine_template<'a>(engine: &str, custom_url: &'a str) -> Option<&'a str> {
    match engine {
        "off" | "" => None,
        "custom" => {
            let trimmed = custom_url.trim();
            is_valid_custom_engine_url(trimmed).then_some(trimmed)
        }
        "Google" => Some("https://www.google.com/search?q="),
        "DuckDuckGo" => Some("https://duckduckgo.com/?q="),
        "Brave" => Some("https://search.brave.com/search?q="),
        "Bing" => Some("https://www.bing.com/search?q="),
        "Yahoo" => Some("https://search.yahoo.com/search?p="),
        "Yandex" => Some("https://yandex.com/search/?text="),
        "GitHub" => Some("https://github.com/search?q="),
        "Reddit" => Some("https://www.reddit.com/search/?q="),
        "Wikipedia" => Some("https://en.wikipedia.org/w/index.php?search="),
        "Startpage" => Some("https://www.startpage.com/sp/search?query="),
        "Kagi" => Some("https://kagi.com/search?q="),
        _ => None,
    }
}

/// Rewrites a Google `/search?q=...` link to the configured replacement engine, or returns `None`.
pub fn rewrite_google_search_url(url: &str, engine: &str, custom_url: &str) -> Option<String> {
    let template = engine_template(engine, custom_url)?;
    let parts = parse_http_url(url)?;
    if !is_google_host(&parts.host_lower) || parts.path != "/search" {
        return None;
    }
    let q = get_query_param(parts.query?, "q")?;
    if q.is_empty() {
        return None;
    }
    let encoded_q = percent_encode(&percent_decode(q, true));
    let rebuilt = if template.contains("{query}") {
        template.replace("{query}", &encoded_q)
    } else if template.contains("%s") {
        template.replace("%s", &encoded_q)
    } else {
        format!("{template}{encoded_q}")
    };
    (rebuilt != url && rebuilt.len() <= MAX_URL_BYTES).then_some(rebuilt)
}

fn is_intercept_active(settings: &ReplaceGoogleSearchSettings) -> bool {
    engine_template(&settings.replacement_engine, &settings.custom_engine_url).is_some()
}

impl Plugin for ReplaceGoogleSearchPlugin {
    type Settings = ReplaceGoogleSearchSettings;

    fn manifest() -> PluginManifest {
        ReplaceGoogleSearchPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ReplaceGoogleSearchPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        ReplaceGoogleSearchPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let active = is_intercept_active(cx.settings());
        cx.urls().set_url_intercept_enabled(active)?;
        Ok(())
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if !matches!(key, "replacementEngine" | "customEngineURL" | "engine") {
            return;
        }
        let active = is_intercept_active(cx.settings());
        let _ = cx.urls().set_url_intercept_enabled(active);
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        let _ = cx.urls().set_url_intercept_enabled(false);
    }

    fn evaluate_open_url(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req: &OpenUrlRequest,
    ) -> UrlVerdict {
        let s = cx.settings();
        match rewrite_google_search_url(&req.url, &s.replacement_engine, &s.custom_engine_url) {
            Some(next) => UrlVerdict::Rewrite(next),
            None => UrlVerdict::Pass,
        }
    }
}
