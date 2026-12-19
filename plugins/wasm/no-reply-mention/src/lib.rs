//! WASM port of `NoReplyMention` (`noReplyMention`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod state;

use phencord_sdk::{json_id_str, Cx, Plugin, PluginError, PluginManifest, Verdict};
use serde_json::{json, Value};
pub use state::NoReplyMentionSettings;
use state::{IncomingMessagePayload, ReplyTargets};

#[phencord_sdk::plugin(
    id = "noReplyMention",
    name = "NoReplyMention",
    description = "Disables reply pings by default",
    authors = ["aerosstube"],
    tags = ["Chat", "Notifications"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, IncomingMessage],
)]
#[derive(Debug, Default)]
pub struct NoReplyMention {
    enabled: bool,
    targets: ReplyTargets,
}

impl Plugin for NoReplyMention {
    type Settings = NoReplyMentionSettings;

    fn manifest() -> PluginManifest {
        NoReplyMention::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        self.targets.clear();
    }

    fn on_incoming_message(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let Ok(msg) = serde_json::from_str::<IncomingMessagePayload>(payload_json) else {
            return Verdict::Pass;
        };
        let author_id = msg.author.and_then(|a| a.id);
        if let (Some(id), Some(author)) = (msg.id, author_id.as_ref()) {
            self.targets.remember_author(id, author.clone());
        }
        let Some(guild) = msg.guild_id else {
            return Verdict::Pass;
        };
        if let (Some(member), Some(author)) = (msg.member, author_id.as_deref()) {
            self.targets.remember_roles(&guild, author, member);
        }
        for mention in msg.mentions.into_iter().flatten() {
            if let (Some(member), Some(id)) = (mention.member, mention.id) {
                self.targets.remember_roles(&guild, &id, member);
            }
        }
        Verdict::Pass
    }

    fn on_outgoing_message(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled || !payload_json.contains("message_reference") {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(reference) = msg.get("message_reference").and_then(Value::as_object) else {
            return Verdict::Pass;
        };
        if reference.is_empty() || msg.get("allowed_mentions").is_some() {
            return Verdict::Pass;
        }
        let ref_message_id = json_id_str(reference.get("message_id"));
        let ref_guild_id = json_id_str(reference.get("guild_id"));
        let (author, roles) = match ref_message_id.as_deref() {
            Some(mid) => self.targets.lookup(mid, ref_guild_id.as_deref()),
            None => (None, &[][..]),
        };

        let settings = cx.settings();
        let user_listed = author.is_some_and(|uid| settings.user_list.contains(uid));
        let role_listed = roles.iter().any(|&rid| {
            settings
                .role_list
                .iter()
                .any(|s| s.parse::<u64>().ok() == Some(rid))
        });
        if (user_listed || role_listed) == settings.should_ping_listed {
            return Verdict::Pass;
        }
        let Some(root) = msg.as_object_mut() else {
            return Verdict::Pass;
        };
        root.insert(
            "allowed_mentions".to_owned(),
            json!({ "parse": ["users", "roles", "everyone"], "replied_user": false }),
        );
        serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
    }
}

#[cfg(test)]
mod tests;
