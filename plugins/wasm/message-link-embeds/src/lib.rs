//! WASM port of `MessageLinkEmbeds` (`messageLinkEmbeds`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod late;
mod state;

use std::{
   collections::HashSet,
   mem,
};

use cache::{
   CachedLinkTarget,
   DiscordMessageLink,
   LinkEmbedCache,
   PartialLinkTarget,
   extract_discord_message_links,
   parse_discord_message_url,
};
use late::{
   Channel,
   LatePreviews,
   Source,
   Waiting,
};
use phencord_sdk::{
   Cx,
   CxV2,
   GetMessageRoute,
   HostError,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestResponse,
   RestRoute,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   UiInsert,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
   helpers::was_read_before,
};
use serde_json::{
   Value,
   json,
};
pub use state::MessageLinkEmbedsSettings;
use state::{
   build_css,
   format_iso8601_from_ms,
   json_str_id,
   msg_author_id,
   msg_author_name,
   parse_id_list,
   snowflake_timestamp_ms,
   truncate_utf8_bytes,
};

const LINK_EMBED_MAX_CONTENT_BYTES: usize = 512;
const LINK_EMBED_MAX_EMBEDS_PER_MSG: usize = 4;
const MAX_REQUESTS: usize = 8;

#[phencord_sdk::plugin_v2(
    id = "messageLinkEmbeds",
    name = "MessageLinkEmbeds",
    description = "Shows the author and text of a linked message under the link",
    authors = ["aerosstube"],
    tags = ["Chat", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, DynamicTheme],
    needs_v2 = [UiTapLayout, DiscordStoreRead, DiscordRestRead],
    hooks = [IncomingMessage, UiLayout, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct MessageLinkEmbeds {
   enabled: bool,
   cache:   LinkEmbedCache,
   late:    LatePreviews,
}

fn partial_target_of(msg: &Value) -> PartialLinkTarget {
   let has_author = msg.get("author").is_some_and(Value::is_object);
   PartialLinkTarget {
      guild_id:    msg.get("guild_id").and_then(json_str_id),
      author_id:   msg_author_id(msg),
      author_name: has_author.then(|| truncate_utf8_bytes(&msg_author_name(msg), 64)),
      content:     msg
         .get("content")
         .and_then(Value::as_str)
         .map(|s| truncate_utf8_bytes(s, LINK_EMBED_MAX_CONTENT_BYTES)),
      timestamp:   msg
         .get("timestamp")
         .and_then(Value::as_str)
         .map(|s| truncate_utf8_bytes(s, 64)),
   }
}

fn snippet(t: &CachedLinkTarget) -> String {
   if t.content.is_empty() {
      "(no text content)".to_owned()
   } else if t.content.chars().count() > 300 {
      let truncated: String = t.content.chars().take(297).collect();
      format!("{truncated}...")
   } else {
      t.content.clone()
   }
}

/// Whether the lists of the person let `link` have a preview.
fn is_allowed(
   settings: &MessageLinkEmbedsSettings,
   source: &Source,
   link: &DiscordMessageLink,
   t: &CachedLinkTarget,
) -> bool {
   let id_list: HashSet<&str> = parse_id_list(&settings.id_list).into_iter().collect();
   let known = [
      &source.guild_id,
      &source.channel_id,
      &source.author_id,
      &t.author_id,
      &t.guild_id,
   ];
   let listed = id_list.contains(link.channel_id.as_str())
      || known
         .into_iter()
         .flatten()
         .any(|id| id_list.contains(id.as_str()));
   // Never trust unverified `link.guild_id` from untrusted message text to
   // pass `"whitelist"` mode! In whitelist mode, only check verified
   // source/cached IDs.
   if settings.list_mode == "whitelist" {
      listed
   } else {
      !listed && !id_list.contains(link.guild_id.as_str())
   }
}

/// Whether the message is in the server the link names. `None` when that is
/// not known.
fn is_in_named_guild(
   t: &CachedLinkTarget,
   source: &Source,
   source_channel: Option<&Channel>,
   link: &DiscordMessageLink,
   channel: Option<&Channel>,
) -> Option<bool> {
   if let Some(guild) = t
      .guild_id
      .as_deref()
      .or(channel.map(|c| c.guild_id.as_str()))
   {
      return Some(guild == link.guild_id);
   }
   // History pages carry no guild_id: accept a link into the same channel only
   // when the source guild does not contradict the link, and never treat an
   // unconfirmed source channel as a DM.
   let source_guild = source
      .guild_id
      .as_deref()
      .or(source_channel.map(|c| c.guild_id.as_str()));
   let same_channel = source.channel_id.as_ref() == Some(&link.channel_id)
      && source_guild.is_none_or(|g| g == link.guild_id);
   let same_guild = source_guild == Some(link.guild_id.as_str());
   (same_channel || same_guild).then_some(true)
}

impl Plugin for MessageLinkEmbeds {
   type Settings = MessageLinkEmbedsSettings;

   fn manifest() -> PluginManifest {
      MessageLinkEmbeds::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for MessageLinkEmbeds {
   fn manifest_v2() -> PluginManifestV2 {
      MessageLinkEmbeds::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      let settings = cx.settings().clone();
      self.cache.last_clear_token = settings.clear_message_cache.trim().to_owned();
      cx.ui().set_css(&build_css(&settings))?;
      // Where Phencord cannot draw into messages, known messages still have
      // their previews.
      let _ = cx
         .ui_tap()
         .set_ui_targets(&[UiTarget::Leaf(UiLeafTarget::Id("{}/reveal".to_owned()))]);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.cache.clear();
      self.cache.last_clear_token.clear();
      let late = mem::take(&mut self.late);
      for id in late.stores.into_keys().chain(late.fetches.into_keys()) {
         let _ = cx.rest().cancel_request(id);
      }
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui().clear_css();
      let _ = cx.ui().clear_semantic_tokens();
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      cx.reload_settings();
      let settings = cx.settings().clone();
      if self
         .cache
         .clear_if_token_changed(&settings.clear_message_cache)
      {
         self.late.ask_again();
      }
      let _ = cx.ui().set_css(&build_css(&settings));
   }

   fn on_incoming_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      let settings = cx.settings().clone();
      // Index current message so future links to it render full rich previews
      // (bounded RAM).
      if let (Some(id), Some(ch_id)) = (
         msg.get("id").and_then(json_str_id),
         msg.get("channel_id").and_then(json_str_id),
      ) {
         self.cache.upsert(ch_id, id, partial_target_of(&msg));
      }

      let Some(content) = msg.get("content").and_then(Value::as_str) else {
         return Verdict::Pass;
      };
      let links = if content.contains("/channels/") {
         extract_discord_message_links(content)
      } else {
         Vec::new()
      };
      let msg_id = msg
         .get("id")
         .and_then(json_str_id)
         .and_then(|id| id.parse().ok());
      if links.is_empty() {
         if let Some(id) = msg_id {
            self.late.wait(id, None);
         }
         return Verdict::Pass;
      }

      let msg_bg = settings.message_background_color;
      let source = Source {
         guild_id:   msg.get("guild_id").and_then(json_str_id),
         channel_id: msg.get("channel_id").and_then(json_str_id),
         author_id:  msg_author_id(&msg),
      };

      let mut existing_urls: HashSet<String> = HashSet::new();
      let mut existing_targets: HashSet<(String, String)> = HashSet::new();
      if let Some(arr) = msg.get("embeds").and_then(Value::as_array) {
         for e in arr {
            if let Some(u) = e.get("url").and_then(Value::as_str) {
               existing_urls.insert(u.to_owned());
               if let Some(parsed) = parse_discord_message_url(u) {
                  existing_targets.insert((parsed.channel_id, parsed.message_id));
               }
            }
         }
      }

      let source_channel = source
         .channel_id
         .as_deref()
         .and_then(|id| self.late.channel(id))
         .and_then(Option::as_ref);
      let source_guild = source
         .guild_id
         .as_deref()
         .or(source_channel.map(|c| c.guild_id.as_str()));

      let mut new_embeds = Vec::new();
      let mut unknown = Vec::new();
      for link in links {
         if new_embeds.len() + unknown.len() >= LINK_EMBED_MAX_EMBEDS_PER_MSG {
            break;
         }
         if existing_urls.contains(&link.full_url)
            || existing_targets.contains(&(link.channel_id.clone(), link.message_id.clone()))
         {
            continue;
         }
         // Strictly enforce guild/DM boundary isolation: never leak private
         // DMs into guilds, and defer @me links when source.guild_id is absent
         // until the source channel is confirmed to be a DM.
         if link.guild_id == "@me" {
            match source_guild {
               Some("@me") => {},
               Some(_) => continue,
               None => {
                  unknown.push(link);
                  continue;
               },
            }
         }
         let channel = self.late.channel(&link.channel_id).and_then(Option::as_ref);
         let known = self
            .cache
            .get(&link.channel_id, &link.message_id)
            .and_then(|t| {
               Some((
                  t,
                  is_in_named_guild(t, &source, source_channel, &link, channel)?,
               ))
            });
         // Discord takes no card for a message it shows already.
         let Some((t, in_named_guild)) = known.filter(|_| !was_read_before(payload_json)) else {
            unknown.push(link);
            continue;
         };
         if !in_named_guild || !is_allowed(&settings, &source, &link, t) {
            continue;
         }

         // Discord skips `auto_moderation_message` embeds in chat, so always
         // rich.
         let embed_type = "rich";
         let color: u64 = if msg_bg { 0x313338 } else { 0x5865F2 };
         let timestamp = t
            .timestamp
            .clone()
            .or_else(|| snowflake_timestamp_ms(&link.message_id).map(format_iso8601_from_ms));

         let mut embed = json!({
             "type": embed_type,
             "url": link.full_url,
             "author": { "name": t.author_name },
             // Discord writes the name of the channel in place of its ID.
             "description": format!("{}\n<#{}>", snippet(t), link.channel_id),
             "color": color
         });
         if let Some(ts) = timestamp {
            if let Some(eobj) = embed.as_object_mut() {
               eobj.insert("timestamp".to_owned(), Value::String(ts));
            }
         }
         existing_targets.insert((link.channel_id, link.message_id));
         new_embeds.push(embed);
      }

      if let Some(id) = msg_id {
         let waiting = (!unknown.is_empty()).then_some(Waiting {
            source,
            links: unknown,
         });
         self.late.wait(id, waiting);
      }
      if new_embeds.is_empty() {
         return Verdict::Pass;
      }
      let Some(obj) = msg.as_object_mut() else {
         return Verdict::Pass;
      };
      let embeds = obj
         .entry("embeds".to_owned())
         .or_insert_with(|| Value::Array(Vec::new()));
      let Some(arr) = embeds.as_array_mut() else {
         return Verdict::Pass;
      };
      arr.extend(new_embeds);
      serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      let waiting = late::message_id(node).and_then(|id| self.late.waiting_for(id));
      let Some(waiting) = waiting.filter(|_| self.enabled).cloned() else {
         return Vec::new();
      };
      let mut ops = Vec::new();
      for link in &waiting.links {
         if link.guild_id == "@me" {
            if waiting.source.guild_id.is_some() {
               continue;
            }
            let Some(src_id) = waiting.source.channel_id.as_deref() else {
               continue;
            };
            let Some(src_channel) = self.late.channel(src_id) else {
               self.ask_channel(cx, src_id);
               continue;
            };
            if src_channel.as_ref().is_none_or(|c| c.guild_id != "@me") {
               continue;
            }
         }
         let Some(channel) = self.late.channel(&link.channel_id) else {
            self.ask_channel(cx, &link.channel_id);
            continue;
         };
         let Some(channel) = channel.clone().filter(|c| c.guild_id == link.guild_id) else {
            continue;
         };
         let Some(t) = self.cache.get(&link.channel_id, &link.message_id) else {
            self.ask_message(cx, link);
            continue;
         };
         if is_allowed(cx.settings(), &waiting.source, link, t) {
            ops.push(late::card(&t.author_name, &channel, snippet(t)));
         }
      }
      // The last part of a message are the reactions.
      let index = node.child_count.saturating_sub(1);
      ops.into_iter()
         .zip(index..)
         .map(|(element, index)| UiOp::InsertElement(UiInsert { index, element }))
         .collect()
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      if let Some(channel_id) = self.late.stores.remove(&req_id) {
         let entry = res.ok().and_then(<[StoreSnapshotEntry]>::first);
         self.late.learn_channel(channel_id, entry);
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      let Some(link) = self.late.fetches.remove(&req_id) else {
         return;
      };
      let found = res
         .ok()
         .filter(|resp| (200..300).contains(&resp.status_code))
         .and_then(|resp| serde_json::from_str::<Value>(&resp.body_json).ok())
         .filter(|msg| {
            msg.get("id").and_then(json_str_id).as_deref() == Some(link.message_id.as_str())
         });
      if let Some(msg) = found {
         // The channel was looked up before, it is in the server of the link.
         let target = PartialLinkTarget {
            guild_id: (link.guild_id != "@me").then_some(link.guild_id),
            ..partial_target_of(&msg)
         };
         self.cache.upsert(link.channel_id, link.message_id, target);
         let _ = cx.ui().request_refresh();
      }
   }
}

impl MessageLinkEmbeds {
   fn ask_channel(&mut self, cx: &mut CxV2<'_, MessageLinkEmbedsSettings>, channel_id: &str) {
      if self.late.stores.len() >= MAX_REQUESTS || self.late.asks_channel(channel_id) {
         return;
      }
      let query = StoreQuery::Channel(channel_id.to_owned());
      if let Ok(id) = cx.rest().store_read(&[query]) {
         self.late.stores.insert(id, channel_id.to_owned());
      }
   }

   fn ask_message(
      &mut self,
      cx: &mut CxV2<'_, MessageLinkEmbedsSettings>,
      link: &DiscordMessageLink,
   ) {
      if self.late.fetches.len() >= MAX_REQUESTS || !self.late.asks_first_time(&link.message_id) {
         return;
      }
      let route = RestRoute::GetMessage(GetMessageRoute {
         channel_id: link.channel_id.clone(),
         message_id: link.message_id.clone(),
      });
      if let Ok(id) = cx.rest().rest_send(&route) {
         self.late.fetches.insert(id, link.clone());
      }
   }
}

#[cfg(test)] mod tests;
