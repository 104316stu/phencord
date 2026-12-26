//! WASM `@0.2.0` port of `WhoReacted` (`whoReacted`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod cache;

use cache::{
   IncomingMsgPayload,
   MAX_EMOJI_SEGMENT_BYTES,
   MAX_PENDING_REQS,
   MAX_REACTIONS_PER_MSG,
   PendingChannelFetch,
   PendingRestFetch,
   ReactionGatewayPayload,
   ReactorUserPayload,
   ancestor_channel_id,
   is_snowflake,
   is_valid_emoji_segment,
};
pub use cache::{
   ReactionEmojiMeta,
   ReactorAvatar,
   WHO_REACTED_CACHE_CAPACITY,
   WHO_REACTED_CACHE_TTL_MS,
   WHO_REACTED_RATE_LIMIT_BACKOFF_MS,
   WhoReactedCache,
   ancestor_message_id,
   extract_reactors,
   format_reactor_names,
   parse_users_slice,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   GetReactionsRoute,
   HostError,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   ReactionKind,
   RestResponse,
   RestRoute,
   UiColor,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
   Verdict,
};

const WHO_REACTED_FETCH_LIMIT: u8 = 10;
const WHO_REACTED_MAX_IN_FLIGHT: usize = 3;
/// Phencord lets a plugin ask Discord eight times in a row and then once in
/// this time.
const NEXT_QUESTION_MS: u64 = 2_500;

/// `2.0.101686`-compatible reaction pill target matching `element_id` or
/// `automation_id`.
pub fn who_reacted_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
      "reaction-".to_owned(),
   ))]
}

/// Parses Discord's reaction pill id (`reaction-<msg_id>-<emoji>-n`, `-b`, or
/// `-<index>`) into `(msg_id, emoji_part, kind)`. Rejects non-pill controls
/// like `reaction-add-<msg_id>`.
pub fn parse_reaction_element_id_with_kind(
   id_name: &str,
   ancestor_msg_id: Option<u64>,
) -> Option<(String, String, ReactionKind)> {
   let rest = id_name.strip_prefix("reaction-")?;
   if rest.is_empty()
      || rest.starts_with("add-")
      || rest.starts_with("tooltip-")
      || rest.starts_with("count-")
      || rest.starts_with("picker-")
   {
      return None;
   }
   let (msg_id, after_msg) = match rest.split_once('-') {
      Some((head, tail)) if is_snowflake(head) => (head.to_owned(), tail),
      _ => (ancestor_msg_id?.to_string(), rest),
   };
   if after_msg.is_empty() {
      return None;
   }
   let (emoji, kind) = match after_msg.rsplit_once('-') {
      Some((left, "b")) if !left.is_empty() => (left, ReactionKind::Burst),
      Some((left, "n")) if !left.is_empty() => (left, ReactionKind::Normal),
      Some((left, suffix))
         if !left.is_empty()
            && !suffix.is_empty()
            && suffix.bytes().all(|b| b.is_ascii_digit()) =>
      {
         (left, ReactionKind::Normal)
      },
      _ => (after_msg, ReactionKind::Normal),
   };
   if emoji.is_empty() {
      return None;
   }
   Some((msg_id, emoji.to_owned(), kind))
}

/// Parses Discord's reaction pill id into `(msg_id, emoji_part)`.
pub fn parse_reaction_element_id(
   id_name: &str,
   ancestor_msg_id: Option<u64>,
) -> Option<(String, String)> {
   parse_reaction_element_id_with_kind(id_name, ancestor_msg_id).map(|(m, e, _)| (m, e))
}

/// Percent-encodes a Discord reaction `{emoji}` REST path segment (RFC 3986
/// unreserved + `:`).
pub fn encode_reaction_emoji_segment(emoji: &str) -> String {
   const HEX: &[u8; 16] = b"0123456789ABCDEF";
   let mut out = String::with_capacity(emoji.len() * 3);
   for &b in emoji.as_bytes() {
      if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b':') {
         out.push(b as char);
      } else {
         out.push('%');
         out.push(HEX[(b >> 4) as usize] as char);
         out.push(HEX[(b & 0x0F) as usize] as char);
      }
   }
   out
}

