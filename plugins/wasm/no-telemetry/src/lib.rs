//! `noTrack` (`no-telemetry`) ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod json_rewrite;

use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   TelemetryPolicy,
   Verdict,
   filter_url_query_params,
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
      description = "Block usage statistics, and clean Discord links in your messages",
      default = true
   )]
   pub disable_analytics: bool,
   #[setting(
      key = "enableSentry",
      label = "Enable Sentry",
      description = "Let Discord send crash reports",
      default = false,
      requires_restart = true
   )]
   pub enable_sentry:     bool,
}

impl Default for NoTrackSettings {
   fn default() -> Self {
      Self {
         disable_analytics: true,
         enable_sentry:     false,
      }
   }
}

/// Disables Discord analytics/metrics uploads, Sentry crash reporting, and
/// outbound Discord tracking fields/query parameters.
#[phencord_sdk::plugin_v2(
    id = "noTrack",
    name = "NoTrack",
    description = "Stops Discord from sending usage statistics and crash reports about you, and takes tracking parts out of Discord links in messages you send",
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
         block_uploads:       s.disable_analytics,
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
      let is_http = tail
         .as_bytes()
         .get(..7)
         .is_some_and(|b| b.eq_ignore_ascii_case(b"http://"));
      let is_https = tail
         .as_bytes()
         .get(..8)
         .is_some_and(|b| b.eq_ignore_ascii_case(b"https://"));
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
      if !self.active || payload_json.len() > json_rewrite::MAX_PAYLOAD_BYTES {
         return Verdict::Pass;
      }
      let s = *cx.settings();
      if !s.disable_analytics && s.enable_sentry {
         return Verdict::Pass;
      }
      let should_drop = |key: &str| {
         (s.disable_analytics && ANALYTICS_PAYLOAD_KEYS.contains(&key))
            || (!s.enable_sentry && SENTRY_PAYLOAD_KEYS.contains(&key))
      };
      let rewrite = s.disable_analytics.then_some(rewrite_discord_urls_in_text);
      match json_rewrite::sanitize_outgoing_payload(payload_json, should_drop, rewrite) {
         Some(updated) => Verdict::Modified(updated),
         None => Verdict::Pass,
      }
   }
}

#[cfg(test)] mod tests;
