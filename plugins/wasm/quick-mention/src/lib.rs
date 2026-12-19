//! WASM `@0.2.0` port of `QuickMention` (`quickMention`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::VecDeque;

use phencord_sdk::{
    Cx, CxV2, NoSettings, ParentTarget, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, UiActionEvent, UiAncestorInfo, UiElement, UiIconButtonSpec, UiInsert, UiLeafElement,
    UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget, Verdict,
};
use serde::Deserialize;

pub const MAX_QUICK_MENTION_CACHE: usize = 256;
pub const QUICK_MENTION_ACTION_ID: &str = "quick_mention";

const MESSAGE_PREFIXES: &[&str] = &[
    "message-row-",
    "message-header-",
    "message-author-",
    "message-content-",
    "chat-row-",
];

/// `2.0.101686`-compatible hover bar selector.
pub fn quick_mention_targets() -> Vec<UiTarget> {
    vec![UiTarget::ParentOf(ParentTarget {
        child: UiLeafTarget::IdOrAutomation("bar-text-{}-{}".to_owned()),
        depth: 1,
    })]
}

fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
    let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
    if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    head.parse::<u64>().ok().filter(|&n| n != 0)
}

pub fn ancestor_message_id(ancestors: &[UiAncestorInfo]) -> Option<u64> {
    for anc in ancestors {
        for field in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
            .into_iter()
            .flatten()
        {
            for prefix in MESSAGE_PREFIXES {
                if let Some(id) = parse_prefixed_u64(field, prefix) {
                    return Some(id);
                }
            }
        }
        if anc.id_name.as_deref() == Some("msg") {
            if let Some(id) = anc.id_number.filter(|&n| n != 0) {
                return Some(id);
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CachedMessageAuthor {
    message_id: u64,
    channel_id: u64,
    author_id: u64,
}

#[derive(Default, Deserialize)]
struct AuthorField {
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    id: Option<String>,
}

#[derive(Default, Deserialize)]
struct IncomingMessagePayload {
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    id: Option<String>,
    #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
    channel_id: Option<String>,
    #[serde(default)]
    author: Option<AuthorField>,
}

fn is_valid_snowflake(id: &str) -> bool {
    (17..=22).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok_and(|n| n > 0)
}

fn parse_snowflake(opt: Option<&str>) -> Option<u64> {
    let s = opt?;
    if !is_valid_snowflake(s) {
        return None;
    }
    s.parse::<u64>().ok().filter(|&n| n > 0)
}

pub fn quick_mention_button_element(msg_id: u64) -> UiElement {
    UiElement::Leaf(UiLeafElement::IconButton(UiIconButtonSpec {
        action_id: QUICK_MENTION_ACTION_ID.to_owned(),
        icon_name: "At".to_owned(),
        tooltip: Some("Mention".to_owned()),
        target_id: Some(msg_id.to_string()),
        payload_json: None,
        color: None,
        active: false,
    }))
}

#[phencord_sdk::plugin_v2(
    id = "quickMention",
    name = "QuickMention",
    description = "Adds a quick mention button to the message actions bar",
    authors = ["aerosstube"],
    tags = ["Chat", "Shortcuts"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, UiSurface],
    needs_v2 = [UiTapLayout, ComposerWrite],
    hooks = [IncomingMessage, UiLayout, UiAction],
)]
#[derive(Debug, Default)]
pub struct QuickMention {
    enabled: bool,
    cache: VecDeque<CachedMessageAuthor>,
}

impl QuickMention {
    pub fn lookup_message_author(&self, message_id: u64) -> Option<(u64, u64)> {
        if message_id == 0 {
            return None;
        }
        self.cache
            .iter()
            .rev()
            .find(|e| e.message_id == message_id)
            .map(|e| (e.channel_id, e.author_id))
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui_tap().set_ui_targets(&quick_mention_targets())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        self.enabled = false;
        self.cache.clear();
        let _ = cx.ui_tap().set_ui_targets(&[]);
    }

    fn cache_author(&mut self, message_id: u64, channel_id: u64, author_id: u64) {
        if let Some(pos) = self.cache.iter().position(|e| e.message_id == message_id) {
            self.cache.remove(pos);
        }
        while self.cache.len() >= MAX_QUICK_MENTION_CACHE {
            self.cache.pop_front();
        }
        self.cache.push_back(CachedMessageAuthor {
            message_id,
            channel_id,
            author_id,
        });
    }

    pub fn handle_ui_action(&mut self, cx: &mut CxV2<'_, NoSettings>, action: &UiActionEvent) {
        if !self.enabled || action.action_id != QUICK_MENTION_ACTION_ID {
            return;
        }
        let Some(msg_id) = parse_snowflake(action.target_id.as_deref()) else {
            return;
        };
        if let Some((channel_id, author_id)) = self.lookup_message_author(msg_id) {
            let channel_str = channel_id.to_string();
            let author_str = author_id.to_string();
            if is_valid_snowflake(&channel_str) && is_valid_snowflake(&author_str) {
                let _ = cx.composer().composer_mention(&channel_str, &author_str);
            }
        }
    }
}

impl Plugin for QuickMention {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        QuickMention::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_incoming_message(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if self.enabled {
            if let Ok(msg) = serde_json::from_str::<IncomingMessagePayload>(payload_json) {
                if let (Some(mid), Some(cid), Some(aid)) = (
                    parse_snowflake(msg.id.as_deref()),
                    parse_snowflake(msg.channel_id.as_deref()),
                    parse_snowflake(msg.author.as_ref().and_then(|a| a.id.as_deref())),
                ) {
                    self.cache_author(mid, cid, aid);
                }
            }
        }
        Verdict::Pass
    }
}

impl PluginV2 for QuickMention {
    fn manifest_v2() -> PluginManifestV2 {
        QuickMention::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
        self.handle_ui_action(cx, action);
    }

    fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || node.matched_target_idx != 0 {
            return Vec::new();
        }
        let Some(msg_id) = ancestor_message_id(&node.ancestors) else {
            return Vec::new();
        };
        if self.lookup_message_author(msg_id).is_none() {
            return Vec::new();
        }
        vec![UiOp::InsertElement(UiInsert {
            index: node.child_count.saturating_sub(1),
            element: quick_mention_button_element(msg_id),
        })]
    }
}

#[cfg(test)]
mod tests;
