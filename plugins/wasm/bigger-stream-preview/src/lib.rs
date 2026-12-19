//! WASM port of `BiggerStreamPreview` (`biggerStreamPreview`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   UiActionEvent,
   UiMenuItem,
   filter_url_query_params,
};

pub const MENU_ITEM_ID: &str = "bigger-stream-preview:enlarge";
pub const MENU_KIND: &str = "stream-preview";
pub const MENU_LABEL: &str = "Enlarge Stream Preview";
pub const MENU_ACTION_ID: &str = "biggerStreamPreview.enlarge";

const DYNAMIC_CSS: &str = ":root {\n\
  --phencord-stream-preview-enlarge: 1;\n\
  --phencord-stream-preview-max-width: 90vw;\n\
  --phencord-stream-preview-max-height: 85vh;\n\
}\n\
.vc-bigger-stream-preview-modal img {\n\
  max-width: var(--phencord-stream-preview-max-width);\n\
  max-height: var(--phencord-stream-preview-max-height);\n\
  object-fit: contain;\n\
}\n";

/// Resolves an enlarged full-resolution stream preview URL by removing
/// thumbnail dimension caps (`width`, `height`, `size`) from a valid HTTP(S)
/// Discord stream preview URL.
pub fn enlarged_stream_preview_url(raw_url: &str) -> Option<String> {
   let trimmed = raw_url.trim();
   if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
      return None;
   }
   let stripped = filter_url_query_params(trimmed, |key| {
      matches!(
         key.to_ascii_lowercase().as_str(),
         "width" | "height" | "size"
      )
   });
   Some(stripped.unwrap_or_else(|| trimmed.to_owned()))
}

#[phencord_sdk::plugin(
    id = "biggerStreamPreview",
    name = "BiggerStreamPreview",
    description = "This plugin allows you to enlarge stream previews",
    authors = ["aerosstube"],
    tags = ["Media", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme, UiSurface],
)]
#[derive(Debug, Default)]
pub struct BiggerStreamPreview {
   enabled:           bool,
   last_enlarged_url: Option<String>,
}

impl BiggerStreamPreview {
   pub fn last_enlarged_url(&self) -> Option<&str> {
      self.last_enlarged_url.as_deref()
   }
}

impl Plugin for BiggerStreamPreview {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      BiggerStreamPreview::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.last_enlarged_url = None;
      cx.ui().set_css(DYNAMIC_CSS)?;
      cx.ui().register_menu_item(&UiMenuItem {
         id:        MENU_ITEM_ID.to_owned(),
         menu_kind: MENU_KIND.to_owned(),
         label:     MENU_LABEL.to_owned(),
         action_id: MENU_ACTION_ID.to_owned(),
      })?;
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
      self.last_enlarged_url = None;
      let _ = cx.ui().unregister_menu_item(MENU_ITEM_ID);
      let _ = cx.ui().clear_css();
      let _ = cx.ui().clear_semantic_tokens();
   }

   fn on_ui_action(&mut self, _cx: &mut Cx<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled || action.action_id != MENU_ACTION_ID {
         return;
      }
      if let Some(enlarged) = action
         .target_id
         .as_deref()
         .and_then(enlarged_stream_preview_url)
      {
         self.last_enlarged_url = Some(enlarged);
      }
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::{
      Grant,
      testing::TestHarness,
   };

   use super::*;

   #[test]
   fn manifest_matches_native_spec() {
      let manifest = BiggerStreamPreview::manifest();
      assert_eq!(manifest.id, "biggerStreamPreview");
      assert_eq!(manifest.name, "BiggerStreamPreview");
      assert!(!manifest.default_enabled);
      assert_eq!(manifest.tags, vec!["Media", "Appearance"]);
      assert_eq!(manifest.needs, vec![Grant::DynamicTheme, Grant::UiSurface]);
      assert!(manifest.settings.is_empty());
   }

   #[test]
   fn enlarges_http_and_https_stream_preview_urls_and_rejects_other_schemes() {
      assert_eq!(
         enlarged_stream_preview_url(
            "https://media.discordapp.net/stream/preview.jpg?width=320&height=180&format=webp"
         )
         .as_deref(),
         Some("https://media.discordapp.net/stream/preview.jpg?format=webp")
      );
      assert_eq!(
         enlarged_stream_preview_url(
            "http://example.com/p.png?SIZE=512&Width=100&Height=100#frame"
         )
         .as_deref(),
         Some("http://example.com/p.png#frame")
      );
      assert_eq!(
         enlarged_stream_preview_url("  https://cdn.example.com/raw.png  ").as_deref(),
         Some("https://cdn.example.com/raw.png")
      );
      assert_eq!(enlarged_stream_preview_url("javascript:void(0)"), None);
      assert_eq!(
         enlarged_stream_preview_url("data:image/png;base64,AA=="),
         None
      );
   }

   #[test]
   fn enable_registers_menu_and_css_and_disable_clears_all() {
      let mut harness = TestHarness::<BiggerStreamPreview>::new();
      harness.enable().expect("enable");

      let css = harness.host().css.as_deref().expect("css set");
      assert!(css.contains("--phencord-stream-preview-enlarge: 1"));
      assert!(css.contains(".vc-bigger-stream-preview-modal img"));

      let item = harness
         .host()
         .menu_items
         .get(MENU_ITEM_ID)
         .expect("menu registered");
      assert_eq!(item.label, "Enlarge Stream Preview");
      assert_eq!(item.action_id, MENU_ACTION_ID);

      harness.dispatch_ui_action(&UiActionEvent {
         action_id:    MENU_ACTION_ID.to_owned(),
         target_id:    Some(
            "https://media.discordapp.net/stream/preview.jpg?width=320&format=webp".to_owned(),
         ),
         payload_json: None,
      });
      assert_eq!(
         harness.plugin().last_enlarged_url(),
         Some("https://media.discordapp.net/stream/preview.jpg?format=webp")
      );

      harness.disable();
      assert!(harness.host().menu_items.is_empty());
      assert_eq!(harness.host().css, None);
      assert_eq!(harness.plugin().last_enlarged_url(), None);
   }
}
