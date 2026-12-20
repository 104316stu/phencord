//! WASM `@0.2.0` port of `CopyEmojiMarkdown` (`copyEmojiMarkdown`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod emoji;

use cache::{
    parse_channel_messages_json, EmojiCache, GuildEmojisPayload, MessageDeletePayload,
    MessagePayload, ReactionEventPayload, ReadyPayload,
};
pub use emoji::{
    extract_custom_emojis_from_content, format_emoji_list, sanitize_custom_name,
    sanitize_unicode_emoji, truncate_utf8, unicode_shortcode, validate_snowflake, CachedEmoji,
    CopyEmojiMarkdownSettings, MAX_EMOJIS_PER_MESSAGE,
};
use phencord_sdk::{
    Cx, CxV2, DynamicMenuItem, GatewayEvent, MenuKind, MenuTarget, Plugin, PluginError,
    PluginManifest, PluginManifestV2, PluginV2, RestInterceptClass, RestInterceptEvent, ToastKind,
    Verdict,
};

const ITEM_COPY_ALL: &str = "phencord-cem-copy-all";
const ITEM_COPY_PREFIX: &str = "phencord-cem-copy-";
const ITEM_COPY_PICKER: &str = "phencord-cem-copy-picker";
const MAX_MENU_ITEMS: usize = 16;
const MAX_LABEL_BYTES: usize = 120;

#[phencord_sdk::plugin_v2(
    id = "copyEmojiMarkdown",
    name = "CopyEmojiMarkdown",
    description = "Allows you to copy emojis as formatted string (<:blobcatcozy:1026533070955872337>)",
    authors = ["aerosstube"],
    tags = ["Emotes", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Notifications],
    needs_v2 = [ContextMenus, ClipboardWrite, DiscordRestIntercept],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_UPDATE",
        "MESSAGE_CREATE",
        "MESSAGE_UPDATE",
        "MESSAGE_DELETE",
        "MESSAGE_REACTION_ADD",
        "MESSAGE_REACTION_REMOVE",
    ],
    hooks = [GatewayEvent, MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct CopyEmojiMarkdown {
    enabled: bool,
    cache: EmojiCache,
}

impl CopyEmojiMarkdown {
    pub fn cached_emojis(&self, message_id: &str) -> Option<&[CachedEmoji]> {
        self.cache.get_message(message_id)
    }

    #[cfg(test)]
    pub(crate) fn message_cache_len(&self) -> usize {
        self.cache.message_len()
    }

    #[cfg(test)]
    pub(crate) fn guild_emoji_cache_len(&self) -> usize {
        self.cache.guild_emoji_len()
    }

    pub fn apply_enable(
        &mut self,
        cx: &mut CxV2<'_, CopyEmojiMarkdownSettings>,
    ) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui_tap()
            .register_menu_contributor(&[MenuKind::Message, MenuKind::ExpressionPicker])?;
        cx.rest()
            .subscribe_rest_responses(&[RestInterceptClass::ChannelMessages])?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, CopyEmojiMarkdownSettings>) {
        self.enabled = false;
        self.cache.clear();
        let _ = cx.ui_tap().unregister_menu_contributors();
        let _ = cx.rest().subscribe_rest_responses(&[]);
    }

    fn copy_and_toast(cx: &mut CxV2<'_, CopyEmojiMarkdownSettings>, text: &str) {
        if text.is_empty() {
            let _ = cx
                .system()
                .show_typed_toast("No emoji markdown to copy", ToastKind::Failure);
            return;
        }
        match cx.system().copy_text(text) {
            Ok(true) => {
                let preview = truncate_utf8(text, 64);
                let _ = cx
                    .system()
                    .show_typed_toast(&format!("Copied {preview}"), ToastKind::Success);
            }
            Ok(false) | Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Failed to copy emoji markdown", ToastKind::Failure);
            }
        }
    }
}

impl Plugin for CopyEmojiMarkdown {
    type Settings = CopyEmojiMarkdownSettings;

