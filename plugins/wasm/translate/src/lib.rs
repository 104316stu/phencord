//! WASM `@0.2.0` port of `Translate` (`translate`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod api;
pub mod parse;
pub mod settings;

use std::collections::BTreeMap;

use api::{
   TranslateService,
   build_translate_request,
   parse_translate_response,
};
use parse::{
   MAX_MSG_CACHE,
   MAX_TRANSLATION_CACHE,
   ancestor_message_id,
   is_snowflake,
   parse_message_payload,
   sanitize_text,
   text_pieces,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   CxV2,
   DynamicMenuItem,
   HostError,
   HttpResponseEvent,
   MenuKind,
   MenuTarget,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   ToastKind,
   UiActionEvent,
   UiBoxSpec,
   UiButtonSpec,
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
   Verdict,
};
pub use settings::TranslateSettings;

const MAX_IN_FLIGHT_HTTP: usize = 2;
/// Place of the chat bar in [`translate_ui_targets`].
const CHAT_BAR_TARGET: u16 = 0;
const MESSAGE_TARGET: u16 = 1;
const MESSAGE_BAR_TARGET: u16 = 2;
const CHAT_BAR_ACTION: &str = "translate.chatbar";
/// The button while auto translate is on, Discord's `--green-360`.
const AUTO_ON_RGBA: u32 = 0x23A5_5AFF;
const TRANSLATE_ACTION: &str = "translate.message";
const DISMISS_ACTION: &str = "translate.dismiss";
const MENU_TRANSLATE_ID: &str = "translate.msg";
const MENU_DISMISS_ID: &str = "translate.dismiss";
const RATE_LIMIT_BACKOFF_MS: u64 = 15_000;

#[derive(Clone, Debug)]
struct CachedTranslation {
   text:            String,
   detected_source: Option<String>,
}

#[derive(Clone, Debug)]
struct PendingFetch {
   msg_id:  String,
   service: TranslateService,
}

/// Verified UI targets for `Translate` (single flat list, zero nested
/// duplicates).
pub fn translate_ui_targets() -> Vec<UiTarget> {
   vec![
      // The row of buttons in the chat bar has no name of its own.
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Id("emoji-tooltip".to_owned()),
         depth: 1,
      }),
      // The message that a text is in, for the translation at its end.
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::IdOrAutomationPrefix("message-content-".to_owned()),
         depth: 1,
      }),
      // The bar over a message; each of its buttons has an element of its own.
      UiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::IdOrAutomation("bar-text-{}-{}".to_owned()),
         depth: 2,
      }),
   ]
}

#[phencord_sdk::plugin_v2(
    id = "translate",
    name = "Translate",
    description = "Translate messages with Google Translate, DeepL or Kagi.",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, IncomingMessage, Notifications, UiSurface, DynamicTheme, Time],
    needs_v2 = [HttpFetch, ContextMenus, UiTapLayout],
    hooks = [OutgoingMessage, IncomingMessage, UiLayout, UiAction, MenuContributor, AsyncCallbacks, HttpResponse],
)]
#[derive(Debug)]
pub struct Translate {
   enabled:          bool,
   msg_texts:        BoundedCache<String>,
   translations:     BoundedCache<CachedTranslation>,
   pending_http:     BTreeMap<u64, PendingFetch>,
   backoff_until_ms: Option<u64>,
}

impl Default for Translate {
   fn default() -> Self {
      Self {
         enabled:          false,
         msg_texts:        BoundedCache::new(MAX_MSG_CACHE),
         translations:     BoundedCache::new(MAX_TRANSLATION_CACHE),
         pending_http:     BTreeMap::new(),
         backoff_until_ms: None,
      }
   }
}

impl Translate {
   pub fn cached_translation(&self, msg_id: &str) -> Option<&str> {
      self.translations.get(msg_id).map(|c| c.text.as_str())
   }

   pub fn auto_translate_active(&self, settings: &TranslateSettings) -> bool {
      settings.auto_translate
   }

