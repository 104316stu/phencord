//! WASM `@0.2.0` port of `ReplyTimestamp` (`replyTimestamp`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
pub mod snowflake;

use std::collections::VecDeque;

use cache::{parse_rest_messages, FormatCache, MessagePayload, ReplyTimestampCache};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, RestInterceptClass, RestInterceptEvent, UiAncestorInfo, UiBadge, UiColor, UiElement,
    UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp, UiSurfaceKind, UiTarget, UiTextSpec,
    Verdict,
};
pub use snowflake::{
    civil_from_days, decode_snowflake_ms, decode_snowflake_u64_ms, format_reply_timestamp,
    parse_snowflake_u64, DISCORD_EPOCH_MS,
};

const MAX_BADGES: usize = 128;
const DYNAMIC_CSS: &str = "\
.phencord-reply-timestamp {\n\
    opacity: 0.7;\n\
    font-size: 0.75rem;\n\
    margin-left: 6px;\n\
    font-variant-numeric: tabular-nums;\n\
}\n";

/// Targets Discord Phoenix reply-bar preview containers (`2.0.101686`).
pub fn reply_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("reply-bar-".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("reply-bar".to_owned())),
    ]
}

fn parse_prefixed_snowflake(s: &str, prefix: &str) -> Option<u64> {
    let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
    parse_snowflake_u64(head)
}

fn extract_id_from_name(name: Option<&str>, prefixes: &[&str]) -> Option<u64> {
    let raw = name?;
    prefixes
        .iter()
        .find_map(|prefix| parse_prefixed_snowflake(raw, prefix))
}

fn extract_reply_lookup(node: &UiNodeSnapshot) -> Option<ReplyLookup> {
    if let Some(id) = extract_id_from_name(node.id_name.as_deref(), &["reply-bar-"])
        .or_else(|| extract_id_from_name(node.automation_id.as_deref(), &["reply-bar-"]))
    {
        return Some(ReplyLookup::ReplyingMsg(id));
    }
    for anc in &node.ancestors {
        if let Some(lookup) = lookup_from_ancestor(anc) {
            return Some(lookup);
        }
    }
    node.id_number
        .filter(|&n| decode_snowflake_u64_ms(n).is_some())
        .map(ReplyLookup::ReplyingMsg)
}

