//! WASM port of `MessageLinkEmbeds` (`messageLinkEmbeds`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod state;

use std::collections::HashSet;

use cache::{
    extract_discord_message_links, parse_discord_message_url, CachedLinkTarget, LinkEmbedCache,
};
use phencord_sdk::{Cx, Plugin, PluginError, PluginManifest, SettingValue, Verdict};
use serde_json::{json, Value};
pub use state::MessageLinkEmbedsSettings;
use state::{
    build_css, format_iso8601_from_ms, json_str_id, msg_author_id, msg_author_name, parse_id_list,
    snowflake_timestamp_ms, truncate_utf8_bytes,
};

const LINK_EMBED_MAX_CONTENT_BYTES: usize = 512;
const LINK_EMBED_MAX_EMBEDS_PER_MSG: usize = 4;

#[phencord_sdk::plugin(
    id = "messageLinkEmbeds",
    name = "MessageLinkEmbeds",
    description = "Adds a preview to messages that link another message",
    authors = ["aerosstube"],
    tags = ["Chat", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    deps = ["_api/messageAccessories", "_api/messageUpdater", "_api/userSettings"],
    needs = [IncomingMessage, DynamicTheme],
)]
#[derive(Debug, Default)]
pub struct MessageLinkEmbeds {
    enabled: bool,
    cache: LinkEmbedCache,
}

impl Plugin for MessageLinkEmbeds {
    type Settings = MessageLinkEmbedsSettings;

    fn manifest() -> PluginManifest {
        MessageLinkEmbeds::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        let settings = cx.settings().clone();
        self.cache.last_clear_token = settings.clear_message_cache.trim().to_owned();
        cx.ui().set_css(&build_css(&settings))?;
        Ok(())
    }

    fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        self.cache.clear();
        self.cache.last_clear_token.clear();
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
        let settings = cx.settings().clone();
        self.cache
            .clear_if_token_changed(&settings.clear_message_cache);
        let _ = cx.ui().set_css(&build_css(&settings));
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
        let settings = cx.settings().clone();
        self.cache
            .clear_if_token_changed(&settings.clear_message_cache);

        // Index current message so future links to it render full rich previews
        // (bounded RAM).
        if let (Some(id), Some(ch_id)) = (
            msg.get("id").and_then(json_str_id),
            msg.get("channel_id").and_then(json_str_id),
        ) {
            let target = CachedLinkTarget {
                guild_id: msg.get("guild_id").and_then(json_str_id),
                author_id: msg_author_id(&msg),
                author_name: truncate_utf8_bytes(&msg_author_name(&msg), 64),
                content: truncate_utf8_bytes(
                    msg.get("content").and_then(Value::as_str).unwrap_or(""),
                    LINK_EMBED_MAX_CONTENT_BYTES,
                ),
                timestamp: msg
                    .get("timestamp")
                    .and_then(Value::as_str)
                    .map(|s| truncate_utf8_bytes(s, 64)),
            };
            self.cache.insert(ch_id, id, target);
        }

        let content = msg
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if !content.contains("/channels/") {
            return Verdict::Pass;
        }
        let links = extract_discord_message_links(&content);
        if links.is_empty() {
            return Verdict::Pass;
        }

        let list_mode = settings.list_mode.as_str();
        let id_list: HashSet<&str> = parse_id_list(&settings.id_list).into_iter().collect();
        let msg_bg = settings.message_background_color;
        let src_guild = msg.get("guild_id").and_then(json_str_id);
        let src_channel = msg.get("channel_id").and_then(json_str_id);
        let src_author = msg_author_id(&msg);

        let mut existing_urls: HashSet<String> = HashSet::new();
        let mut existing_targets: HashSet<(String, String)> = HashSet::new();
        if let Some(arr) = msg.get("embeds").and_then(Value::as_array) {
            for e in arr {
                if let Some(u) = e.get("url").and_then(Value::as_str) {
                    existing_urls.insert(u.to_owned());
                    if let Some(parsed) = parse_discord_message_url(u) {
                        existing_targets.insert((parsed.channel_id, parsed.message_id));
                    }
                }
            }
        }

