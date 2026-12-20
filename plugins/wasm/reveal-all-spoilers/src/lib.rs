//! `revealAllSpoilers` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::{HashSet, VecDeque};

use phencord_sdk::{
    Cx, CxV2, DispatchPhase, MouseButton, NoSettings, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2, UiLeafTarget, UiMouseBinding, UiMouseEvent, UiMouseVerdict,
    UiNodeSnapshot, UiOp, UiTarget,
};

/// `POLICY_REVEAL_ALL_SPOILERS` bit matching `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_REVEAL_ALL_SPOILERS: u32 = 1 << 4;

pub const ANCHOR_TILE_SPOILER_COVER: &str = "tile-spoiler-cover";
pub const ANCHOR_FILE_SPOILER_PREFIX: &str = "file-spoiler-";
pub const ANCHOR_AUDIO_SPOILER_PREFIX: &str = "audio-spoiler-";
pub const ACTION_REVEAL_SPOILERS: &str = "reveal-all-spoilers";

const MAX_REVEALED_TARGETS: usize = 512;

fn spoiler_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            ANCHOR_TILE_SPOILER_COVER.to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            ANCHOR_FILE_SPOILER_PREFIX.to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            ANCHOR_AUDIO_SPOILER_PREFIX.to_owned(),
        )),
    ]
}

fn is_spoiler_anchor(name: &str) -> bool {
    name.starts_with(ANCHOR_TILE_SPOILER_COVER)
        || name.starts_with(ANCHOR_FILE_SPOILER_PREFIX)
        || name.starts_with(ANCHOR_AUDIO_SPOILER_PREFIX)
}

fn is_spoiler_node(node: &UiNodeSnapshot) -> bool {
    node.id_name.as_deref().is_some_and(is_spoiler_anchor)
        || node.automation_id.as_deref().is_some_and(is_spoiler_anchor)
}

fn node_target_key(node: &UiNodeSnapshot) -> Option<String> {
    node.ancestors
        .iter()
        .find_map(|a| {
            a.id_name
                .as_deref()
                .or(a.automation_id.as_deref())
                .filter(|s| s.starts_with("message-row-") || s.starts_with("chat-row-"))
        })
        .or(node.nearest_id.as_deref())
        .or(node.id_name.as_deref())
        .or(node.automation_id.as_deref())
        .map(str::to_owned)
}

/// Scope triggered by a modified click on a spoiler cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealScope {
    None,
    Message,
    Chat,
}

/// Classifies click modifiers: `Ctrl+Shift` / `Meta+Shift` reveals chat,
/// single `Ctrl` / `Shift` / `Meta` reveals message spoilers.
pub fn classify_click_scope(ev: &UiMouseEvent) -> RevealScope {
    let primary = ev.ctrl || ev.meta;
    if primary && ev.shift {
        RevealScope::Chat
    } else if primary || ev.shift {
        RevealScope::Message
    } else {
        RevealScope::None
    }
}

fn build_reveal_css(chat_revealed: bool, revealed_count: usize) -> String {
    let scope = if chat_revealed {
        "chat"
    } else if revealed_count > 0 {
        "message"
    } else {
        "policy"
    };
    format!(
        "/* Phencord: RevealAllSpoilers */\n\
         :root {{\n\
           --phencord-spoiler-reveal-scope: {scope};\n\
           --phencord-spoiler-revealed-count: {revealed_count};\n\
         }}\n"
    )
}

/// Unlocks Discord Phoenix's user-spoiler predicates (`spoiler_kind == 4`,
/// leaving NSFW/content warnings `0..=3` intact) and listens for modified
/// clicks on spoiler cover anchors.
#[phencord_sdk::plugin_v2(
    id = "revealAllSpoilers",
    name = "RevealAllSpoilers",
    description = "Reveal all spoilers in a message by Ctrl-clicking a spoiler, or in the chat with Ctrl+Shift-click",
    authors = ["aerosstube"],
    tags = ["Accessibility", "Chat", "Shortcuts", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme],
    needs_v2 = [ClientPolicy, UiTapLayout, UiTapMouse],
    hooks = [UiLayout, UiMouse],
)]
#[derive(Debug, Default)]
pub struct RevealAllSpoilersPlugin {
    active: bool,
    chat_revealed: bool,
    revealed_targets: HashSet<String>,
    revealed_order: VecDeque<String>,
}

impl RevealAllSpoilersPlugin {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_chat_revealed(&self) -> bool {
        self.chat_revealed
    }

    pub fn revealed_count(&self) -> usize {
        self.revealed_targets.len()
    }

    fn record_target(&mut self, key: &str) {
        if self.revealed_targets.contains(key) {
            return;
        }
        while self.revealed_order.len() >= MAX_REVEALED_TARGETS {
            if let Some(old) = self.revealed_order.pop_front() {
                self.revealed_targets.remove(&old);
            }
        }
        let owned = key.to_owned();
        self.revealed_order.push_back(owned.clone());
        self.revealed_targets.insert(owned);
    }
}

impl Plugin for RevealAllSpoilersPlugin {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        RevealAllSpoilersPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for RevealAllSpoilersPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        RevealAllSpoilersPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.policy()
            .set_client_ui_policy(POLICY_REVEAL_ALL_SPOILERS, None, None)?;
        if let Err(err) = cx.ui_tap().set_ui_targets(&spoiler_targets()) {
            let _ = cx.policy().set_client_ui_policy(0, None, None);
            return Err(err.into());
        }
        self.chat_revealed = false;
        self.revealed_targets.clear();
        self.revealed_order.clear();
        if let Err(err) = cx.ui().set_css(&build_reveal_css(false, 0)) {
            let _ = cx.ui_tap().set_ui_targets(&[]);
            let _ = cx.policy().set_client_ui_policy(0, None, None);
            return Err(err.into());
        }
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        self.chat_revealed = false;
        self.revealed_targets.clear();
        self.revealed_order.clear();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.policy().set_client_ui_policy(0, None, None);
        let _ = cx.ui().clear_css();
    }

    fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.active || !is_spoiler_node(node) {
            return Vec::new();
        }
        vec![UiOp::AttachClick(UiMouseBinding {
            action_id: ACTION_REVEAL_SPOILERS.to_owned(),
            button: MouseButton::Left,
            phase: DispatchPhase::Capture,
            target_id: node_target_key(node),
            payload_json: None,
        })]
    }

    fn on_ui_mouse_action(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &UiMouseEvent,
    ) -> UiMouseVerdict {
        if !self.active || ev.action_id != ACTION_REVEAL_SPOILERS {
            return UiMouseVerdict::default();
        }
        match classify_click_scope(ev) {
            RevealScope::None => UiMouseVerdict {
                stop_propagation: false,
            },
            RevealScope::Message => {
                if let Some(target) = ev.target_id.as_deref() {
                    self.record_target(target);
                }
                let _ = cx
                    .policy()
                    .set_client_ui_policy(POLICY_REVEAL_ALL_SPOILERS, None, None);
                let _ = cx
                    .ui()
                    .set_css(&build_reveal_css(self.chat_revealed, self.revealed_targets.len()));
                UiMouseVerdict {
                    stop_propagation: true,
                }
            }
            RevealScope::Chat => {
                self.chat_revealed = true;
                if let Some(target) = ev.target_id.as_deref() {
                    self.record_target(target);
                }
                let _ = cx
                    .policy()
                    .set_client_ui_policy(POLICY_REVEAL_ALL_SPOILERS, None, None);
                let _ = cx
                    .ui()
                    .set_css(&build_reveal_css(true, self.revealed_targets.len()));
                UiMouseVerdict {
                    stop_propagation: true,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
