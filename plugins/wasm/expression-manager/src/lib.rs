//! WASM v0.2 port of `ExpressionManager` (`expressionManager`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod decode;

use cache::ExpressionCache;
pub use decode::{
    truncate_utf8, validate_expression_cdn_url, validate_snowflake, CachedExpression,
    ExpressionKind, ExpressionUrl, MAX_EMOJIS_PER_GUILD, MAX_STICKERS_PER_GUILD, MAX_TOAST_BYTES,
};
use decode::{parse_guild_delete, parse_guild_expressions};
use phencord_sdk::{
    Cx, CxV2, DynamicMenuItem, GatewayEvent, MenuKind, MenuTarget, Plugin, PluginError,
    PluginManifest, PluginManifestV2, PluginV2, SettingValue, ToastKind,
};

pub const ITEM_COPY_LINK: &str = "phencord-em-copy-link";
pub const ITEM_OPEN_IMAGE: &str = "phencord-em-open-image";
pub const ITEM_DOWNLOAD: &str = "phencord-em-download";

/// Settings schema matching `plugins/catalog/entries_a.rs` 1-to-1.
#[derive(Clone, Debug, PartialEq, Eq, phencord_sdk::Settings)]
pub struct ExpressionManagerSettings {
    #[setting(
        key = "editAndDelete",
        label = "Edit And Delete",
        description = "Add \"Edit\" and \"Delete\" options to the expression picker context menu",
        default = true,
    )]
    pub edit_and_delete: bool,

    #[setting(
        key = "stickerCopyAndOpen",
        label = "Sticker Copy And Open",
        description = "Add \"Copy Sticker Link\" and \"Open Sticker Link\" options to the sticker context menu",
        default = true,
    )]
    pub sticker_copy_and_open: bool,

    #[setting(
        key = "recents",
        label = "Recents",
        description = "Add \"Remove from Recents\" option to the context menu of frequently used expressions",
        default = true,
    )]
    pub recents: bool,
}

impl Default for ExpressionManagerSettings {
    fn default() -> Self {
        Self {
            edit_and_delete: true,
            sticker_copy_and_open: true,
            recents: true,
        }
    }
}

#[phencord_sdk::plugin_v2(
    id = "expressionManager",
    name = "ExpressionManager",
    description = "Clone Emotes & Stickers. Adds context menu options to quickly clone, edit, or delete them. Also adds Copy & Save options for stickers",
    authors = ["aerosstube"],
    tags = ["Emotes", "Servers"],
    default_enabled = false,
    requires_restart = false,
    deps = [],
    needs = [Gateway, Notifications],
    needs_v2 = [ContextMenus, OpenUrl, ClipboardWrite, DownloadsWrite],
    gateway_events = ["GUILD_CREATE", "GUILD_UPDATE", "GUILD_DELETE"],
    hooks = [GatewayEvent, MenuContributor],
)]
#[derive(Debug, Default)]
pub struct ExpressionManager {
    enabled: bool,
    sticker_copy_and_open: bool,
    edit_and_delete: bool,
    recents: bool,
    cache: ExpressionCache,
}

impl ExpressionManager {
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn cached_guild_count(&self) -> usize {
        self.cache.guild_count()
    }

    pub fn cached_expression_count(&self) -> usize {
        self.cache.expression_count()
    }

    pub fn cached_expression(&self, id: &str) -> Option<&CachedExpression> {
        self.cache.get(id)
    }

    fn resolve_target(&self, target: &MenuTarget) -> Option<ExpressionUrl> {
        match target.kind {
            MenuKind::Message => target
                .url
                .as_deref()
                .and_then(validate_expression_cdn_url),
            MenuKind::ExpressionPicker => {
                if let Some(expr) = target.url.as_deref().and_then(validate_expression_cdn_url) {
                    return Some(expr);
                }
                let id = target.message_id.as_deref().and_then(validate_snowflake)?;
                self.cache.get(id).map(CachedExpression::canonical_url)
            }
            _ => None,
        }
    }

    fn allow_copy_open(&self, kind: ExpressionKind) -> bool {
        kind != ExpressionKind::Sticker || self.sticker_copy_and_open
    }

