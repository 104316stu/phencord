//! WASM `@0.2.0` port of `ReverseImageSearch` (`reverseImageSearch`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod url;

use cache::{
   ImageCache,
   MessageDeletePayload,
   MessagePayload,
   parse_channel_messages_json,
};
use phencord_sdk::{
   Cx,
   CxV2,
   DynamicMenuItem,
   GatewayEvent,
   MenuKind,
   MenuRow,
   MenuTarget,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   ToastKind,
   Verdict,
};
pub use url::{
   MAX_IMAGE_URL_BYTES,
   MAX_SEARCH_URL_BYTES,
   SearchEngine,
   build_search_url,
   is_image_attachment,
   percent_encode_component,
   validate_https_url,
   validate_snowflake,
};

/// Discord's rows for the clicked image, the last one first.
const IMAGE_ROWS: &[&str] = &[
   "open-native-link",
   "copy-native-link",
   "share-image",
   "save-image",
   "copy-image",
];
const SUBMENU_ID: &str = "search-image";
const ALL_ID: &str = "search-image-all";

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
   cache:   ImageCache,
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
      cx.ui_tap()
         .register_menu_contributor(&[MenuKind::ChatImage, MenuKind::MediaViewer])?;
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
      matches!(kind, MenuKind::ChatImage | MenuKind::MediaViewer)
   }

   /// The clicked image. Without its address in the target it is the first one
   /// of the message.
   fn image_url(&self, target: &MenuTarget) -> Option<String> {
      if let Some(url) = target.url.as_deref() {
         return validate_https_url(url, MAX_IMAGE_URL_BYTES).map(str::to_owned);
      }
      let message = target.message_id.as_deref().and_then(validate_snowflake)?;
      self.cache.get(message)?.first().cloned()
   }

   /// Opens the searches, or copies their addresses when Discord cannot open
   /// them.
   fn search(cx: &mut CxV2<'_, NoSettings>, engines: &[SearchEngine], image_url: &str) {
      let urls: Vec<String> = engines
         .iter()
         .filter_map(|&engine| build_search_url(engine, image_url))
         .collect();
      let failed: Vec<&str> = urls
         .iter()
         .filter(|url| cx.system().open_url(url).is_err())
         .map(String::as_str)
         .collect();
      if failed.is_empty() {
         return;
      }
      let (text, kind) = match cx.system().copy_text(&failed.join("\n")) {
         Ok(true) => {
            (
               "Copied the search link to the clipboard",
               ToastKind::Success,
            )
         },
         Ok(false) | Err(_) => ("Could not open the image search", ToastKind::Failure),
      };
      let _ = cx.system().show_typed_toast(text, kind);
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
         },
         "MESSAGE_UPDATE" => {
            if let Ok(msg) = serde_json::from_str::<MessagePayload>(&event.payload_json) {
               self.cache.record_message(&msg, true);
            }
         },
         "MESSAGE_DELETE" => {
            if let Ok(del) = serde_json::from_str::<MessageDeletePayload>(&event.payload_json) {
               if let Some(id) = del.id.as_deref().and_then(validate_snowflake) {
                  self.cache.remove(id);
               }
            }
         },
         _ => {},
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
      if self.image_url(target).is_none() {
         return Vec::new();
      }
      let row = |id: &str, label: &str| {
         MenuRow::new(id, label).after(IMAGE_ROWS).in_submenu(
            SUBMENU_ID,
            "Search Image",
            Some("MagnifyingGlass"),
         )
      };
      let engines = SearchEngine::ALL
         .iter()
         .map(|engine| row(engine.item_id(), engine.display_name()).build());
      let all = row(ALL_ID, "All").icon("LinkExternalMedium").build();
      engines.chain([all]).collect()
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
      let one = SearchEngine::from_item_id(item_id);
      let engines = match &one {
         Some(engine) => std::slice::from_ref(engine),
         None if item_id == ALL_ID => SearchEngine::ALL,
         None => return,
      };
      if let Some(url) = self.image_url(target) {
         Self::search(cx, engines, &url);
      }
   }
}

#[cfg(test)] mod tests;