   fn dispatch_fetch(
      &mut self,
      cx: &mut CxV2<'_, TranslateSettings>,
      text: &str,
      msg_id: &str,
      src_lang: &str,
      dst_lang: &str,
   ) {
      let now_ms = cx.time().now_ms().unwrap_or(0);
      if self.backoff_until_ms.is_some_and(|until| now_ms < until) {
         return;
      }
      if self.pending_http.len() >= MAX_IN_FLIGHT_HTTP {
         return;
      }
      let settings = cx.settings().clone();
      let service = TranslateService::from_setting(&settings.service);
      let req = match build_translate_request(&settings, text, src_lang, dst_lang) {
         Ok(req) => req,
         Err(msg) => {
            let _ = cx.system().show_typed_toast(msg, ToastKind::Warning);
            return;
         },
      };
      if !cx.http().is_allowed_http_url(&req.url) {
         return;
      }
      match cx.http().http_fetch(&req) {
         Ok(req_id) => {
            self.pending_http.insert(req_id, PendingFetch {
               msg_id: msg_id.to_owned(),
               service,
            });
         },
         Err(HostError::LimitExceeded) => {
            self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
         },
         Err(_) => {
            cx.log().warn("translate request failed to queue");
         },
      }
   }

   fn translate_message(&mut self, cx: &mut CxV2<'_, TranslateSettings>, msg_id: &str) {
      let Some(text) = self.msg_texts.get(msg_id).cloned() else {
         return;
      };
      let settings = cx.settings().clone();
      self.dispatch_fetch(
         cx,
         &text,
         msg_id,
         &settings.received_input,
         &settings.received_output,
      );
   }

   /// The button in the bar over a message that has text.
   fn message_bar_button(&self, node: &UiNodeSnapshot) -> Option<UiOp> {
      let msg_id = ancestor_message_id(&node.ancestors)?;
      if !self.msg_texts.contains_key(&msg_id) {
         return None;
      }
      Some(UiOp::InsertElement(UiInsert {
         index:   node.child_count.saturating_sub(1),
         element: UiElement::Leaf(UiLeafElement::IconButton(UiIconButtonSpec {
            action_id:    TRANSLATE_ACTION.to_owned(),
            icon_name:    "Language".to_owned(),
            tooltip:      Some("Translate".to_owned()),
            target_id:    Some(msg_id),
            payload_json: None,
            color:        Some(UiColor::SemanticToken("icon-default".to_owned())),
            active:       false,
         })),
      }))
   }

   /// Phencord opens the translate window on a click, and turns auto translate
   /// on or off on one with Shift or the right button.
   fn build_chat_bar_button(&self, settings: &TranslateSettings) -> UiOp {
      let auto_on = self.auto_translate_active(settings);
      let color = if auto_on {
         UiColor::Rgba(AUTO_ON_RGBA)
      } else {
         UiColor::SemanticToken("icon-default".to_owned())
      };
      UiOp::InsertElement(UiInsert {
         index:   0,
         // As wide as Discord's own buttons.
         element: UiElement::Row(UiBoxSpec {
            gap_px:     None,
            padding_px: Some(2.0),
            children:   vec![UiLeafElement::IconButton(UiIconButtonSpec {
               action_id:    CHAT_BAR_ACTION.to_owned(),
               icon_name:    "Language".to_owned(),
               tooltip:      Some("Open Translate Modal".to_owned()),
               target_id:    None,
               payload_json: None,
               color:        Some(color),
               active:       auto_on,
            })],
         }),
      })
   }
}

impl Plugin for Translate {
   type Settings = TranslateSettings;

   fn manifest() -> PluginManifest {
      Translate::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }

   fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
   }
}

impl PluginV2 for Translate {
   fn manifest_v2() -> PluginManifestV2 {
      Translate::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.backoff_until_ms = None;
      cx.ui_tap()
         .register_menu_contributor(&[MenuKind::Message])?;
      cx.ui_tap().set_ui_targets(&translate_ui_targets())?;
      let _ = cx
         .ui()
         .set_css(".vc-translate-chip { font-size: 12px; opacity: 0.9; }");
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let ids: Vec<u64> = self.pending_http.keys().copied().collect();
      for id in ids {
         let _ = cx.http().cancel_http(id);
      }
      self.pending_http.clear();
      self.msg_texts.clear();
      self.translations.clear();
      self.backoff_until_ms = None;
      let _ = cx.ui_tap().unregister_menu_contributors();
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui().clear_css();
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      // The button shows whether auto translate is on.
      let _ = cx.ui().request_refresh();
   }

