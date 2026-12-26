//! `gifPaste` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

#[cfg(test)] mod tests;

use phencord_sdk::{
   Cx,
   CxV2,
   NoSettings,
   PickerSendEvent,
   PickerVerdict,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
};

const MAX_GIF_URL_BYTES: usize = 4096;

/// Validates a GIF picker URL and returns the trimmed link when safe to insert
/// into the composer.
pub fn validate_gif_url(url: &str) -> Option<&str> {
   let trimmed = url.trim();
   if trimmed.is_empty()
      || trimmed.len() > MAX_GIF_URL_BYTES
      || trimmed.chars().any(char::is_control)
      || !(trimmed.starts_with("http://") || trimmed.starts_with("https://"))
   {
      return None;
   }
   Some(trimmed)
}

/// Inserts selected GIF picker links into the chat composer instead of sending
/// immediately.
#[phencord_sdk::plugin_v2(
    id = "gifPaste",
    name = "GifPaste",
    description = "Puts a chosen GIF's link in the message box so you can add text",
    authors = ["aerosstube"],
    tags = ["Media", "Chat"],
    needs_v2 = [PickerSend],
    hooks = [PickerSend],
)]
#[derive(Default)]
pub struct GifPastePlugin {
   active: bool,
}

impl GifPastePlugin {
   /// Returns whether this plugin instance is currently active.
   pub fn is_active(&self) -> bool {
      self.active
   }
}

impl Plugin for GifPastePlugin {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      GifPastePlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for GifPastePlugin {
   fn manifest_v2() -> PluginManifestV2 {
      GifPastePlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.composer().set_picker_send_policy(true, false)?;
      self.active = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.active = false;
      let _ = cx.composer().set_picker_send_policy(false, false);
   }

   fn on_picker_send(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      ev: &PickerSendEvent,
   ) -> PickerVerdict {
      match ev {
         PickerSendEvent::GifUrl(url) => {
            match validate_gif_url(url) {
               // What is typed next must not become a part of the link.
               Some(trimmed) => PickerVerdict::InsertIntoComposer(format!("{trimmed} ")),
               None => PickerVerdict::Pass,
            }
         },
         PickerSendEvent::StickerId(_) => PickerVerdict::Pass,
      }
   }
}
