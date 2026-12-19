//! WASM port of `iLoveSpam` (`iLoveSpam`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{Cx, NoSettings, Plugin, PluginError, PluginManifest, Verdict};
use serde_json::{Map, Value};

const USER_FLAG_SPAMMER: u64 = 1 << 20;
const MAX_REFERENCED_DEPTH: usize = 16;

const SPAM_CSS: &str = "\
[class*=\"spamMessage\"], [data-spam=\"true\"] { display: flex !important; opacity: 1 !important; }\n\
[class*=\"spamCollapsed\"] { display: none !important; }";

#[phencord_sdk::plugin(
    id = "iLoveSpam",
    name = "iLoveSpam",
    description = "Do not hide messages from 'likely spammers'",
    authors = ["aerosstube"],
    tags = ["Utility", "Chat"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, DynamicTheme],
)]
#[derive(Debug, Default)]
pub struct ILoveSpam {
    enabled: bool,
}

fn clear_u64_flag_field(obj: &mut Map<String, Value>, key: &str, mask: u64) -> bool {
    let Some(cur) = obj.get(key).and_then(Value::as_u64) else {
        return false;
    };
    if (cur & mask) == 0 {
        return false;
    }
    obj.insert(key.to_owned(), Value::from(cur & !mask));
    true
}

fn strip_spam_flags_recursive(msg: &mut Value, depth: usize) -> bool {
    if depth >= MAX_REFERENCED_DEPTH {
        return false;
    }
    let Some(obj) = msg.as_object_mut() else {
        return false;
    };
    let mut modified = false;

    for bool_key in ["spam", "is_spam"] {
        if obj.get(bool_key).and_then(Value::as_bool) == Some(true) {
            obj.insert(bool_key.to_owned(), Value::Bool(false));
            modified = true;
        }
    }
    // Discord refreshes its app-wide user map from the author and from every
    // `mentions[]` entry, and the collapse check reads that map.
    for (key, value) in obj.iter_mut() {
        let users: Vec<&mut Value> = match key.as_str() {
            "author" => vec![value],
            "mentions" => value
                .as_array_mut()
                .map(|a| a.iter_mut().collect())
                .unwrap_or_default(),
            _ => continue,
        };
        for user in users.into_iter().filter_map(Value::as_object_mut) {
            if clear_u64_flag_field(user, "public_flags", USER_FLAG_SPAMMER) {
                modified = true;
            }
            if clear_u64_flag_field(user, "flags", USER_FLAG_SPAMMER) {
                modified = true;
            }
        }
    }
    if let Some(referenced) = obj.get_mut("referenced_message") {
        if strip_spam_flags_recursive(referenced, depth + 1) {
            modified = true;
        }
    }
    modified
}

impl Plugin for ILoveSpam {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ILoveSpam::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui().set_css(SPAM_CSS)?;
        Ok(())
    }

    fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn on_incoming_message(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        if !strip_spam_flags_recursive(&mut msg, 0) {
            return Verdict::Pass;
        }
        serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
    }
}

#[cfg(test)]
mod tests;
