//! `noUnblockToJump` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

#[cfg(test)]
mod tests;

use phencord_sdk::{
    ClientUiPolicyPatch, Cx, CxV2, NoSettings, Plugin, PluginError, PluginManifest,
    PluginManifestV2, PluginV2,
};
use serde_json::{Map, Value};

fn is_snowflake(s: &str) -> bool {
    (17..=22).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn json_str_id(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Builds a validated Discord message jump URL from a `message_reference` object.
pub fn build_direct_jump_url(mref: &Map<String, Value>) -> Option<String> {
    let cid = mref.get("channel_id").and_then(json_str_id)?;
    let mid = mref.get("message_id").and_then(json_str_id)?;
    if !is_snowflake(&cid) || !is_snowflake(&mid) {
        return None;
    }
    let gid = match mref.get("guild_id").and_then(json_str_id) {
        Some(g) => {
            if g != "@me" && !is_snowflake(&g) {
                return None;
            }
            g
        }
        None => "@me".to_owned(),
    };
    Some(format!("https://discord.com/channels/{gid}/{cid}/{mid}"))
}

/// Allows jumping to messages of blocked/ignored users and likely spammers without unblocking them.
#[phencord_sdk::plugin_v2(
    id = "noUnblockToJump",
    name = "NoUnblockToJump",
    description = "Allows you to jump to messages of blocked or ignored users and likely spammers without unblocking them",
    authors = ["aerosstube"],
    tags = ["Utility"],
    needs_v2 = [ClientUiPolicy],
)]
#[derive(Default)]
pub struct NoUnblockToJumpPlugin {
    active: bool,
}

impl NoUnblockToJumpPlugin {
    /// Returns whether this plugin instance is currently active.
    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl Plugin for NoUnblockToJumpPlugin {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        NoUnblockToJumpPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for NoUnblockToJumpPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        NoUnblockToJumpPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.system()
            .set_client_ui_policy(&ClientUiPolicyPatch::NoUnblockToJump(true))?;
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::NoUnblockToJump(false));
    }
}
