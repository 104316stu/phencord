//! WASM `@0.2.0` port of `HideMedia` (`hideAttachments`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashMap,
   HashSet,
   VecDeque,
};

use phencord_sdk::{
   Cx,
   CxV2,
   NoSettings,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   UiActionEvent,
   UiAncestorInfo,
   UiColor,
   UiElement,
   UiIconButtonSpec,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
};
use serde::Deserialize;

pub const MAX_HIDDEN: usize = 2048;
pub const MAX_WITH_MEDIA: usize = 4096;
/// Views remembered per message; the bar, its row and a few embeds fit.
const MAX_VIEWS: usize = 8;
pub const STORE_KEY: &str = "hidden_ids";
pub const ACTION_TOGGLE_HIDE: &str = "toggle_hide_media";

pub const TARGET_HOVER_BAR: u16 = 0;
pub const TARGET_STICKER: u16 = 7;
pub const TARGET_EMBED: u16 = 4;
pub const TARGET_MOSAIC: u16 = 8;

/// An embed with a frame of its own; GIFs and players have other ids.
const EMBED_ARTICLE: &str = "embed-article-";
/// The box around an embed that plays something, such as a YouTube video.
const EMBED_BOX: &str = "el";

const MESSAGE_PREFIXES: &[&str] = &[
   "message-row-",
   "message-header-",
   "message-author-",
   "message-content-",
   "chat-row-",
];

/// Verified `2.0.101686`-compatible targets for message hover bar and media
/// elements.
pub fn hide_attachments_targets() -> Vec<UiTarget> {
   vec![
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::IdOrAutomation("bar-text-{}-{}".to_owned()),
         // The bar; each button has an element of its own.
         depth: 2,
      }),
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Id("{}-img".to_owned()),
         depth: 1,
      }),
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Id("mh-upper".to_owned()),
         depth: 2,
      }),
      UiTarget::Leaf(UiLeafTarget::Id("{}-tile".to_owned())),
      // `embed-article-`, `embed-frame-`, `embed-player-`, `embed-components-`
      // and the plain `embed-<message>-<n>`.
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("embed-".to_owned())),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("chat-row-".to_owned())),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
         "voice-message-{}-{}-{}".to_owned(),
      )),
      UiTarget::Leaf(UiLeafTarget::Id("{}-{}".to_owned())),
      // Pictures and videos since `2.0.101989`.
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
         "MessageMediaMosaic.module__visualMediaItemContainer".to_owned(),
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("gifv-".to_owned())),
   ]
}

fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
   let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
   if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   head.parse::<u64>().ok().filter(|&n| n != 0)
}

pub fn ancestor_message_id(ancestors: &[UiAncestorInfo]) -> Option<u64> {
   for anc in ancestors {
      for field in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
         .into_iter()
         .flatten()
      {
         for prefix in MESSAGE_PREFIXES {
            if let Some(id) = parse_prefixed_u64(field, prefix) {
               return Some(id);
            }
         }
      }
      if anc.id_name.as_deref() == Some("msg") {
         if let Some(id) = anc.id_number.filter(|&n| n != 0) {
            return Some(id);
         }
      }
   }
   None
}

fn node_message_id(node: &UiNodeSnapshot) -> Option<u64> {
   ancestor_message_id(&node.ancestors).or_else(|| {
      [node.id_name.as_deref(), node.automation_id.as_deref()]
         .into_iter()
         .flatten()
         .find_map(|field| {
            parse_prefixed_u64(field, "chat-row-")
               .or_else(|| parse_prefixed_u64(field, "embed-article-"))
         })
   })
}

fn has_message_text_ancestor(ancestors: &[UiAncestorInfo]) -> bool {
   ancestors.iter().any(|anc| {
      anc.id_name
         .as_deref()
         .is_some_and(|s| s.starts_with("message-content-"))
         || anc
            .automation_id
            .as_deref()
            .is_some_and(|s| s.starts_with("message-content-"))
   })
}

pub fn insert_bounded(ids: &mut BTreeSet<u64>, id: u64) {
   ids.insert(id);
   while ids.len() > MAX_HIDDEN {
      ids.pop_first();
   }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoreFormat {
   Array(Vec<serde_json::Value>),
   Object {
      #[serde(default)]
      hidden_ids: Vec<serde_json::Value>,
   },
}

/// Parses hidden message IDs from either a JSON array or `{ "hidden_ids": [...]
/// }`. Ignores non-string entries and legacy `revealed_ids`.
pub fn parse_store(raw: &str) -> BTreeSet<u64> {
   let mut ids = BTreeSet::new();
   let Ok(parsed) = serde_json::from_str::<StoreFormat>(raw) else {
      return ids;
   };
   let entries = match parsed {
      StoreFormat::Array(list) => list,
      StoreFormat::Object { hidden_ids } => hidden_ids,
   };
   for v in entries {
      if let Some(id) = v
         .as_str()
         .and_then(|s| s.parse::<u64>().ok())
         .filter(|&n| n != 0)
      {
         insert_bounded(&mut ids, id);
      }
   }
   ids
}

pub fn serialize_store(ids: &BTreeSet<u64>) -> String {
   let list: Vec<String> = ids.iter().map(u64::to_string).collect();
   serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_owned())
}