    fn manifest() -> PluginManifest {
        CopyEmojiMarkdown::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for CopyEmojiMarkdown {
    fn manifest_v2() -> PluginManifestV2 {
        CopyEmojiMarkdown::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "READY" => {
                if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
                    for g in ready.guilds {
                        self.cache.record_guild_emojis(&g.emojis);
                    }
                }
            }
            "GUILD_CREATE" | "GUILD_UPDATE" => {
                if let Ok(guild) = serde_json::from_str::<GuildEmojisPayload>(&event.payload_json) {
                    self.cache.record_guild_emojis(&guild.emojis);
                }
            }
            "MESSAGE_CREATE" => {
                if let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) {
                    self.cache.record_message(&msg, false);
                }
            }
            "MESSAGE_UPDATE" => {
                if let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) {
                    self.cache.record_message(&msg, true);
                }
            }
            "MESSAGE_DELETE" => {
                if let Ok(del) = serde_json::from_str::<MessageDeletePayload>(&event.payload_json) {
                    if let Some(id) = del.id.as_deref().and_then(validate_snowflake) {
                        self.cache.remove_message(id);
                    }
                }
            }
            "MESSAGE_REACTION_ADD" => {
                if let Ok(rx) = serde_json::from_str::<ReactionEventPayload>(&event.payload_json) {
                    self.cache.add_reaction(&rx);
                }
            }
            "MESSAGE_REACTION_REMOVE" => {
                if let Ok(rx) = serde_json::from_str::<ReactionEventPayload>(&event.payload_json) {
                    self.cache.remove_reaction(&rx);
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
            || !(200..=299).contains(&ev.status_code)
        {
            return Verdict::Pass;
        }
        for msg in parse_channel_messages_json(&ev.body_json) {
            self.cache.record_message(&msg, false);
        }
        Verdict::Pass
    }

    fn build_menu_items(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.enabled {
            return Vec::new();
        }
        let copy_unicode = cx.settings().copy_unicode;
        if target.kind == MenuKind::ExpressionPicker {
            let Some(eid) = target.message_id.as_deref().and_then(validate_snowflake) else {
                return Vec::new();
            };
            let Some(emoji) = self.cache.get_guild_emoji(eid) else {
                return Vec::new();
            };
            let formatted = emoji.format(copy_unicode);
            let label = truncate_utf8(&format!("Copy {formatted}"), MAX_LABEL_BYTES).to_owned();
            return vec![DynamicMenuItem {
                item_id: ITEM_COPY_PICKER.to_owned(),
                label,
                sublabel: None,
                danger: false,
                disabled: false,
            }];
        }
        if target.kind != MenuKind::Message {
            return Vec::new();
        }
        let Some(mid) = target.message_id.as_deref().and_then(validate_snowflake) else {
            return Vec::new();
        };
        let Some(emojis) = self.cache.get_message(mid) else {
            return Vec::new();
        };
        let mut items = Vec::with_capacity(emojis.len().saturating_add(1).min(MAX_MENU_ITEMS));
        if emojis.len() > 1 {
            items.push(DynamicMenuItem {
                item_id: ITEM_COPY_ALL.to_owned(),
                label: format!("Copy All Emojis ({})", emojis.len()),
                sublabel: None,
                danger: false,
                disabled: false,
            });
        }
        for (idx, emoji) in emojis.iter().enumerate() {
            if items.len() >= MAX_MENU_ITEMS {
                break;
            }
            let formatted = emoji.format(copy_unicode);
            let label = truncate_utf8(&format!("Copy {formatted}"), MAX_LABEL_BYTES).to_owned();
            items.push(DynamicMenuItem {
                item_id: format!("{ITEM_COPY_PREFIX}{idx}"),
                label,
                sublabel: None,
                danger: false,
                disabled: false,
            });
        }
        items
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        if !self.enabled {
            return;
        }
        let copy_unicode = cx.settings().copy_unicode;
        if target.kind == MenuKind::ExpressionPicker {
            if item_id != ITEM_COPY_PICKER {
                return;
            }
            let Some(eid) = target.message_id.as_deref().and_then(validate_snowflake) else {
                return;
            };
            let Some(emoji) = self.cache.get_guild_emoji(eid) else {
                let _ = cx
                    .system()
                    .show_typed_toast("Emoji no longer cached", ToastKind::Failure);
                return;
            };
            let formatted = emoji.format(copy_unicode);
            Self::copy_and_toast(cx, &formatted);
            return;
        }
        if target.kind != MenuKind::Message {
            return;
        }
        let Some(mid) = target.message_id.as_deref().and_then(validate_snowflake) else {
            return;
        };
        let Some(emojis) = self.cache.get_message(mid) else {
            let _ = cx
                .system()
                .show_typed_toast("No emojis cached for this message", ToastKind::Failure);
            return;
        };
        if item_id == ITEM_COPY_ALL {
            let joined = format_emoji_list(emojis, copy_unicode);
            Self::copy_and_toast(cx, &joined);
            return;
        }
        let Some(idx_str) = item_id.strip_prefix(ITEM_COPY_PREFIX) else {
            return;
        };
        let Some(idx) = idx_str.parse::<usize>().ok() else {
            return;
        };
        let Some(emoji) = emojis.get(idx) else {
            let _ = cx
                .system()
                .show_typed_toast("Emoji no longer available", ToastKind::Failure);
            return;
        };
        let formatted = emoji.format(copy_unicode);
        Self::copy_and_toast(cx, &formatted);
    }
}

#[cfg(test)]
mod tests;