    fn toast(cx: &mut CxV2<'_, ExpressionManagerSettings>, body: &str, kind: ToastKind) {
        let clamped = truncate_utf8(body, MAX_TOAST_BYTES);
        let _ = cx.system().show_typed_toast(clamped, kind);
    }

    fn menu_item(item_id: &str, label: &str) -> DynamicMenuItem {
        DynamicMenuItem {
            item_id: item_id.to_owned(),
            label: label.to_owned(),
            sublabel: None,
            danger: false,
            disabled: false,
        }
    }
}

impl Plugin for ExpressionManager {
    type Settings = ExpressionManagerSettings;

    fn manifest() -> PluginManifest {
        ExpressionManager::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ExpressionManager {
    fn manifest_v2() -> PluginManifestV2 {
        ExpressionManager::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.ui_tap()
            .register_menu_contributor(&[MenuKind::ExpressionPicker, MenuKind::Message])?;
        let s = cx.settings();
        self.sticker_copy_and_open = s.sticker_copy_and_open;
        self.edit_and_delete = s.edit_and_delete;
        self.recents = s.recents;
        self.cache.clear();
        self.enabled = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.cache.clear();
        let _ = cx.ui_tap().unregister_menu_contributors();
    }

    fn on_setting_changed_v2(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        value: &SettingValue,
    ) {
        let SettingValue::Bool(v) = value else {
            return;
        };
        match key {
            "stickerCopyAndOpen" => self.sticker_copy_and_open = *v,
            "editAndDelete" => self.edit_and_delete = *v,
            "recents" => self.recents = *v,
            _ => {}
        }
    }

    fn on_gateway_event_v2(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        event: &GatewayEvent,
    ) {
        if !self.enabled {
            return;
        }
        match event.name.as_str() {
            "GUILD_CREATE" | "GUILD_UPDATE" => {
                if let Some(parsed) = parse_guild_expressions(&event.payload_json) {
                    self.cache.insert_guild(parsed.guild_id, parsed.expressions);
                }
            }
            "GUILD_DELETE" => {
                if let Some(gid) = parse_guild_delete(&event.payload_json) {
                    self.cache.remove_guild(&gid);
                }
            }
            _ => {}
        }
    }

    fn build_menu_items(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.enabled {
            return Vec::new();
        }
        let Some(expr) = self.resolve_target(target) else {
            return Vec::new();
        };
        let mut items = Vec::with_capacity(3);
        if self.allow_copy_open(expr.kind) {
            items.push(Self::menu_item(ITEM_COPY_LINK, "Copy Expression Link"));
            items.push(Self::menu_item(ITEM_OPEN_IMAGE, "Open Expression Image"));
        }
        items.push(Self::menu_item(ITEM_DOWNLOAD, "Download Expression"));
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
        let Some(expr) = self.resolve_target(target) else {
            return;
        };
        match item_id {
            ITEM_COPY_LINK => {
                if !self.allow_copy_open(expr.kind) {
                    return;
                }
                match cx.system().copy_text(&expr.url) {
                    Ok(true) => Self::toast(cx, "Copied expression link", ToastKind::Success),
                    Ok(false) | Err(_) => {
                        Self::toast(cx, "Failed to copy expression link", ToastKind::Failure);
                    }
                }
            }
            ITEM_OPEN_IMAGE => {
                if !self.allow_copy_open(expr.kind) {
                    return;
                }
                match cx.system().open_url(&expr.url) {
                    Ok(()) => Self::toast(cx, "Opened expression image", ToastKind::Success),
                    Err(_) => {
                        Self::toast(cx, "Failed to open expression image", ToastKind::Failure);
                    }
                }
            }
            ITEM_DOWNLOAD => {
                let hint = expr.download_filename_hint();
                match cx.actions().save_attachment_to_downloads(&expr.url, Some(&hint)) {
                    Ok(_) => Self::toast(cx, &format!("Downloading {hint}"), ToastKind::Success),
                    Err(_) => {
                        Self::toast(cx, "Failed to download expression", ToastKind::Failure);
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
