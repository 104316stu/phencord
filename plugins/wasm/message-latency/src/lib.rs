//! WASM port of `MessageLatency` (`messageLatency`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, Plugin, PluginError, PluginManifest, SettingValue, Settings, Verdict,
};
use serde_json::Value;

const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
const DAY_MS: u64 = 86_400_000;

/// All 3 configurable settings for `MessageLatency`, matching the native plugin keys and bounds.
#[derive(Clone, Copy, Debug, PartialEq, Settings)]
pub struct MessageLatencySettings {
    #[setting(
        key = "latency",
        label = "Latency",
        description = "Threshold in seconds for latency indicator",
        default = 2.0,
        min = 0.0,
        max = 300.0,
        step = 0.5,
        unit = "s"
    )]
    pub latency: f64,
    #[setting(
        key = "detectDiscordKotlin",
        label = "Detect Discord Kotlin",
        description = "Detect old Discord Android clients",
        default = true
    )]
    pub detect_discord_kotlin: bool,
    #[setting(
        key = "showMillis",
        label = "Show Millis",
        description = "Show milliseconds",
        default = false
    )]
    pub show_millis: bool,
}

#[phencord_sdk::plugin(
    id = "messageLatency",
    name = "MessageLatency",
    description = "Displays an indicator for messages that took ≥n seconds to send",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, DynamicTheme],
)]
#[derive(Debug, Default)]
pub struct MessageLatency {
    enabled: bool,
}

fn json_str_id(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        if !s.is_empty() {
            return Some(s.to_owned());
        }
    } else if let Some(n) = val.as_u64() {
        return Some(n.to_string());
    }
    None
}

fn msg_author_id(msg: &Value) -> Option<String> {
    msg.get("author")
        .and_then(|a| a.get("id"))
        .and_then(json_str_id)
}

fn snowflake_timestamp_ms(id: &str) -> Option<u64> {
    let raw: u64 = id.trim().parse().ok()?;
    Some((raw >> 22) + DISCORD_EPOCH_MS)
}

fn is_msg_self(msg: &Value, cx: &mut Cx<'_, MessageLatencySettings>) -> bool {
    if msg.get("is_self").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    let author_id = msg_author_id(msg);
    if let Some(cur) = msg.get("current_user_id").and_then(json_str_id) {
        if !cur.is_empty() && author_id.as_deref() == Some(cur.as_str()) {
            return true;
        }
    }
    author_id
        .as_deref()
        .is_some_and(|id| cx.gateway().is_own_account(id).unwrap_or(false))
}

fn format_latency_duration(ms: u64, show_millis: bool) -> String {
    if show_millis {
        if ms < 1000 {
            format!("{ms}ms")
        } else {
            let secs = ms / 1000;
            let rem = ms % 1000;
            if secs >= 60 {
                format!("{}m {}s {}ms", secs / 60, secs % 60, rem)
            } else {
                format!("{secs}.{rem:03}s")
            }
        }
    } else {
        let secs = ms / 1000;
        if secs >= 3600 {
            format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
        } else if secs >= 60 {
            format!("{}m {}s", secs / 60, secs % 60)
        } else {
            format!("{secs}s")
        }
    }
}

/// Computes latency in milliseconds and whether an old Discord Android Kotlin
/// nonce was detected. Only evaluates messages with an explicit `nonce` — never
/// uses wall-clock fallbacks that corrupt historical messages.
fn compute_message_latency(msg: &Value, detect_kotlin: bool) -> Option<(u64, bool)> {
    let id = msg.get("id").and_then(json_str_id)?;
    let msg_ts_ms = snowflake_timestamp_ms(&id)?;

    // Ignore Discord call system messages (type 3).
    if msg.get("type").and_then(Value::as_u64) == Some(3) {
        return None;
    }
    // Bots rarely send a nonce, and when they do it is usually random, not a send time.
    if msg.pointer("/author/bot").and_then(Value::as_bool) == Some(true) {
        return None;
    }

    // Only compute send-to-ack delta when Discord's client-generated `nonce` is
    // present. A nonce that is not a send time within a day of the message is
    // someone's random value.
    let nonce_val = msg.get("nonce")?;
    let nonce_str = json_str_id(nonce_val)?;
    let nonce_raw = nonce_str.parse::<u64>().ok()?;
    // Old Discord Android Kotlin clients sent 13-digit raw epoch ms.
    if (1_000_000_000_000..=9_999_999_999_999).contains(&nonce_raw) {
        let delta = msg_ts_ms.checked_sub(nonce_raw).filter(|d| *d <= DAY_MS)?;
        return detect_kotlin.then_some((delta, true));
    }
    let nonce_ts_ms = snowflake_timestamp_ms(&nonce_str)?;
    let delta = msg_ts_ms
        .checked_sub(nonce_ts_ms)
        .filter(|d| *d <= DAY_MS)?;
    Some((delta, false))
}

fn build_css(settings: MessageLatencySettings) -> String {
    format!(
        ":root {{\n\
           --phencord-latency-threshold-s: {};\n\
           --phencord-latency-warn: #faa61a;\n\
           --phencord-latency-high: #f04747;\n\
         }}",
        settings.latency
    )
}

impl Plugin for MessageLatency {
    type Settings = MessageLatencySettings;

    fn manifest() -> PluginManifest {
        MessageLatency::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        let settings = *cx.settings();
        cx.ui().set_css(&build_css(settings))?;
        Ok(())
    }

    fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn on_setting_changed(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        let settings = *cx.settings();
        let _ = cx.ui().set_css(&build_css(settings));
    }

    fn on_incoming_message(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        // Own messages never get the badge: their stored text fills the edit box
        // and would be sent.
        if is_msg_self(&msg, cx) {
            return Verdict::Pass;
        }
        let settings = *cx.settings();
        let Some((delta_ms, is_kotlin)) =
            compute_message_latency(&msg, settings.detect_discord_kotlin)
        else {
            return Verdict::Pass;
        };

        let threshold_ms = (settings.latency.max(0.0) * 1000.0).round() as u64;
        if delta_ms < threshold_ms && !is_kotlin {
            return Verdict::Pass;
        }

        let badge = if is_kotlin && delta_ms < threshold_ms {
            "[Android Kotlin]".to_owned()
        } else if is_kotlin {
            format!(
                "[⏱ {} • Android Kotlin]",
                format_latency_duration(delta_ms, settings.show_millis)
            )
        } else {
            format!(
                "[⏱ {}]",
                format_latency_duration(delta_ms, settings.show_millis)
            )
        };

        let Some(obj) = msg.as_object_mut() else {
            return Verdict::Pass;
        };
        let cur_content = obj
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if cur_content.contains(&badge) {
            return Verdict::Pass;
        }
        let next_content = if cur_content.is_empty() {
            badge
        } else {
            format!("{cur_content} {badge}")
        };
        obj.insert("content".to_owned(), Value::String(next_content));
        serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
    }
}

#[cfg(test)]
mod tests;