#[phencord_sdk::plugin_v2(
    id = "whoReacted",
    name = "WhoReacted",
    description = "Shows the names of up to three people next to each reaction",
    authors = ["aerosstube"],
    tags = ["Reactions", "Chat", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, Gateway, Time],
    needs_v2 = [UiTapLayout, DiscordRestRead, Navigation, Timers],
    gateway_events = [
        "MESSAGE_REACTION_ADD",
        "MESSAGE_REACTION_REMOVE",
        "MESSAGE_REACTION_REMOVE_ALL",
        "MESSAGE_REACTION_REMOVE_EMOJI",
    ],
    hooks = [GatewayEvent, IncomingMessage, UiLayout, AsyncCallbacks, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct WhoReacted {
   enabled: bool,
   cache:   WhoReactedCache,
   /// A reaction on the screen still has to be asked for.
   waiting: bool,
   /// Draws the window again when it may be asked for.
   timer:   Option<u64>,
}

impl WhoReacted {
   pub fn cache(&self) -> &WhoReactedCache {
      &self.cache
   }

   pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
      self.enabled = true;
      cx.ui_tap().set_ui_targets(&who_reacted_targets())?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
      self.enabled = false;
      self.cache.clear();
      self.waiting = false;
      if let Some(timer) = self.timer.take() {
         let _ = cx.system().cancel_timer(timer);
      }
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   /// Nobody is asked before `now_ms + delay_ms`.
   fn pause(&mut self, cx: &mut CxV2<'_, NoSettings>, now_ms: u64, delay_ms: u64) {
      self.cache.backoff_until_ms = Some(now_ms.saturating_add(delay_ms));
      self.waiting = true;
      if self.timer.is_none() {
         self.timer = cx.system().set_timer(delay_ms.max(1_000), false).ok();
      }
   }

   fn dispatch_reaction_fetch(
      &mut self,
      cx: &mut CxV2<'_, NoSettings>,
      channel_id: String,
      req: PendingChannelFetch,
      now_ms: u64,
   ) {
      let PendingChannelFetch {
         key,
         api_emoji,
         kind,
         generation,
      } = req;
      if !is_valid_emoji_segment(&api_emoji)
         || !is_snowflake(&channel_id)
         || !is_snowflake(&key.0)
         || self.cache.pending_rest.len() >= MAX_PENDING_REQS
      {
         self.cache.in_flight.remove(&key);
         self.cache.record(key.0, key.1, Vec::new(), now_ms);
         return;
      }
      let route = RestRoute::GetReactions(GetReactionsRoute {
         channel_id,
         message_id: key.0.clone(),
         emoji: api_emoji,
         limit: WHO_REACTED_FETCH_LIMIT,
         kind,
      });
      match cx.rest().rest_send(&route) {
         Ok(req_id) => {
            self
               .cache
               .pending_rest
               .insert(req_id, PendingRestFetch { key, generation });
         },
         Err(err) => {
            self.cache.in_flight.remove(&key);
            if matches!(err, HostError::LimitExceeded) {
               self.pause(cx, now_ms, NEXT_QUESTION_MS);
            } else {
               self.cache.record(key.0, key.1, Vec::new(), now_ms);
            }
         },
      }
   }

   pub fn observe_reaction_pill_with_label(
      &mut self,
      cx: &mut CxV2<'_, NoSettings>,
      msg_id: &str,
      raw_emoji: &str,
      kind: ReactionKind,
      a11y_label: Option<&str>,
      now_ms: u64,
   ) -> Option<String> {
      if !is_snowflake(msg_id) || raw_emoji.is_empty() || raw_emoji.len() > MAX_EMOJI_SEGMENT_BYTES
      {
         return None;
      }
      let (emoji_key, api_emoji) = self.cache.resolve_api_emoji(msg_id, raw_emoji, a11y_label);
      if emoji_key.is_empty() || emoji_key.len() > MAX_EMOJI_SEGMENT_BYTES {
         return None;
      }
      let key = (msg_id.to_owned(), emoji_key);
      let cached_names = self
         .cache
         .reactors
         .get(&key)
         .and_then(|list| format_reactor_names(list));

      let wanted = !self.cache.is_fresh(&key, now_ms) && !self.cache.in_flight.contains(&key);
      let paused_ms = self
         .cache
         .backoff_until_ms
         .map_or(0, |until| until.saturating_sub(now_ms));
      let free = self.cache.in_flight.len() < WHO_REACTED_MAX_IN_FLIGHT;
      let should_fetch = wanted && free && paused_ms == 0;
      self.waiting |= wanted && !should_fetch;
      if wanted && paused_ms > 0 && self.timer.is_none() {
         self.timer = cx.system().set_timer(paused_ms.max(1_000), false).ok();
      }

      if should_fetch {
         if !is_valid_emoji_segment(&api_emoji) {
            self.cache.record(key.0, key.1, Vec::new(), now_ms);
            return cached_names;
         }
         self.cache.in_flight.insert(key.clone());
         let channel_opt = self.cache.msg_channels.get(msg_id).cloned();
         let generation = self.cache.generation;
         match channel_opt {
            Some(channel_id) => {
               let req = PendingChannelFetch {
                  key,
                  api_emoji,
                  kind,
                  generation,
               };
               self.dispatch_reaction_fetch(cx, channel_id, req, now_ms);
            },
            None if self.cache.pending_channel.len() < MAX_PENDING_REQS => {
               match cx.system().request_visible_channel() {
                  Ok(req_id) => {
                     self
                        .cache
                        .pending_channel
                        .insert(req_id, PendingChannelFetch {
                           key,
                           api_emoji,
                           kind,
                           generation,
                        });
                  },
                  Err(err) => {
                     self.cache.in_flight.remove(&key);
                     if matches!(err, HostError::LimitExceeded) {
                        self.pause(cx, now_ms, NEXT_QUESTION_MS);
                     } else {
                        self.cache.record(key.0, key.1, Vec::new(), now_ms);
                     }
                  },
               }
            },
            None => {
               self.cache.in_flight.remove(&key);
               self.cache.record(key.0, key.1, Vec::new(), now_ms);
            },
         }
      }
      cached_names
   }
}

impl Plugin for WhoReacted {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      WhoReacted::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }

   fn on_incoming_message(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      let Ok(msg) = serde_json::from_str::<IncomingMsgPayload>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(msg_id) = msg.id.filter(|id| is_snowflake(id)) else {
         return Verdict::Pass;
      };
      let mut metas = Vec::new();
      let mut inline_reactors = Vec::new();
      for reaction in msg.reactions.iter().take(MAX_REACTIONS_PER_MSG) {
         let Some(emoji) = &reaction.emoji else {
            continue;
         };
         let name = emoji.name.clone().unwrap_or_default();
         if name.len() > MAX_EMOJI_SEGMENT_BYTES {
            continue;
         }
         if emoji.id.as_deref().is_some_and(|id| !is_snowflake(id)) {
            continue;
         }
         if emoji.id.is_some() || !name.is_empty() {
            let meta = ReactionEmojiMeta {
               id: emoji.id.clone(),
               name,
            };
            let key = meta.key();
            if key.len() > MAX_EMOJI_SEGMENT_BYTES {
               continue;
            }
            let extracted = extract_reactors(reaction);
            if !extracted.is_empty() {
               inline_reactors.push((key, extracted));
            }
            metas.push(meta);
         }
      }
      if msg.channel_id.is_some() || !metas.is_empty() || !inline_reactors.is_empty() {
         let now_ms = cx.time().now_ms().unwrap_or(0);
         self
            .cache
            .record_msg_meta(msg_id.clone(), msg.channel_id, metas);
         for (emoji_key, avatars) in inline_reactors {
            self
               .cache
               .record(msg_id.clone(), emoji_key, avatars, now_ms);
         }
      }
      Verdict::Pass
   }

   fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      if !matches!(
         event.name.as_str(),
         "MESSAGE_REACTION_ADD"
            | "MESSAGE_REACTION_REMOVE"
            | "MESSAGE_REACTION_REMOVE_ALL"
            | "MESSAGE_REACTION_REMOVE_EMOJI"
      ) {
         return;
      }
      let Ok(payload) = serde_json::from_str::<ReactionGatewayPayload>(&event.payload_json) else {
         return;
      };
      let Some(msg_id) = payload.message_id.filter(|id| is_snowflake(id)) else {
         return;
      };
      let emoji_key = payload
         .emoji
         .and_then(|e| e.id.filter(|id| is_snowflake(id)).or(e.name))
         .filter(|k| !k.is_empty() && k.len() <= MAX_EMOJI_SEGMENT_BYTES);
      if event.name != "MESSAGE_REACTION_REMOVE_ALL" && emoji_key.is_none() {
         return;
      }
      if let Some(cid) = payload.channel_id.filter(|id| is_snowflake(id)) {
         self
            .cache
            .record_msg_meta(msg_id.clone(), Some(cid), Vec::new());
      }
      self.cache.invalidate_message(&msg_id, emoji_key.as_deref());
      let _ = cx.ui().request_refresh();
   }
}

