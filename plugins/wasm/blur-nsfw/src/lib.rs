//! WASM port of `BlurNSFW` (`blurNsfw`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gateway;

use std::collections::BTreeSet;

use gateway::{ChannelPayload, GuildPayload, ReadyPayload};
use phencord_sdk::{
    json_id_str, BoundedCache, Cx, GatewayEvent, Plugin, PluginError, PluginManifest,
    SettingValue, Settings, Verdict,
};
use serde_json::{Map, Value};

/// Maximum tracked NSFW channel IDs to bound guest memory.
pub const MAX_NSFW_CHANNELS: usize = 4096;

/// Settings for `BlurNSFW`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct BlurNsfwSettings {
    #[setting(
        key = "ignoredChannels",
        label = "Ignored Channels",
        description = "List of channel IDs to not hide attachments in, separated by a space or comma",
        default = "",
        placeholder = "123456789012345678, ...",
        requires_restart = false
    )]
    pub ignored_channels: String,
}

#[phencord_sdk::plugin(
    id = "blurNsfw",
    name = "BlurNSFW",
    description = "Hide attachments in NSFW channels behind a spoiler until clicked",
    authors = ["aerosstube"],
    tags = ["Privacy", "Appearance"],
    default_enabled = false,
    requires_restart = true,
    needs = [Gateway, IncomingMessage],
)]
#[derive(Debug)]
pub struct BlurNsfw {
    enabled: bool,
    nsfw_channels: BoundedCache<()>,
    ignored_channels: BTreeSet<String>,
}

impl Default for BlurNsfw {
    fn default() -> Self {
        Self {
            enabled: false,
            nsfw_channels: BoundedCache::new(MAX_NSFW_CHANNELS),
            ignored_channels: BTreeSet::new(),
        }
    }
}

fn parse_id_list(raw: &str) -> BTreeSet<String> {
    raw.split(|c: char| c == ',' || c == ';' || c == '\n' || c.is_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn is_media_attachment(att: &Map<String, Value>) -> bool {
    if let Some(ct) = att.get("content_type").and_then(Value::as_str) {
        if ct.starts_with("image/") || ct.starts_with("video/") {
            return true;
        }
    }
    if att.get("width").and_then(Value::as_u64).is_some()
        || att.get("height").and_then(Value::as_u64).is_some()
    {
        return true;
    }
    if let Some(name) = att.get("filename").and_then(Value::as_str) {
        let lower = name.to_ascii_lowercase();
        const EXTS: &[&str] = &[
            ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".bmp", ".mp4", ".webm", ".mov",
            ".mkv",
        ];
        if EXTS.iter().any(|ext| lower.ends_with(ext)) {
            return true;
        }
    }
    false
}

impl BlurNsfw {
    pub fn nsfw_channel_count(&self) -> usize {
        self.nsfw_channels.len()
    }

    fn note_channel(&mut self, ch: ChannelPayload) {
        let Some(id) = ch.id else {
            return;
        };
        let parent_nsfw = ch
            .parent_id
            .as_deref()
            .is_some_and(|p| self.nsfw_channels.contains_key(p))
            && ch.thread_metadata.is_some();
        if ch.nsfw == Some(true) || parent_nsfw {
            self.nsfw_channels.insert(id, ());
        } else if ch.nsfw.is_some() {
            self.nsfw_channels.remove(&id);
        }
    }

    fn note_channels(&mut self, channels: Option<Vec<ChannelPayload>>) {
        for ch in channels.into_iter().flatten() {
            self.note_channel(ch);
        }
    }

    fn note_guild(&mut self, guild: GuildPayload) {
        self.note_channels(guild.channels);
        if let Some(partial) = guild.partial_updates {
            self.note_channels(partial.channels);
            self.note_channels(guild.threads);
            for deleted in partial.deleted_channel_ids.into_iter().flatten() {
                if let Some(id) = deleted.0 {
                    self.nsfw_channels.remove(&id);
                }
            }
        } else {
            self.note_channels(guild.threads);
        }
    }
}

impl Plugin for BlurNsfw {
    type Settings = BlurNsfwSettings;

    fn manifest() -> PluginManifest {
        BlurNsfw::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.nsfw_channels.clear();
        self.ignored_channels = parse_id_list(&cx.settings().ignored_channels);
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        self.nsfw_channels.clear();
        self.ignored_channels.clear();
    }

    fn on_setting_changed(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if self.enabled {
            self.ignored_channels = parse_id_list(&cx.settings().ignored_channels);
        }
    }

    fn on_gateway_event(&mut self, _cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
                    return;
                };
                self.nsfw_channels.clear();
                for guild in ready.guilds.into_iter().flatten() {
                    self.note_guild(guild);
                }
            }
            "GUILD_CREATE" => {
                let Ok(guild) = serde_json::from_str::<GuildPayload>(&event.payload_json) else {
                    return;
                };
                self.note_guild(guild);
            }
            "CHANNEL_CREATE" => {
                let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
                    return;
                };
                self.note_channel(ch);
            }
            "CHANNEL_DELETE" => {
                let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
                    return;
                };
                if let Some(id) = ch.id {
                    self.nsfw_channels.remove(&id);
                }
            }
            _ => {}
        }
    }

    fn on_incoming_message(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled
            || self.nsfw_channels.is_empty()
            || !payload_json.contains("\"attachments\"")
        {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(channel_id) = json_id_str(msg.get("channel_id")) else {
            return Verdict::Pass;
        };
        if !self.nsfw_channels.contains_key(&channel_id)
            || self.ignored_channels.contains(&channel_id)
        {
            return Verdict::Pass;
        }
        // Own attachments keep their original filenames so nothing added locally
        // reaches an edit of them.
        let Some(author_id) = msg.get("author").and_then(|a| json_id_str(a.get("id"))) else {
            return Verdict::Pass;
        };
        let is_valid_u64 = !author_id.is_empty()
            && author_id.bytes().all(|b| b.is_ascii_digit())
            && author_id.parse::<u64>().is_ok();
        if !is_valid_u64 || !cx.gateway().is_foreign_user(&author_id).unwrap_or(false) {
            return Verdict::Pass;
        }

        let mut modified = false;
        if let Some(attachments) = msg.get_mut("attachments").and_then(Value::as_array_mut) {
            for att in attachments {
                let Some(obj) = att.as_object_mut() else {
                    continue;
                };
                if !is_media_attachment(obj) {
                    continue;
                }
                if let Some(name) = obj.get("filename").and_then(Value::as_str) {
                    if !name.starts_with("SPOILER_") {
                        obj.insert(
                            "filename".to_owned(),
                            Value::String(format!("SPOILER_{name}")),
                        );
                        modified = true;
                    }
                }
            }
        }
        if modified {
            serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
        } else {
            Verdict::Pass
        }
    }
}

#[cfg(test)]
mod tests;