        let mut new_embeds = Vec::new();
        for link in links {
            if new_embeds.len() >= LINK_EMBED_MAX_EMBEDS_PER_MSG {
                break;
            }
            if existing_urls.contains(&link.full_url)
                || existing_targets.contains(&(link.channel_id.clone(), link.message_id.clone()))
            {
                continue;
            }
            // Strictly enforce guild/DM boundary isolation: never leak private
            // DMs across guilds or allow mismatched guild_id URLs to pull
            // cached messages from another guild.
            if link.guild_id == "@me" && src_guild.is_some() {
                continue;
            }
            let Some(t) = self.cache.get(&link.channel_id, &link.message_id) else {
                continue;
            };
            match t.guild_id.as_deref() {
                Some(g) if g != link.guild_id => continue,
                Some(_) => {}
                // History pages carry no guild_id: accept only a link into the
                // same guild (or DM) the linking message is in.
                None => {
                    let here = src_guild.as_deref().unwrap_or("@me");
                    if here != link.guild_id {
                        continue;
                    }
                }
            }

            // Never trust unverified `link.guild_id` from untrusted message
            // text to pass `"whitelist"` mode! In whitelist mode, only check
            // verified source/cached IDs.
            let allowed = match list_mode {
                "whitelist" => {
                    let mut verified_ids: Vec<&str> = Vec::new();
                    if let Some(ref g) = src_guild {
                        verified_ids.push(g);
                    }
                    if let Some(ref c) = src_channel {
                        verified_ids.push(c);
                    }
                    if let Some(ref a) = src_author {
                        verified_ids.push(a);
                    }
                    verified_ids.push(&link.channel_id);
                    if let Some(ref a) = t.author_id {
                        verified_ids.push(a);
                    }
                    if let Some(ref g) = t.guild_id {
                        verified_ids.push(g);
                    }
                    verified_ids.iter().any(|id| id_list.contains(*id))
                }
                _ => {
                    let mut candidate_ids: Vec<&str> = vec![&link.guild_id, &link.channel_id];
                    if let Some(ref g) = src_guild {
                        candidate_ids.push(g);
                    }
                    if let Some(ref c) = src_channel {
                        candidate_ids.push(c);
                    }
                    if let Some(ref a) = src_author {
                        candidate_ids.push(a);
                    }
                    if let Some(ref a) = t.author_id {
                        candidate_ids.push(a);
                    }
                    if let Some(ref g) = t.guild_id {
                        candidate_ids.push(g);
                    }
                    !candidate_ids.iter().any(|id| id_list.contains(*id))
                }
            };
            if !allowed {
                continue;
            }

            // Discord skips `auto_moderation_message` embeds in chat, so always rich.
            let embed_type = "rich";
            let color: u64 = if msg_bg { 0x313338 } else { 0x5865F2 };
            let timestamp = t
                .timestamp
                .clone()
                .or_else(|| snowflake_timestamp_ms(&link.message_id).map(format_iso8601_from_ms));

            let snippet = if t.content.is_empty() {
                "(no text content)".to_owned()
            } else if t.content.chars().count() > 300 {
                let truncated: String = t.content.chars().take(297).collect();
                format!("{truncated}...")
            } else {
                t.content.clone()
            };

            let mut embed = json!({
                "type": embed_type,
                "url": link.full_url,
                "author": { "name": t.author_name },
                "description": snippet,
                "color": color,
                "footer": {
                    "text": format!(
                        "MessageLinkEmbeds • {} • #{}",
                        embed_type,
                        link.channel_id
                    )
                }
            });
            if let Some(ts) = timestamp {
                if let Some(eobj) = embed.as_object_mut() {
                    eobj.insert("timestamp".to_owned(), Value::String(ts));
                }
            }
            existing_targets.insert((link.channel_id, link.message_id));
            new_embeds.push(embed);
        }

        if new_embeds.is_empty() {
            return Verdict::Pass;
        }
        let Some(obj) = msg.as_object_mut() else {
            return Verdict::Pass;
        };
        let embeds = obj
            .entry("embeds".to_owned())
            .or_insert_with(|| Value::Array(Vec::new()));
        let Some(arr) = embeds.as_array_mut() else {
            return Verdict::Pass;
        };
        arr.extend(new_embeds);
        serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
    }
}

#[cfg(test)]
mod tests;