/// Whether an element found for `target_idx` is media of its message.
pub fn is_media(target_idx: u16, label: Option<&str>, in_text: bool) -> bool {
   !(target_idx == TARGET_STICKER && label.is_none_or(str::is_empty)) && !in_text
}

/// Hover-bar button for `msg`; `None` when there is nothing to hide or show.
pub fn bar_button(msg: u64, hidden: bool, has_media: bool) -> Option<UiElement> {
   if !hidden && !has_media {
      return None;
   }
   let (icon_name, tooltip) = if hidden {
      ("Eye", "Show Media")
   } else {
      ("EyeSlash", "Hide Media")
   };
   Some(UiElement::Leaf(UiLeafElement::IconButton(
      UiIconButtonSpec {
         action_id:    ACTION_TOGGLE_HIDE.to_owned(),
         icon_name:    icon_name.to_owned(),
         tooltip:      Some(tooltip.to_owned()),
         target_id:    Some(msg.to_string()),
         payload_json: None,
         color:        Some(UiColor::SemanticToken("icon-default".to_owned())),
         active:       hidden,
      },
   )))
}

#[phencord_sdk::plugin_v2(
    id = "hideAttachments",
    name = "HideMedia",
    description = "Hide attachments and embeds for individual messages via hover button",
    authors = ["aerosstube"],
    tags = ["Chat", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [LocalStore, UiSurface],
    needs_v2 = [UiTapLayout],
    hooks = [UiLayout, UiAction],
)]
#[derive(Debug, Default)]
pub struct HideAttachments {
   views:            HashMap<u64, MessageViews>,
   enabled:          bool,
   hydrated:         bool,
   hidden_ids:       BTreeSet<u64>,
   with_media:       HashSet<u64>,
   with_media_order: VecDeque<u64>,
   /// The element of a hidden message that says so, by its id.
   notices:          HashMap<u64, String>,
   kinds:            BTreeSet<String>,
}

/// The views that draw a message, for laying out only these after a click.
#[derive(Debug, Default)]
struct MessageViews {
   /// The newest last.
   ids:     Vec<u64>,
   /// Some media of the message is among them.
   media:   bool,
   /// Some media of the message is in no known view.
   unknown: bool,
}

impl HideAttachments {
   pub fn is_hidden(&self, msg: u64) -> bool {
      self.hidden_ids.contains(&msg)
   }

   pub fn has_media(&self, msg: u64) -> bool {
      self.with_media.contains(&msg)
   }

   pub fn toggle_id(&mut self, msg: u64) -> String {
      if !self.hidden_ids.remove(&msg) {
         insert_bounded(&mut self.hidden_ids, msg);
      }
      self.notices.remove(&msg);
      serialize_store(&self.hidden_ids)
   }

   fn hydrate_from_store(&mut self, store_get: impl FnOnce(&str) -> Option<String>) {
      if self.hydrated {
         return;
      }
      if let Some(raw) = store_get(STORE_KEY) {
         self.hidden_ids = parse_store(&raw);
      }
      self.hydrated = true;
   }

   fn note_media(&mut self, msg: u64) {
      if self.with_media.insert(msg) {
         self.with_media_order.push_back(msg);
         if self.with_media_order.len() > MAX_WITH_MEDIA {
            if let Some(old) = self.with_media_order.pop_front() {
               self.with_media.remove(&old);
            }
         }
      }
   }

   fn note_view(&mut self, msg: u64, view: Option<u64>, media: bool) {
      if self.views.len() >= MAX_WITH_MEDIA && !self.views.contains_key(&msg) {
         self.views.clear();
      }
      let views = self.views.entry(msg).or_default();
      let Some(view) = view else {
         views.unknown |= media;
         return;
      };
      views.media |= media;
      if views.ids.last() != Some(&view) {
         views.ids.retain(|&id| id != view);
         if views.ids.len() >= MAX_VIEWS {
            views.ids.remove(0);
         }
         views.ids.push(view);
      }
   }

