//! WASM `@0.2.0` port of `ImageFilename` (`imageFilename`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod decode;

pub use cache::{
   MAX_CACHED_MESSAGES,
   MAX_LABEL_BYTES,
   MAX_MEDIA_PER_MSG,
   MediaEntry,
   format_media_label,
   sanitize_filename,
   sanitize_url,
};
use cache::{
   MediaCache,
   ancestor_message_id,
   clamp_utf8,
};
use decode::MessagePayload;
use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   Settings,
   UiBoxSpec,
   UiColor,
   UiElement,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
   Verdict,
};

const TARGET_ATTACHMENTS: u16 = 0;
const TARGET_MESSAGE: u16 = 1;
/// As much as the host takes in one text.
const MAX_LINE_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct ImageFilenameSettings {
   #[setting(
      key = "showFullUrl",
      label = "Show Full Url",
      description = "Show the full link instead of the file name. GIFs always show the link.",
      default = false
   )]
   pub show_full_url: bool,
}

/// The box around the pictures of a message, and the message itself for the
/// pictures behind links, which have no box with a name.
pub fn image_filename_targets() -> Vec<UiTarget> {
   vec![
      UiTarget::Leaf(UiLeafTarget::AutomationPrefix(
         "MessageMediaMosaic.module__visualMediaItemContainer".to_owned(),
      )),
      UiTarget::Leaf(UiLeafTarget::Id("{}/reveal".to_owned())),
   ]
}

/// Whether `node` holds the parts of a message, one below the other.
fn is_message(node: &UiNodeSnapshot) -> bool {
   node
      .ancestors
      .first()
      .and_then(|around| around.id_name.as_deref())
      .is_some_and(|name| name.starts_with("chat-visit-"))
}

/// The caption for the pictures: their names in one line, every link in a line
/// of its own.
fn caption<'a>(entries: impl Iterator<Item = &'a MediaEntry>, full_url: bool) -> Option<UiElement> {
   let mut names = String::new();
   let mut links = Vec::new();
   for entry in entries {
      let label = format_media_label(entry, full_url);
      if entry.is_gif || full_url {
         links.push(label);
         continue;
      }
      if !names.is_empty() {
         names.push_str(", ");
      }
      names.push_str(&label);
   }
   let lines: Vec<UiLeafElement> = Some(names)
      .filter(|names| !names.is_empty())
      .into_iter()
      .chain(links)
      .map(|text| {
         UiLeafElement::Text(UiTextSpec {
            text:         clamp_utf8(&text, MAX_LINE_BYTES),
            color:        Some(UiColor::SemanticToken("muted".to_owned())),
            font_size_px: Some(12.0),
            bold:         false,
            tooltip:      None,
         })
      })
      .collect();
   (!lines.is_empty()).then_some(UiElement::Column(UiBoxSpec {
      gap_px:     None,
      padding_px: None,
      children:   lines,
   }))
}

#[phencord_sdk::plugin_v2(
    id = "imageFilename",
    name = "ImageFilename",
    description = "Writes the file name, or the full link, below pictures and GIFs in chat",
    authors = ["aerosstube"],
    tags = ["Media", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage],
    needs_v2 = [UiTapLayout],
    hooks = [IncomingMessage, UiLayout],
)]
#[derive(Debug, Default)]
pub struct ImageFilename {
   enabled: bool,
   cache:   MediaCache,
}

impl ImageFilename {
   pub fn cached_count(&self) -> usize {
      self.cache.len()
   }

   pub fn cached_media(&self, msg_id: u64) -> Option<&[MediaEntry]> {
      self.cache.get(msg_id)
   }

   pub fn apply_enable(
      &mut self,
      cx: &mut CxV2<'_, ImageFilenameSettings>,
   ) -> Result<(), PluginError> {
      self.enabled = true;
      cx.ui_tap().set_ui_targets(&image_filename_targets())?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, ImageFilenameSettings>) {
      self.enabled = false;
      self.cache.clear();
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }
}

impl Plugin for ImageFilename {
   type Settings = ImageFilenameSettings;

   fn manifest() -> PluginManifest {
      ImageFilename::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ImageFilename {
   fn manifest_v2() -> PluginManifestV2 {
      ImageFilename::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_incoming_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if self.enabled {
         if let Ok(msg) = serde_json::from_str::<MessagePayload>(payload_json) {
            self.cache.ingest_message(&msg);
         }
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      let embeds = match node.matched_target_idx {
         TARGET_ATTACHMENTS => false,
         TARGET_MESSAGE if is_message(node) => true,
         _ => return Vec::new(),
      };
      let entries = ancestor_message_id(&node.ancestors).and_then(|id| self.cache.get(id));
      let Some(entries) = entries.filter(|_| self.enabled) else {
         return Vec::new();
      };
      let wanted = entries.iter().filter(|e| e.is_embed == embeds);
      let Some(element) = caption(wanted, cx.settings().show_full_url) else {
         return Vec::new();
      };
      if embeds {
         // The last part are the reactions.
         return vec![UiOp::InsertElement(UiInsert {
            index: node.child_count.saturating_sub(1),
            element,
         })];
      }
      vec![UiOp::PushElement(element)]
   }
}

#[cfg(test)] mod tests;