   fn on_incoming_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      if let Some(msg) = parse_message_payload(payload_json) {
         if let Some(id) = msg.id.filter(|s| is_snowflake(s)) {
            if !msg.content.trim().is_empty() {
               self.msg_texts.insert(id, msg.content);
            }
         }
      }
      Verdict::Pass
   }

   /// Phencord translates sent messages itself, as a plugin cannot make them
   /// wait. Having this hook is what lets it see them.
   fn on_outgoing_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      _payload_json: &str,
   ) -> Verdict {
      Verdict::Pass
   }

   fn build_menu_items(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      if !self.enabled || target.kind != MenuKind::Message {
         return Vec::new();
      }
      let Some(msg_id) = target.message_id.as_deref().filter(|id| is_snowflake(id)) else {
         return Vec::new();
      };
      if self.translations.contains_key(msg_id) {
         return vec![DynamicMenuItem {
            item_id:  MENU_DISMISS_ID.to_owned(),
            label:    "Dismiss Translation".to_owned(),
            sublabel: None,
            danger:   false,
            disabled: false,
         }];
      }
      if self.msg_texts.contains_key(msg_id) {
         return vec![DynamicMenuItem {
            item_id:  MENU_TRANSLATE_ID.to_owned(),
            label:    "Translate".to_owned(),
            sublabel: None,
            danger:   false,
            disabled: false,
         }];
      }
      Vec::new()
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      if !self.enabled || target.kind != MenuKind::Message {
         return;
      }
      let Some(msg_id) = target.message_id.as_deref().filter(|id| is_snowflake(id)) else {
         return;
      };
      match item_id {
         MENU_DISMISS_ID => {
            self.translations.remove(msg_id);
            let _ = cx.ui().request_refresh();
         },
         MENU_TRANSLATE_ID => {
            self.translate_message(cx, msg_id);
         },
         _ => {},
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      if node.matched_target_idx == CHAT_BAR_TARGET {
         let settings = cx.settings().clone();
         return vec![self.build_chat_bar_button(&settings)];
      }
      if node.matched_target_idx == MESSAGE_BAR_TARGET {
         return self.message_bar_button(node).into_iter().collect();
      }
      if node.matched_target_idx != MESSAGE_TARGET {
         return Vec::new();
      }
      let Some(msg_id) = ancestor_message_id(&node.ancestors) else {
         return Vec::new();
      };
      let Some(cached) = self.translations.get(&msg_id) else {
         return Vec::new();
      };
      let text = |text: &str| {
         UiLeafElement::Text(UiTextSpec {
            text:         text.to_owned(),
            color:        None,
            font_size_px: None,
            bold:         false,
            tooltip:      None,
         })
      };
      // Phencord lays these out: the translation, its language, and what
      // dismisses it.
      let translation = sanitize_text(&cached.text, true);
      let mut children: Vec<_> = text_pieces(&translation).map(text).collect();
      children.push(text(cached.detected_source.as_deref().unwrap_or("auto")));
      children.push(UiLeafElement::Button(UiButtonSpec {
         action_id:    DISMISS_ACTION.to_owned(),
         label:        "Dismiss".to_owned(),
         tooltip:      None,
         target_id:    Some(msg_id),
         payload_json: None,
      }));
      vec![UiOp::InsertElement(UiInsert {
         index:   node.child_count,
         element: UiElement::Column(UiBoxSpec {
            gap_px: None,
            padding_px: None,
            children,
         }),
      })]
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled {
         return;
      }
      match action.action_id.as_str() {
         TRANSLATE_ACTION => {
            if let Some(msg_id) = action.target_id.as_deref() {
               self.translate_message(cx, msg_id);
            }
         },
         DISMISS_ACTION => {
            if let Some(msg_id) = action.target_id.as_deref() {
               self.translations.remove(msg_id);
               let _ = cx.ui().request_refresh();
            }
         },
         _ => {},
      }
   }

   fn on_http_response(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &HttpResponseEvent) {
      let Some(pending) = self.pending_http.remove(&ev.req_id) else {
         return;
      };
      if !self.enabled {
         return;
      }
      if ev.status == 429 || matches!(ev.error, Some(HostError::LimitExceeded)) {
         let now_ms = cx.time().now_ms().unwrap_or(0);
         self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
         return;
      }
      if ev.error.is_some() || !(200..300).contains(&ev.status) {
         let _ = cx
            .system()
            .show_typed_toast("Translation failed", ToastKind::Failure);
         return;
      }
      let Some(parsed) = parse_translate_response(pending.service, &ev.body) else {
         return;
      };
      self.translations.insert(pending.msg_id, CachedTranslation {
         text:            parsed.text,
         detected_source: parsed.detected_source,
      });
      let _ = cx.ui().request_refresh();
   }
}

#[cfg(test)] mod tests;
