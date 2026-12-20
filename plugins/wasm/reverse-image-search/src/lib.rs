//! WASM `@0.2.0` port of `ReverseImageSearch` (`reverseImageSearch`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod url;

use cache::{parse_channel_messages_json, ImageCache, MessageDeletePayload, MessagePayload};
use phencord_sdk::{
    Cx, CxV2, DynamicMenuItem, GatewayEvent, MenuKind, MenuTarget, NoSettings, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, RestInterceptClass,
    RestInterceptEvent, ToastKind, Verdict,
};
pub use url::{
    build_search_url, is_image_attachment, percent_encode_component, validate_https_url,
    validate_snowflake, SearchEngine, MAX_IMAGE_URL_BYTES, MAX_SEARCH_URL_BYTES,
};

#[phencord_sdk::plugin_v2(
    id = "reverseImageSearch",
    name = "ReverseImageSearch",
    description = "Adds ImageSearch to image context menus",
    authors = ["aerosstube"],
    tags = ["Media", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Notifications],
    needs_v2 = [ContextMenus, OpenUrl, ClipboardWrite, DiscordRestIntercept],
    gateway_events = ["MESSAGE_CREATE", "MESSAGE_UPDATE", "MESSAGE_DELETE"],
    hooks = [GatewayEvent, MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ReverseImageSearch {
    enabled: bool,
    cache: ImageCache,
}

impl ReverseImageSearch {
    pub fn cached_image_urls(&self, message_id: &str) -> Option<&[String]> {
        self.cache.get(message_id)
    }

    #[cfg(test)]
    pub(crate) fn cache_len(&self) -> usize {
        self.cache.len()
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui_tap().register_menu_contributor(&[
            MenuKind::Message,
            MenuKind::ChatImage,
            MenuKind::MediaViewer,
        ])?;
        cx.rest()
            .subscribe_rest_responses(&[RestInterceptClass::ChannelMessages])?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        self.enabled = false;
        self.cache.clear();
        let _ = cx.ui_tap().unregister_menu_contributors();
        let _ = cx.rest().subscribe_rest_responses(&[]);
    }

    fn is_supported_menu_kind(kind: MenuKind) -> bool {
        matches!(
            kind,
            MenuKind::Message | MenuKind::ChatImage | MenuKind::MediaViewer
        )
    }

    fn resolve_target_urls(&self, target: &MenuTarget) -> Option<Vec<String>> {
        if let Some(raw_url) = target.url.as_deref() {
            return validate_https_url(raw_url, MAX_IMAGE_URL_BYTES)
                .map(|clean| vec![clean.to_owned()]);
        }
        let mid = target.message_id.as_deref().and_then(validate_snowflake)?;
        self.cache.get(mid).map(<[String]>::to_vec)
    }

    fn open_or_copy_search_url(
        cx: &mut CxV2<'_, NoSettings>,
        engine: SearchEngine,
        image_url: &str,
    ) {
        let Some(search_url) = build_search_url(engine, image_url) else {
            let _ = cx
                .system()
                .show_typed_toast("Invalid or unsafe image URL", ToastKind::Failure);
            return;
        };
        if cx.system().open_url(&search_url).is_ok() {
            let _ = cx.system().show_typed_toast(
                &format!("Opened {} search", engine.display_name()),
                ToastKind::Success,
            );
            return;
        }
        match cx.system().copy_text(&search_url) {
            Ok(true) => {
                let _ = cx.system().show_typed_toast(
                    &format!("Copied {} search URL to clipboard", engine.display_name()),
                    ToastKind::Success,
                );
            }
            Ok(false) | Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Failed to copy search URL to clipboard", ToastKind::Failure);
            }
        }
    }
}

impl Plugin for ReverseImageSearch {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        ReverseImageSearch::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ReverseImageSearch {
    fn manifest_v2() -> PluginManifestV2 {
        ReverseImageSearch::manifest_v2()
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
                        self.cache.remove(id);
                    }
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
        _cx: &mut CxV2<'_, Self::Settings>,
        target: &MenuTarget,
    ) -> Vec<DynamicMenuItem> {
        if !self.enabled || !Self::is_supported_menu_kind(target.kind) {
            return Vec::new();
        }
        let Some(urls) = self.resolve_target_urls(target) else {
            return Vec::new();
        };
        SearchEngine::ALL
            .iter()
            .map(|&engine| {
                let label = if urls.len() > 1 {
                    format!("{} (1 of {})", engine.menu_label(), urls.len())
                } else {
                    engine.menu_label().to_owned()
                };
                DynamicMenuItem {
                    item_id: engine.item_id().to_owned(),
                    label,
                    sublabel: None,
                    danger: false,
                    disabled: false,
                }
            })
            .collect()
    }

    fn on_menu_click(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        item_id: &str,
        target: &MenuTarget,
    ) {
        if !self.enabled || !Self::is_supported_menu_kind(target.kind) {
            return;
        }
        let Some(engine) = SearchEngine::from_item_id(item_id) else {
            return;
        };
        let Some(first_url) = self
            .resolve_target_urls(target)
            .and_then(|urls| urls.into_iter().next())
        else {
            let _ = cx
                .system()
                .show_typed_toast("No image URL available for this target", ToastKind::Failure);
            return;
        };
        Self::open_or_copy_search_url(cx, engine, &first_url);
    }
}

#[cfg(test)]
mod tests;
