//! WASM `@0.3.0` port of `FixImagesQuality` (`fixImagesQuality`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod url;

use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   Verdict,
};
use serde_json::{
   Map,
   Value,
};
use url::{
   UrlParts,
   is_discord_cdn_host,
   is_image_path,
   mutate_json_string_field,
   parse_http_url,
   rebuild_url,
};

/// Vencord shows chat images at full resolution up to this many pixels by
/// default.
const FULL_RESOLUTION_PIXELS: u64 = 2000 * 1200;

/// Client UI policy bit that makes the host keep the previews lossless
/// (`1 << 30`). Without it Discord asks for compressed ones, whatever the
/// message says.
pub const POLICY_LOSSLESS_PREVIEWS: u32 = 1 << 30;

/// Settings for `FixImagesQuality`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct FixImagesQualitySettings {
   #[setting(
      key = "originalImagesInChat",
      label = "Original Images In Chat",
      description = "Load the originals of large images and GIFs too, which uses more data and memory",
      default = false,
      requires_restart = false
   )]
   pub original_images_in_chat: bool,
}

#[phencord_sdk::plugin_v2(
    id = "fixImagesQuality",
    name = "FixImagesQuality",
    description = "Loads images up to about 2000 x 1200 pixels in full quality, and lossless previews of larger ones",
    authors = ["aerosstube"],
    tags = ["Media", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage],
    needs_v2 = [ClientPolicy],
    hooks = [IncomingMessage],
)]
#[derive(Debug, Default)]
pub struct FixImagesQuality {
   enabled:          bool,
   original_in_chat: bool,
}

fn loads_original(item: &Map<String, Value>, original_in_chat: bool) -> bool {
   if original_in_chat {
      return true;
   }
   let size = |key: &str| item.get(key).and_then(Value::as_u64).unwrap_or(0);
   let pixels = size("width").saturating_mul(size("height"));
   let is_gif = item
      .get("content_type")
      .and_then(Value::as_str)
      .is_some_and(|ct| ct.eq_ignore_ascii_case("image/gif"))
      || ["url", "proxy_url"].iter().any(|key| {
         item
            .get(*key)
            .and_then(Value::as_str)
            .and_then(parse_http_url)
            .is_some_and(|p| p.path.to_ascii_lowercase().ends_with(".gif"))
      });
   pixels > 0 && pixels <= FULL_RESOLUTION_PIXELS && !is_gif
}

fn is_discord_image_url(parts: &UrlParts<'_>) -> bool {
   if !is_discord_cdn_host(&parts.host_lower) {
      return false;
   }
   is_image_path(parts.path)
      || parts.path.starts_with("/avatars/")
      || parts.path.starts_with("/icons/")
      || parts.path.starts_with("/banners/")
      || parts.path.starts_with("/emojis/")
      || parts.path.starts_with("/stickers/")
      || parts.path.starts_with("/external/")
}

/// Rewrites a Discord CDN/media preview URL for higher image quality.
pub fn rewrite_image_url(url: &str, original_in_chat: bool) -> Option<String> {
   let parts = parse_http_url(url)?;
   if !is_discord_image_url(&parts) {
      return None;
   }

   let is_gif = parts.path.to_ascii_lowercase().ends_with(".gif");
   let is_external = parts.path.starts_with("/external/");

   let mut authority = parts.authority;
   if original_in_chat && !is_external && parts.host_lower == "media.discordapp.net" {
      authority = "cdn.discordapp.com";
   } else if original_in_chat && !is_external && parts.host_lower == "media.discord.com" {
      authority = "cdn.discord.com";
   }

   let mut kept: Vec<String> = Vec::new();
   let mut has_quality = false;
   let mut has_format = false;

   if let Some(q) = parts.query {
      for pair in q.split('&') {
         if pair.is_empty() {
            continue;
         }
         let key = pair.split('=').next().unwrap_or("");
         let key_lower = key.to_ascii_lowercase();
         if matches!(key_lower.as_str(), "width" | "height" | "size") {
            continue;
         }
         if original_in_chat && matches!(key_lower.as_str(), "format" | "quality") {
            continue;
         }
         if !original_in_chat && key_lower == "quality" {
            kept.push("quality=lossless".to_owned());
            has_quality = true;
            continue;
         }
         if !original_in_chat && key_lower == "format" {
            if is_gif {
               kept.push(pair.to_owned());
            } else {
               kept.push("format=webp".to_owned());
            }
            has_format = true;
            continue;
         }
         kept.push(pair.to_owned());
      }
   }

   if !original_in_chat {
      if !has_format && !is_gif && parts.host_lower.starts_with("media.") {
         kept.push("format=webp".to_owned());
      }
      if !has_quality {
         kept.push("quality=lossless".to_owned());
      }
   }

   let new_query = if kept.is_empty() {
      None
   } else {
      Some(kept.join("&"))
   };
   let rebuilt = rebuild_url(
      "https",
      authority,
      parts.path,
      new_query.as_deref(),
      parts.fragment,
   );
   (rebuilt != url).then_some(rebuilt)
}

impl Plugin for FixImagesQuality {
   type Settings = FixImagesQualitySettings;

   fn manifest() -> PluginManifest {
      FixImagesQuality::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for FixImagesQuality {
   fn manifest_v2() -> PluginManifestV2 {
      FixImagesQuality::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.original_in_chat = cx.settings().original_images_in_chat;
      cx.policy()
         .set_client_ui_policy(POLICY_LOSSLESS_PREVIEWS, None, None)?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.original_in_chat = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if self.enabled {
         self.original_in_chat = cx.settings().original_images_in_chat;
      }
   }

   // Only `proxy_url` is touched: `content`, attachment `url`, and `embed.url`
   // remain unchanged so links people open and copy stay as sent.
   fn on_incoming_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled || !payload_json.contains("proxy_url") {
         return Verdict::Pass;
      }
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      let original_in_chat = self.original_in_chat;
      let mut changed = false;

      if let Some(attachments) = msg.get_mut("attachments").and_then(Value::as_array_mut) {
         for att in attachments {
            let Some(obj) = att.as_object_mut() else {
               continue;
            };
            let is_img_type = obj
               .get("content_type")
               .and_then(Value::as_str)
               .is_some_and(|ct| ct.starts_with("image/"));
            let url_looks_img = obj
               .get("url")
               .and_then(Value::as_str)
               .and_then(parse_http_url)
               .is_some_and(|p| is_image_path(p.path));
            if !is_img_type && !url_looks_img {
               continue;
            }
            let original = loads_original(obj, original_in_chat);
            if mutate_json_string_field(obj, "proxy_url", |u| rewrite_image_url(u, original)) {
               changed = true;
            }
         }
      }

      if let Some(embeds) = msg.get_mut("embeds").and_then(Value::as_array_mut) {
         for embed in embeds {
            let Some(obj) = embed.as_object_mut() else {
               continue;
            };
            for sub_key in ["image", "thumbnail"] {
               if let Some(sub) = obj.get_mut(sub_key).and_then(Value::as_object_mut) {
                  let original = loads_original(sub, original_in_chat);
                  if mutate_json_string_field(sub, "proxy_url", |u| rewrite_image_url(u, original))
                  {
                     changed = true;
                  }
               }
            }
         }
      }

      if changed {
         serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
      } else {
         Verdict::Pass
      }
   }
}

#[cfg(test)] mod tests;
