//! `noTrack` (`no-telemetry`) ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue,
    Settings, TelemetryPolicy, Verdict, filter_url_query_params,
};

const ANALYTICS_PAYLOAD_KEYS: &[&str] = &[
    "analytics_location",
    "analytics_source",
    "client_track_timestamp",
    "science_context",
    "telemetry",
];

const SENTRY_PAYLOAD_KEYS: &[&str] = &["sentry_trace", "baggage"];

const DISCORD_ANALYTICS_QUERY_PARAMS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "discord_analytics",
    "client_track_timestamp",
];

#[derive(Clone, Copy, Debug, Settings)]
pub struct NoTrackSettings {
    #[setting(
        key = "disableAnalytics",
        label = "Disable Analytics",
        description = "Block Discord's analytics (science) and metrics uploads",
        default = true
    )]
    pub disable_analytics: bool,
    #[setting(
        key = "enableSentry",
        label = "Enable Sentry",
        description = "Allow Sentry crash reporting (disabled by default)",
        default = false,
        requires_restart = true
    )]
    pub enable_sentry: bool,
}

impl Default for NoTrackSettings {
    fn default() -> Self {
        Self {
            disable_analytics: true,
            enable_sentry: false,
        }
    }
}

/// Disables Discord analytics/metrics uploads, Sentry crash reporting, and
/// outbound Discord tracking fields/query parameters.
#[phencord_sdk::plugin_v2(
    id = "noTrack",
    name = "NoTrack",
    description = "Disable Discord's tracking (analytics/'science'), metrics and Sentry crash reporting",
    authors = ["aerosstube"],
    tags = ["Privacy", "Utility"],
    default_enabled = true,
    requires_restart = false,
    needs = [OutgoingMessage],
    needs_v2 = [TelemetryPolicy],
    hooks = [OutgoingMessage],
)]
#[derive(Default)]
pub struct NoTrackPlugin {
    active: bool,
}

impl NoTrackPlugin {
    fn sync_policy(cx: &mut CxV2<'_, NoTrackSettings>) -> Result<(), PluginError> {
        let s = *cx.settings();
        cx.system().set_telemetry_policy(Some(TelemetryPolicy {
            block_uploads: s.disable_analytics,
            block_crash_reports: !s.enable_sentry,
        }))?;
        Ok(())
    }
}

fn is_discord_app_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or("");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority.split(':').next().unwrap_or("");
    matches!(
        host,
        "discord.com"
            | "www.discord.com"
            | "ptb.discord.com"
            | "canary.discord.com"
            | "discordapp.com"
    )
}

fn sanitize_discord_tracking_url(url: &str) -> Option<String> {
    if !is_discord_app_url(url) {
        return None;
    }
    filter_url_query_params(url, |key| {
        let lower = key.to_ascii_lowercase();
        DISCORD_ANALYTICS_QUERY_PARAMS.contains(&lower.as_str())
    })
}

fn find_next_http_scheme(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut offset = 0usize;
    while offset + 7 <= bytes.len() {
        let slice = &rest[offset..];
        let rel = slice.find(['h', 'H'])?;
        let pos = offset + rel;
        let tail = &rest[pos..];
        let is_http = tail.len() >= 7 && tail[..7].eq_ignore_ascii_case("http://");
        let is_https = tail.len() >= 8 && tail[..8].eq_ignore_ascii_case("https://");
        if is_http || is_https {
            return Some(pos);
        }
        offset = pos + 1;
    }
    None
}

fn rewrite_discord_urls_in_text(text: &str) -> Option<String> {
    if !text.contains("://") {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut changed = false;

    while let Some(pos) = find_next_http_scheme(rest) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let raw_end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | ')' | ']' | '"' | '\''))
            .unwrap_or(after.len());
        let mut url = &after[..raw_end];
        while let Some(last) = url.chars().last() {
            if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') && url.len() > "http://".len() {
                url = &url[..url.len() - last.len_utf8()];
            } else {
                break;
            }
        }
        if let Some(clean) = sanitize_discord_tracking_url(url) {
            if clean != url {
                changed = true;
            }
            out.push_str(&clean);
        } else {
            out.push_str(url);
        }
        rest = &after[url.len()..];
    }

    if !changed {
        return None;
    }
    out.push_str(rest);
    Some(out)
}

impl Plugin for NoTrackPlugin {
    type Settings = NoTrackSettings;

    fn manifest() -> PluginManifest {
        NoTrackPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for NoTrackPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        NoTrackPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        Self::sync_policy(cx)?;
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        let _ = cx.system().set_telemetry_policy(None);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if self.active {
            let _ = Self::sync_policy(cx);
        }
    }

    fn on_outgoing_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.active {
            return Verdict::Pass;
        }
        let s = *cx.settings();
        if !s.disable_analytics && s.enable_sentry {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<serde_json::Value>(payload_json) else {
            return Verdict::Pass;
        };
        let mut modified = false;

        if let Some(obj) = msg.as_object_mut() {
            if s.disable_analytics {
                for &key in ANALYTICS_PAYLOAD_KEYS {
                    if obj.remove(key).is_some() {
                        modified = true;
                    }
                }
            }
            if !s.enable_sentry {
                for &key in SENTRY_PAYLOAD_KEYS {
                    if obj.remove(key).is_some() {
                        modified = true;
                    }
                }
            }
            if s.disable_analytics {
                if let Some(content) = obj.get("content").and_then(|v| v.as_str()) {
                    if let Some(updated) = rewrite_discord_urls_in_text(content) {
                        obj.insert("content".to_owned(), serde_json::Value::String(updated));
                        modified = true;
                    }
                }
            }
        }

        if modified {
            serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
        } else {
            Verdict::Pass
        }
    }
}

#[cfg(test)]
mod tests;