   /// Lays out what draws `msg`: only its own views, which is much quicker than
   /// the whole window, or that when they are not all known.
   fn redraw(&self, cx: &mut CxV2<'_, NoSettings>, msg: u64) {
      let views = self
         .views
         .get(&msg)
         .filter(|views| views.media && !views.unknown);
      let done = views.is_some_and(|views| {
         views
            .ids
            .iter()
            .all(|&id| cx.ui_tap().notify_view(id).is_ok())
      });
      if !done {
         let _ = cx.with_v1(|cx| cx.ui().request_refresh());
      }
   }

   /// Logs each kind of element that was hidden once, without its numbers.
   fn log_kind(&mut self, cx: &mut CxV2<'_, NoSettings>, node: &UiNodeSnapshot) {
      let name = node.id_name.as_deref().or(node.automation_id.as_deref());
      let kind: String = name
         .unwrap_or("unnamed")
         .chars()
         .filter(|c| !c.is_ascii_digit())
         .take(48)
         .collect();
      if self.kinds.len() < 32 && !self.kinds.contains(&kind) {
         cx.log().info(&format!("hiding {kind}"));
         self.kinds.insert(kind);
      }
   }

   /// Whether `node` is the one element of the message to say "Media Hidden".
   fn says_hidden(&mut self, msg: u64, node: &UiNodeSnapshot) -> bool {
      let name = match (node.matched_target_idx, node.id_name.as_deref()) {
         (TARGET_MOSAIC, _) => "mosaic".to_owned(),
         (TARGET_EMBED, Some(id)) if id.starts_with(EMBED_ARTICLE) => id.to_owned(),
         (TARGET_EMBED, Some(EMBED_BOX)) => format!("{EMBED_BOX}-{}", node.id_number.unwrap_or(0)),
         _ => return false,
      };
      if self.notices.len() > MAX_HIDDEN {
         self.notices.clear();
      }
      self.notices.entry(msg).or_insert_with(|| name.clone()) == &name
   }

   pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.hydrate_from_store(|k| cx.store().get(k).ok().flatten());
      cx.ui_tap().set_ui_targets(&hide_attachments_targets())?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
      self.enabled = false;
      self.hidden_ids.clear();
      self.hydrated = false;
      self.with_media.clear();
      self.with_media_order.clear();
      self.notices.clear();
      self.views.clear();
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }
}

impl Plugin for HideAttachments {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      HideAttachments::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for HideAttachments {
   fn manifest_v2() -> PluginManifestV2 {
      HideAttachments::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled || action.action_id != ACTION_TOGGLE_HIDE {
         return;
      }
      let Some(msg) = action
         .target_id
         .as_deref()
         .and_then(|s| s.parse::<u64>().ok())
         .filter(|&n| n != 0)
      else {
         return;
      };
      self.hydrate_from_store(|k| cx.store().get(k).ok().flatten());
      let serialized = self.toggle_id(msg);
      self.redraw(cx, msg);
      let _ = cx.store().set(STORE_KEY, &serialized);
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let Some(msg) = node_message_id(node) else {
         return Vec::new();
      };
      if node.matched_target_idx == TARGET_HOVER_BAR {
         self.note_view(msg, node.view_id, false);
         return bar_button(msg, self.is_hidden(msg), self.has_media(msg))
            .map(|element| {
               vec![UiOp::InsertElement(UiInsert {
                  index: node.child_count.saturating_sub(1),
                  element,
               })]
            })
            .unwrap_or_default();
      }
      if !is_media(
         node.matched_target_idx,
         node.label.as_deref(),
         has_message_text_ancestor(&node.ancestors),
      ) {
         return Vec::new();
      }
      self.note_media(msg);
      self.note_view(msg, node.view_id, true);
      if self.is_hidden(msg) {
         self.log_kind(cx, node);
         let is_box = node.matched_target_idx == TARGET_EMBED
            && node.id_name.as_deref() == Some(EMBED_BOX);
         if (node.child_count == 1 || is_box) && self.says_hidden(msg, node) {
            let mut ops: Vec<UiOp> = (0..node.child_count)
               .rev()
               .map(UiOp::RemoveChild)
               .collect();
            ops.push(UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
               UiTextSpec {
                  text:         "Media Hidden".to_owned(),
                  color:        Some(UiColor::SemanticToken("text-muted".to_owned())),
                  font_size_px: Some(16.0),
                  bold:         false,
                  tooltip:      None,
               },
            ))));
            return ops;
         }
         vec![UiOp::Hide]
      } else {
         Vec::new()
      }
   }
}

#[cfg(test)] mod tests;
