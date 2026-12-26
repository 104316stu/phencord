//! WASM `@0.2.0` port of `ValidReply` (`validReply`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;

pub use cache::{
   BrokenRef,
   CachedMessage,
   ERROR_TTL_MS,
   MAX_CACHED_MESSAGES,
   MAX_IN_FLIGHT,
   NEGATIVE_TTL_MS,
   RATE_LIMIT_BACKOFF_MS,
   ReplyCache,
   is_valid_snowflake,
};
use cache::{
   PendingFetch,
   id_of,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   GetMessageRoute,
   HostError,
   NoSettings,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestResponse,
   RestRoute,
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
   helpers::was_read_before,
};
use serde_json::Value;

/// How many parts the line above a reply has when it only says that the
/// original could not be loaded: the bent line, that text and the room after
/// it.
const PARTS_WITHOUT_QUOTE: u32 = 3;

/// The line above a reply that quotes the original, by the bent line at its
/// start.
pub fn valid_reply_targets() -> Vec<UiTarget> {
   vec![UiTarget::ParentOf(ParentTarget {
      child: UiLeafTarget::IdOrAutomation("reply-glyph".to_owned()),
      depth: 1,
   })]
}

/// The message the line `node` stands above.
fn message_below(node: &UiNodeSnapshot) -> Option<u64> {
   node
      .ancestors
      .iter()
      .find(|a| a.id_name.as_deref() == Some("msg"))?
      .id_number
}

fn quote(msg: &CachedMessage) -> UiElement {
   let text = |text: &str, color: &str| {
      UiLeafElement::Text(UiTextSpec {
         text:         text.to_owned(),
         color:        Some(UiColor::SemanticToken(color.to_owned())),
         font_size_px: Some(14.0),
         bold:         false,
         tooltip:      None,
      })
   };
   UiElement::Row(UiBoxSpec {
      gap_px:     Some(4.0),
      padding_px: None,
      children:   vec![
         text(&msg.author_name, "muted"),
         text(&msg.snippet, "normal"),
      ],
   })
}

#[phencord_sdk::plugin_v2(
    id = "validReply",
    name = "ValidReply",
    description = "Shows the original above a reply when Discord says it could not be loaded",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, Time, UiSurface],
    needs_v2 = [UiTapLayout, DiscordRestRead],
    gateway_events = ["MESSAGE_DELETE"],
    hooks = [GatewayEvent, IncomingMessage, UiLayout, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ValidReply {
   enabled: bool,
   cache:   ReplyCache,
}

impl ValidReply {
   pub fn cache(&self) -> &ReplyCache {
      &self.cache
   }

   fn maybe_fetch_target(
      &mut self,
      cx: &mut CxV2<'_, NoSettings>,
      channel_id: &str,
      target_msg_id: &str,
      now_ms: u64,
   ) {
      if !is_valid_snowflake(channel_id) || !is_valid_snowflake(target_msg_id) {
         return;
      }
      let key = (channel_id.to_owned(), target_msg_id.to_owned());
      if !self.cache.can_fetch(&key, now_ms) {
         return;
      }
      self.cache.in_flight.insert(key.clone());
      let generation = self.cache.generation;
      let route = RestRoute::GetMessage(GetMessageRoute {
         channel_id: channel_id.to_owned(),
         message_id: target_msg_id.to_owned(),
      });
      match cx.rest().rest_send(&route) {
         Ok(req_id) => {
            self.cache.pending.insert(req_id, PendingFetch {
               channel_id: key.0,
               message_id: key.1,
               generation,
            });
         },
         Err(HostError::LimitExceeded) => {
            self.cache.in_flight.remove(&key);
            self.cache.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
         },
         Err(_) => {
            self.cache.in_flight.remove(&key);
            self.cache.record_negative(key, now_ms, ERROR_TTL_MS);
         },
      }
   }
}

impl Plugin for ValidReply {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      ValidReply::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ValidReply {
   fn manifest_v2() -> PluginManifestV2 {
      ValidReply::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.cache.clear();
      cx.ui_tap().set_ui_targets(&valid_reply_targets())?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.cache.clear();
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled || event.name != "MESSAGE_DELETE" {
         return;
      }
      if let Some(id) = serde_json::from_str::<Value>(&event.payload_json)
         .ok()
         .as_ref()
         .and_then(id_of)
      {
         if self.cache.remove_message(id) {
            let _ = cx.ui().request_refresh();
         }
      }
   }

   fn on_incoming_message_v2(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      let read_before = was_read_before(payload_json);
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      if read_before {
         if let Some(fields) = msg.as_object_mut() {
            fields.remove("phencord_read_before");
         }
      }
      // An update of a message can come without its author.
      let known = id_of(&msg).is_some_and(|id| self.cache.messages.contains_key(&id));
      if known || msg.get("author").is_some_and(Value::is_object) {
         self
            .cache
            .learn(&msg, (!read_before).then_some(payload_json));
      }
      if read_before {
         self.cache.remember_missing(&msg);
         return Verdict::Pass;
      }
      let Some(original) = self.cache.original_for(&msg) else {
         return Verdict::Pass;
      };
      // Discord then draws its own quote, with the picture and the jump to the
      // original.
      msg["referenced_message"] = original;
      Verdict::Modified(msg.to_string())
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || node.child_count != PARTS_WITHOUT_QUOTE {
         return Vec::new();
      }
      let Some(broken) = message_below(node).and_then(|id| self.cache.missing_refs.get(&id)) else {
         return Vec::new();
      };
      let target = broken.target_message_id.parse().unwrap_or_default();
      if let Some(original) = self.cache.messages.get(&target) {
         return vec![
            UiOp::RemoveChild(1),
            UiOp::InsertElement(UiInsert {
               index:   1,
               element: quote(original),
            }),
         ];
      }
      let broken = broken.clone();
      let now_ms = cx.time().now_ms().unwrap_or(0);
      self.maybe_fetch_target(cx, &broken.channel_id, &broken.target_message_id, now_ms);
      Vec::new()
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      let Some(pending) = self.cache.pending.remove(&req_id) else {
         return;
      };
      let key = (pending.channel_id.clone(), pending.message_id.clone());
      self.cache.in_flight.remove(&key);
      if self.cache.generation != pending.generation || !self.enabled {
         return;
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      match res {
         Ok(resp) if (200..300).contains(&resp.status_code) => {
            if let Ok(msg) = serde_json::from_str::<Value>(&resp.body_json) {
               self.cache.learn(&msg, None);
               let _ = cx.ui().request_refresh();
            } else {
               self.cache.record_negative(key, now_ms, ERROR_TTL_MS);
            }
         },
         Ok(resp) if resp.status_code == 429 => {
            self.cache.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
         },
         Ok(resp) if matches!(resp.status_code, 403 | 404) => {
            self.cache.record_negative(key, now_ms, NEGATIVE_TTL_MS);
         },
         Err(HostError::LimitExceeded) => {
            self.cache.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
         },
         _ => {
            self.cache.record_negative(key, now_ms, ERROR_TTL_MS);
         },
      }
   }
}

#[cfg(test)] mod tests;