impl PluginV2 for WhoReacted {
   fn manifest_v2() -> PluginManifestV2 {
      WhoReacted::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let Some(id_name) = node.id_name.as_deref().or(node.automation_id.as_deref()) else {
         return Vec::new();
      };
      let Some((msg_id, raw_emoji, kind)) =
         parse_reaction_element_id_with_kind(id_name, ancestor_message_id(&node.ancestors))
      else {
         return Vec::new();
      };
      if !self.cache.msg_channels.contains_key(&msg_id) {
         let channel = ancestor_channel_id(&node.ancestors);
         if channel.is_some() {
            self
               .cache
               .record_msg_meta(msg_id.clone(), channel, Vec::new());
         }
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      let Some(names) = self.observe_reaction_pill_with_label(
         cx,
         &msg_id,
         &raw_emoji,
         kind,
         node.label.as_deref(),
         now_ms,
      ) else {
         return Vec::new();
      };
      vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(
         UiTextSpec {
            // The number before it has no room of its own.
            text:         format!("\u{a0}{names}"),
            color:        Some(UiColor::SemanticToken("muted".to_owned())),
            font_size_px: Some(11.0),
            bold:         false,
            tooltip:      None,
         },
      )))]
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      let Some(pending) = self.cache.pending_rest.remove(&req_id) else {
         return;
      };
      self.cache.in_flight.remove(&pending.key);
      if self.cache.generation != pending.generation {
         return;
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      match res {
         Ok(resp) if (200..300).contains(&resp.status_code) => {
            let parsed = serde_json::from_str::<Vec<ReactorUserPayload>>(&resp.body_json)
               .map(|u| parse_users_slice(&u))
               .unwrap_or_default();
            let should_refresh = !parsed.is_empty()
               || self
                  .cache
                  .reactors
                  .get(&pending.key)
                  .is_some_and(|v| !v.is_empty());
            self
               .cache
               .record(pending.key.0, pending.key.1, parsed, now_ms);
            if should_refresh {
               let _ = cx.ui().request_refresh();
            }
         },
         Ok(RestResponse {
            status_code: 429, ..
         })
         | Err(HostError::LimitExceeded) => {
            self.pause(cx, now_ms, WHO_REACTED_RATE_LIMIT_BACKOFF_MS);
         },
         _ => {
            self
               .cache
               .record(pending.key.0, pending.key.1, Vec::new(), now_ms);
         },
      }
      // The next frame asks for those that had to wait, unless backed off.
      let paused = self
         .cache
         .backoff_until_ms
         .is_some_and(|until| until > now_ms);
      if !paused && std::mem::take(&mut self.waiting) {
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _now_ms: u64) {
      if self.timer == Some(timer_id) {
         self.timer = None;
         if std::mem::take(&mut self.waiting) {
            let _ = cx.ui().request_refresh();
         }
      }
   }

   fn on_visible_channel(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      channel_id: Option<&str>,
   ) {
      let Some(pending) = self.cache.pending_channel.remove(&req_id) else {
         return;
      };
      if self.cache.generation != pending.generation {
         self.cache.in_flight.remove(&pending.key);
         return;
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      let Some(cid) = channel_id.filter(|s| is_snowflake(s)) else {
         self.cache.in_flight.remove(&pending.key);
         self
            .cache
            .record(pending.key.0, pending.key.1, Vec::new(), now_ms);
         return;
      };
      self
         .cache
         .record_msg_meta(pending.key.0.clone(), Some(cid.to_owned()), Vec::new());
      self.dispatch_reaction_fetch(cx, cid.to_owned(), pending, now_ms);
   }
}

#[cfg(test)] mod tests;
#[cfg(test)] mod tests_hardening;
