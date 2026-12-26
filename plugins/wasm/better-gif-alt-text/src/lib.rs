//! WASM port of `BetterGifAltText` (`betterGifAltText`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod captions;
mod gif;

use captions::Captions;
pub use gif::derive_gif_alt_text;
use gif::{
   is_generic_gif_description,
   is_gif_attachment,
   is_gif_embed,
};
use phencord_sdk::{
   Cx,
   CxV2,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   UiLeafTarget,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
};
use serde_json::Value;

#[phencord_sdk::plugin_v2(
    id = "betterGifAltText",
    name = "BetterGifAltText",
    description = "Gives GIFs a description made from their file name or link",
    authors = ["aerosstube"],
    tags = ["Media", "Accessibility", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage],
    needs_v2 = [UiTapText],
    hooks = [IncomingMessage, UiText],
)]
#[derive(Debug, Default)]
pub struct BetterGifAltText {
   enabled:  bool,
   captions: Captions,
}

fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
   haystack
      .windows(needle_lower.len())
      .any(|w| w.eq_ignore_ascii_case(needle_lower))
}

fn may_contain_gif(payload_json: &str) -> bool {
   if !payload_json.contains("attachments") && !payload_json.contains("embeds") {
      return false;
   }
   let bytes = payload_json.as_bytes();
   contains_ascii_ci(bytes, b"gif")
      || contains_ascii_ci(bytes, b"tenor.com")
      || contains_ascii_ci(bytes, b"giphy.com")
      || contains_ascii_ci(bytes, b"klipy.com")
}

fn message_id(msg: &Value) -> Option<u64> {
   msg.get("id").and_then(|id| {
      id.as_u64()
         .or_else(|| id.as_str().and_then(|id| id.parse().ok()))
   })
}

impl Plugin for BetterGifAltText {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      BetterGifAltText::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for BetterGifAltText {
   fn manifest_v2() -> PluginManifestV2 {
      BetterGifAltText::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      // Where Phencord cannot change texts, the badges still work.
      let _ = cx
         .ui_tap()
         .set_ui_text_scopes(&[UiTarget::Leaf(UiLeafTarget::Id("{}/reveal".to_owned()))]);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.captions.clear();
      let _ = cx.ui_tap().set_ui_text_scopes(&[]);
   }

   fn on_ui_text(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      snap: &UiTextSnapshot,
   ) -> Vec<UiTextOp> {
      if !self.enabled {
         return Vec::new();
      }
      let caption = self.captions.caption(snap);
      caption.map(UiTextOp::SetText).into_iter().collect()
   }

   fn on_incoming_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      if !may_contain_gif(payload_json) {
         if !self.captions.is_empty() && payload_json.contains("\"embeds\"") {
            if let Ok(msg) = serde_json::from_str::<Value>(payload_json) {
               if msg.get("embeds").and_then(Value::as_array).is_some() {
                  if let Some(id) = message_id(&msg) {
                     self.captions.learn(id, Vec::new());
                  }
               }
            }
         }
         return Verdict::Pass;
      }
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      let mut modified = false;
      let mut captions = Vec::new();

      if let Some(attachments) = msg.get_mut("attachments").and_then(Value::as_array_mut) {
         for att in attachments {
            let Some(att_obj) = att.as_object_mut() else {
               continue;
            };
            if !is_gif_attachment(att_obj) {
               continue;
            }
            let existing = att_obj.get("description").and_then(Value::as_str);
            if !is_generic_gif_description(existing) {
               continue;
            }
            let alt = att_obj
               .get("filename")
               .and_then(Value::as_str)
               .and_then(derive_gif_alt_text)
               .or_else(|| {
                  att_obj
                     .get("url")
                     .and_then(Value::as_str)
                     .and_then(derive_gif_alt_text)
               })
               .or_else(|| {
                  att_obj
                     .get("proxy_url")
                     .and_then(Value::as_str)
                     .and_then(derive_gif_alt_text)
               });
            if let Some(alt_text) = alt {
               att_obj.insert("description".to_owned(), Value::String(alt_text));
               modified = true;
            }
         }
      }

      if let Some(embeds) = msg.get_mut("embeds").and_then(Value::as_array_mut) {
         for embed in embeds {
            let Some(embed_obj) = embed.as_object_mut() else {
               continue;
            };
            // Rich embeds render their own description; gifv media ALT reads
            // nested media descriptions.
            let rich = embed_obj.get("type").and_then(Value::as_str) == Some("rich");
            if rich || !is_gif_embed(embed_obj) {
               continue;
            }
            let candidate_urls = [
               embed_obj.get("url").and_then(Value::as_str),
               embed_obj
                  .get("image")
                  .and_then(|v| v.get("url"))
                  .and_then(Value::as_str),
               embed_obj
                  .get("thumbnail")
                  .and_then(|v| v.get("url"))
                  .and_then(Value::as_str),
               embed_obj
                  .get("video")
                  .and_then(|v| v.get("url"))
                  .and_then(Value::as_str),
            ];
            let alt = candidate_urls
               .into_iter()
               .flatten()
               .find_map(derive_gif_alt_text);
            if embed_obj.get("type").and_then(Value::as_str) == Some("gifv") {
               captions.push(alt.clone());
            }
            let Some(alt_text) = alt else {
               continue;
            };
            for key in ["video", "thumbnail", "image"] {
               let Some(media) = embed_obj.get_mut(key).and_then(Value::as_object_mut) else {
                  continue;
               };
               if is_generic_gif_description(media.get("description").and_then(Value::as_str)) {
                  media.insert("description".to_owned(), Value::String(alt_text.clone()));
                  modified = true;
               }
            }
         }
         if let Some(id) = message_id(&msg) {
            self.captions.learn(id, captions);
         }
      }

      if modified {
         serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
      } else {
         Verdict::Pass
      }
   }
}

#[cfg(test)] mod tests;