fn lookup_from_ancestor(anc: &UiAncestorInfo) -> Option<ReplyLookup> {
    const REPLY_MSG_PREFIXES: &[&str] = &["reply-bar-", "message-row-", "message-header-", "chat-row-"];
    const DIRECT_REF_PREFIXES: &[&str] = &["reply-edited-", "reply-avatar-"];
    for cand in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(id) = extract_id_from_name(Some(cand), DIRECT_REF_PREFIXES) {
            return Some(ReplyLookup::DirectRef(id));
        }
        if let Some(id) = extract_id_from_name(Some(cand), REPLY_MSG_PREFIXES) {
            return Some(ReplyLookup::ReplyingMsg(id));
        }
    }
    if anc.id_name.as_deref() == Some("msg") {
        if let Some(id) = anc.id_number.filter(|&n| n != 0) {
            return Some(ReplyLookup::ReplyingMsg(id));
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReplyLookup {
    ReplyingMsg(u64),
    DirectRef(u64),
}

#[phencord_sdk::plugin_v2(
    id = "replyTimestamp",
    name = "ReplyTimestamp",
    description = "Shows a timestamp on replied-message previews",
    authors = ["aerosstube"],
    tags = ["Chat", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, DynamicTheme, UiSurface],
    needs_v2 = [UiTapLayout, DiscordRestIntercept, LocalTimezone],
    gateway_events = ["MESSAGE_CREATE", "MESSAGE_UPDATE", "MESSAGE_DELETE"],
    hooks = [GatewayEvent, UiLayout, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ReplyTimestamp {
    enabled: bool,
    cache: ReplyTimestampCache,
    format_cache: FormatCache,
    badge_ids: VecDeque<String>,
}

impl ReplyTimestamp {
    pub fn reply_ref_count(&self) -> usize {
        self.cache.reply_ref_count()
    }

    pub fn timestamp_count(&self) -> usize {
        self.cache.timestamp_count()
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui().set_css(DYNAMIC_CSS)?;
        cx.rest()
            .subscribe_rest_responses(&[RestInterceptClass::ChannelMessages])?;
        cx.ui_tap().set_ui_targets(&reply_targets())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        self.enabled = false;
        self.cache.clear();
        self.format_cache.clear();
        while let Some(badge_id) = self.badge_ids.pop_front() {
            let _ = cx.ui().remove_badge(&badge_id);
        }
        let _ = cx.rest().subscribe_rest_responses(&[]);
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().clear_css();
    }

    fn format_for_cx(&mut self, cx: &mut CxV2<'_, NoSettings>, target_ms: u64) -> (String, String) {
        let Ok(now_ms) = cx.time().unix_ms() else {
            return format_reply_timestamp(target_ms, target_ms, |unix_secs| {
                cx.system().local_utc_offset_at(unix_secs).ok().flatten()
            });
        };
        let target_secs = target_ms / 1_000;
        let now_secs = (now_ms / 1_000).min(i64::MAX as u64) as i64;
        let now_minute = now_ms / 60_000;
        if let Some(hit) = self.format_cache.get(target_secs, now_minute) {
            return hit;
        }
        let cached_now = self.format_cache.cached_now_offset(now_minute);
        let mut fetched_now: Option<Option<i32>> = None;
        let (short, tooltip) = format_reply_timestamp(target_ms, now_ms, |unix_secs| {
            if unix_secs == now_secs {
                if let Some(off) = cached_now {
                    return off;
                }
                let off = cx.system().local_utc_offset_at(unix_secs).ok().flatten();
                fetched_now = Some(off);
                return off;
            }
            cx.system().local_utc_offset_at(unix_secs).ok().flatten()
        });
        if let Some(off) = fetched_now {
            self.format_cache.set_now_offset(now_minute, off);
        }
        self.format_cache
            .insert(target_secs, now_minute, short.clone(), tooltip.clone());
        (short, tooltip)
    }

    fn push_badge(&mut self, cx: &mut CxV2<'_, NoSettings>, msg_id: u64, ref_ts_ms: u64) {
        let badge_id = format!("rt-{msg_id}");
        if !self.badge_ids.iter().any(|existing| existing == &badge_id) {
            while self.badge_ids.len() >= MAX_BADGES {
                let Some(old) = self.badge_ids.pop_front() else {
                    break;
                };
                let _ = cx.ui().remove_badge(&old);
            }
            self.badge_ids.push_back(badge_id.clone());
        }
        let (short, tooltip) = self.format_for_cx(cx, ref_ts_ms);
        let _ = cx.ui().upsert_badge(&UiBadge {
            id: badge_id,
            target_id: msg_id.to_string(),
            surface: UiSurfaceKind::MessageHeader,
            text: short,
            tooltip: Some(tooltip),
            color_hex: None,
        });
    }

    fn remove_badge_for(&mut self, cx: &mut CxV2<'_, NoSettings>, msg_id: u64) {
        let badge_id = format!("rt-{msg_id}");
        if let Some(pos) = self.badge_ids.iter().position(|id| id == &badge_id) {
            self.badge_ids.remove(pos);
            let _ = cx.ui().remove_badge(&badge_id);
        }
    }
}

impl Plugin for ReplyTimestamp {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ReplyTimestamp::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ReplyTimestamp {
    fn manifest_v2() -> PluginManifestV2 {
        ReplyTimestamp::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "MESSAGE_CREATE" | "MESSAGE_UPDATE" => {
                let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) else {
                    return;
                };
                if let Some((msg_id, _ref_id, ref_ts_ms)) = self.cache.ingest_message(&msg) {
                    self.push_badge(cx, msg_id, ref_ts_ms);
                }
            }
            "MESSAGE_DELETE" => {
                let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) else {
                    return;
                };
                if let Some(msg_id) = msg.id.as_deref().and_then(parse_snowflake_u64) {
                    self.cache.remove_message(msg_id);
                    self.remove_badge_for(cx, msg_id);
                }
            }
            _ => {}
        }
    }

    fn on_rest_intercept(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if !self.enabled
            || ev.class != RestInterceptClass::ChannelMessages
            || !(200..300).contains(&ev.status_code)
        {
            return Verdict::Pass;
        }
        for msg in parse_rest_messages(&ev.body_json) {
            let _ = self.cache.ingest_message(&msg);
        }
        Verdict::Pass
    }

    fn on_ui(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        node: &UiNodeSnapshot,
    ) -> Vec<UiOp> {
        if !self.enabled {
            return Vec::new();
        }
        let Some(lookup) = extract_reply_lookup(node) else {
            return Vec::new();
        };
        let target_ms = match lookup {
            ReplyLookup::ReplyingMsg(msg_id) => {
                self.cache.resolve_reply_timestamp(msg_id).map(|(_, ts)| ts)
            }
            ReplyLookup::DirectRef(ref_id) => self.cache.resolve_direct_timestamp(ref_id),
        };
        let Some(target_ms) = target_ms else {
            return Vec::new();
        };
        let (short, tooltip) = self.format_for_cx(cx, target_ms);
        vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
            UiTextSpec {
                text: format!(" {short}"),
                color: Some(UiColor::SemanticToken("muted".to_owned())),
                font_size_px: Some(11.0),
                bold: false,
                tooltip: Some(tooltip),
            },
        )))]
    }
}

#[cfg(test)]
mod tests;
