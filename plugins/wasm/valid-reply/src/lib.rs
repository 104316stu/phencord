//! WASM `@0.2.0` port of `ValidReply` (`validReply`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;

pub use cache::{
    is_valid_snowflake, parse_bounded_messages, parse_reply_bar_message_id, BrokenRef,
    CachedMessage, ReplyCache, ERROR_TTL_MS, MAX_CACHED_MESSAGES, MAX_IN_FLIGHT,
    MAX_INTERCEPT_MESSAGES, MAX_MISSING_REFS, MAX_NEGATIVE_ENTRIES, NEGATIVE_TTL_MS,
    RATE_LIMIT_BACKOFF_MS,
};
use cache::{PendingFetch, WireMessage, WireMessageDelete, WireRefMessage};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, GetMessageRoute, HostError, NoSettings, Plugin, PluginError,
    PluginManifest, PluginManifestV2, PluginV2, RestInterceptClass, RestInterceptEvent,
    RestResponse, RestRoute, UiColor, UiElement, UiLeafElement, UiLeafTarget, UiNodeSnapshot,
    UiOp, UiTarget, UiTextSpec, Verdict,
};

/// Targets `reply-bar-*` elements via `element_id` or `automation_id`.
pub fn valid_reply_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
        "reply-bar-".to_owned(),
    ))]
}

fn build_reply_badge(msg: &CachedMessage) -> UiElement {
    UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
        text: format!("@{}: {}", msg.author_name, msg.snippet),
        color: Some(UiColor::SemanticToken("muted".to_owned())),
        font_size_px: Some(12.0),
        bold: false,
        tooltip: Some(format!("Loaded reply from {}", msg.author_name)),
    }))
}

#[phencord_sdk::plugin_v2(
    id = "validReply",
    name = "ValidReply",
    description = "Fixes \"Message could not be loaded\" upon hovering over the reply",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, UiSurface],
    needs_v2 = [UiTapLayout, DiscordRestRead, DiscordRestIntercept],
    gateway_events = ["MESSAGE_CREATE", "MESSAGE_UPDATE", "MESSAGE_DELETE"],
    hooks = [GatewayEvent, UiLayout, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ValidReply {
    enabled: bool,
    cache: ReplyCache,
}

impl ValidReply {
    pub fn cache(&self) -> &ReplyCache {
        &self.cache
    }

    fn maybe_fetch_target(
        &mut self,
        cx: &mut CxV2<'_, NoSettings>,
        channel_id: &str,
        target_msg_id: &str,
        now_ms: u64,
    ) {
        if !is_valid_snowflake(channel_id) || !is_valid_snowflake(target_msg_id) {
            return;
        }
        let key = (channel_id.to_owned(), target_msg_id.to_owned());
        if !self.cache.can_fetch(&key, now_ms) {
            return;
        }
        self.cache.in_flight.insert(key.clone());
        let generation = self.cache.generation;
        let route = RestRoute::GetMessage(GetMessageRoute {
            channel_id: channel_id.to_owned(),
            message_id: target_msg_id.to_owned(),
        });
        match cx.rest().rest_send(&route) {
            Ok(req_id) => {
                self.cache.pending.insert(
                    req_id,
                    PendingFetch {
                        channel_id: key.0,
                        message_id: key.1,
                        generation,
                    },
                );
            }
            Err(HostError::LimitExceeded) => {
                self.cache.in_flight.remove(&key);
                self.cache.backoff_until_ms =
                    Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
            }
            Err(_) => {
                self.cache.in_flight.remove(&key);
                self.cache.record_negative(key, now_ms, ERROR_TTL_MS);
            }
        }
    }
}

impl Plugin for ValidReply {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ValidReply::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ValidReply {
    fn manifest_v2() -> PluginManifestV2 {
        ValidReply::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.cache.clear();
        cx.ui_tap().set_ui_targets(&valid_reply_targets())?;
        cx.rest()
            .subscribe_rest_responses(&[RestInterceptClass::ChannelMessages])?;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.cache.clear();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.rest().subscribe_rest_responses(&[]);
    }

    fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        // Check event.name strictly BEFORE deserializing.
        match event.name.as_str() {
            "MESSAGE_CREATE" | "MESSAGE_UPDATE" => {
                if let Ok(msg) = serde_json::from_str::<WireMessage>(&event.payload_json) {
                    self.cache.ingest_message(&msg, None);
                }
            }
            "MESSAGE_DELETE" => {
                if let Ok(del) = serde_json::from_str::<WireMessageDelete>(&event.payload_json) {
                    if let Some(id) = del.id.as_deref() {
                        self.cache.remove_message(id);
                    }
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
        let fallback_ch = ev.channel_id.as_deref();
        for msg in parse_bounded_messages(&ev.body_json) {
            self.cache.ingest_message(&msg, fallback_ch);
        }
        Verdict::Pass
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || node.matched_target_idx != 0 {
            return Vec::new();
        }
        let Some(reply_msg_id) = parse_reply_bar_message_id(node) else {
            return Vec::new();
        };
        let Some(broken) = self.cache.missing_refs.get(&reply_msg_id).cloned() else {
            return Vec::new();
        };
        if let Some(cached) = self.cache.messages.get(&broken.target_message_id) {
            return vec![UiOp::PushElement(build_reply_badge(cached))];
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        self.maybe_fetch_target(cx, &broken.channel_id, &broken.target_message_id, now_ms);
        Vec::new()
    }

    fn on_rest_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req_id: u64,
        res: Result<&RestResponse, HostError>,
    ) {
        let Some(pending) = self.cache.pending.remove(&req_id) else {
            return;
        };
        let key = (pending.channel_id.clone(), pending.message_id.clone());
        self.cache.in_flight.remove(&key);
        if self.cache.generation != pending.generation || !self.enabled {
            return;
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        match res {
            Ok(resp) if (200..300).contains(&resp.status_code) => {
                if let Ok(msg) = serde_json::from_str::<WireRefMessage>(&resp.body_json) {
                    if msg.id.as_deref().is_some_and(is_valid_snowflake) {
                        self.cache
                            .ingest_ref_message(&msg, Some(&pending.channel_id));
                        let _ = cx.ui().request_refresh();
                        return;
                    }
                }
                self.cache.record_negative(key, now_ms, ERROR_TTL_MS);
            }
            Ok(resp) if resp.status_code == 429 => {
                self.cache.backoff_until_ms =
                    Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
            }
            Ok(resp) if matches!(resp.status_code, 403 | 404) => {
                self.cache.record_negative(key, now_ms, NEGATIVE_TTL_MS);
            }
            Err(HostError::LimitExceeded) => {
                self.cache.backoff_until_ms =
                    Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
            }
            _ => {
                self.cache.record_negative(key, now_ms, ERROR_TTL_MS);
            }
        }
    }
}

#[cfg(test)]
mod tests;
