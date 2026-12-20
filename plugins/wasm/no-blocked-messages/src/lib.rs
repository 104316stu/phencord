//! WASM `@0.2.0` port of `NoBlockedMessages` (`noBlockedMessages`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;
mod state;

use decode::{IncomingMessageRef, MessageAuthorBatch};
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    RestInterceptClass, RestInterceptEvent, SettingValue, Settings, UiLeafTarget, UiNodeSnapshot,
    UiOp, UiTarget, Verdict,
};
pub use state::{
    build_css, MAX_REST_BODY_BYTES, MAX_REST_MESSAGES_PER_BATCH, MAX_TRACKED_MESSAGES,
    MAX_TRACKED_USERS,
};
use state::{
    is_valid_preloaded_proto_update, node_message_id, parse_u64_id, BlockedState,
    ProtoUpdatePayload, ReadyPayload, RelationshipPayload,
};

const TARGET_MESSAGE_ROW: u16 = 0;
const TARGET_CHAT_ROW: u16 = 1;
/// Matches `POLICY_NO_BLOCKED_MESSAGES` in `phencord-host::plugin_bus::wave3_policy`.
const POLICY_NO_BLOCKED_MESSAGES: u32 = 1 << 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct NoBlockedMessagesSettings {
    #[setting(
        key = "ignoreMessages",
        label = "Ignore Messages",
        description = "Completely ignores incoming messages from blocked and ignored (if enabled) users",
        default = false,
        requires_restart = true
    )]
    pub ignore_messages: bool,
    #[setting(
        key = "applyToIgnoredUsers",
        label = "Apply To Ignored Users",
        description = "Additionally apply to 'ignored' users",
        default = true
    )]
    pub apply_to_ignored_users: bool,
}

/// Targets verified `2.0.101686` message row anchors.
pub fn no_blocked_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "message-row-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("chat-row-".to_owned())),
    ]
}

#[phencord_sdk::plugin_v2(
    id = "noBlockedMessages",
    name = "NoBlockedMessages",
    description = "Hides all blocked/ignored messages from chat completely",
    authors = ["aerosstube"],
    tags = ["Accessibility", "Chat"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, DynamicTheme],
    needs_v2 = [UiTapLayout, DiscordRestIntercept, ClientPolicy],
    gateway_events = [
        "READY",
        "RELATIONSHIP_ADD",
        "RELATIONSHIP_UPDATE",
        "RELATIONSHIP_REMOVE",
        "USER_SETTINGS_PROTO_UPDATE",
    ],
    hooks = [GatewayEvent, IncomingMessage, UiLayout, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct NoBlockedMessages {
    enabled: bool,
    state: BlockedState,
}

impl NoBlockedMessages {
    pub fn is_blocked(&self, user_id: u64) -> bool {
        self.state.is_blocked(user_id)
    }

    pub fn is_ignored(&self, user_id: u64) -> bool {
        self.state.is_ignored(user_id)
    }

    pub fn blocked_count(&self) -> usize {
        self.state.blocked_len()
    }

    pub fn ignored_count(&self) -> usize {
        self.state.ignored_len()
    }

    pub fn tracked_message_count(&self) -> usize {
        self.state.msg_author_len()
    }

    pub fn apply_enable(
        &mut self,
        cx: &mut CxV2<'_, NoBlockedMessagesSettings>,
    ) -> Result<(), PluginError> {
        self.enabled = true;
        let css = build_css(cx.settings().apply_to_ignored_users);
        cx.ui().set_css(&css)?;
        cx.ui_tap().set_ui_targets(&no_blocked_targets())?;
        cx.rest()
            .subscribe_rest_responses(&[RestInterceptClass::ChannelMessages])?;
        cx.policy()
            .set_client_ui_policy(POLICY_NO_BLOCKED_MESSAGES, None, None)?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoBlockedMessagesSettings>) {
        self.enabled = false;
        self.state.clear();
        let _ = cx.policy().set_client_ui_policy(0, None, None);
        let _ = cx.rest().subscribe_rest_responses(&[]);
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().clear_css();
    }
}

impl Plugin for NoBlockedMessages {
    type Settings = NoBlockedMessagesSettings;

    fn manifest() -> PluginManifest {
        NoBlockedMessages::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for NoBlockedMessages {
    fn manifest_v2() -> PluginManifestV2 {
        NoBlockedMessages::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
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
        if key == "applyToIgnoredUsers" {
            let css = build_css(cx.settings().apply_to_ignored_users);
            let _ = cx.ui().set_css(&css);
            let _ = cx.ui().request_refresh();
        }
    }

    fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        let changed = match event.name.as_str() {
            "READY" => serde_json::from_str::<ReadyPayload>(&event.payload_json)
                .ok()
                .is_some_and(|p| self.state.ingest_ready(&p)),
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                serde_json::from_str::<RelationshipPayload>(&event.payload_json)
                    .ok()
                    .is_some_and(|r| self.state.ingest_relationship(&r))
            }
            "RELATIONSHIP_REMOVE" => {
                serde_json::from_str::<RelationshipPayload>(&event.payload_json)
                    .ok()
                    .is_some_and(|r| self.state.remove_relationship(&r))
            }
            "USER_SETTINGS_PROTO_UPDATE" => {
                serde_json::from_str::<ProtoUpdatePayload>(&event.payload_json)
                    .ok()
                    .is_some_and(|p| is_valid_preloaded_proto_update(&p))
            }
            _ => false,
        };
        if changed {
            let _ = cx.ui().request_refresh();
        }
    }

    fn on_rest_intercept(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if !self.enabled
            || ev.class != RestInterceptClass::ChannelMessages
            || !(200..300).contains(&ev.status_code)
            || ev.body_json.len() > MAX_REST_BODY_BYTES
        {
            return Verdict::Pass;
        }
        let Ok(batch) = serde_json::from_str::<MessageAuthorBatch>(&ev.body_json) else {
            return Verdict::Pass;
        };
        let mut changed = false;
        for (msg_id, author_id) in batch.0 {
            changed |= self.state.record_message_author(msg_id, author_id);
        }
        if changed {
            let _ = cx.ui().request_refresh();
        }
        Verdict::Pass
    }

    fn on_incoming_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let Ok(msg) = serde_json::from_str::<IncomingMessageRef>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(author_id) = parse_u64_id(msg.author.as_ref().and_then(|a| a.id.as_deref()))
        else {
            return Verdict::Pass;
        };
        if let Some(msg_id) = parse_u64_id(msg.id.as_deref()) {
            self.state.record_message_author(msg_id, author_id);
        }
        let apply_ignored = cx.settings().apply_to_ignored_users;
        // Ready for host-side incoming `Verdict::Block` enforcement (currently fails open).
        if cx.settings().ignore_messages && self.state.should_hide_author(author_id, apply_ignored)
        {
            Verdict::Block
        } else {
            Verdict::Pass
        }
    }

    fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled {
            return Vec::new();
        }
        let apply_ignored = cx.settings().apply_to_ignored_users;
        match node.matched_target_idx {
            TARGET_MESSAGE_ROW | TARGET_CHAT_ROW => {
                let Some(msg_id) = node_message_id(node) else {
                    return Vec::new();
                };
                if self.state.should_hide_message(msg_id, apply_ignored) {
                    vec![UiOp::Hide]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests;
