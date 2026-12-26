//! Bounded link target cache and Discord message URL parser for
//! `MessageLinkEmbeds`.

use std::collections::{
   HashMap,
   HashSet,
   VecDeque,
};

use crate::state::is_snowflake;

const LINK_EMBED_CACHE_CAPACITY: usize = 512;

#[derive(Clone, Debug)]
pub(crate) struct CachedLinkTarget {
   pub(crate) guild_id:    Option<String>,
   pub(crate) author_id:   Option<String>,
   pub(crate) author_name: String,
   pub(crate) content:     String,
   pub(crate) timestamp:   Option<String>,
}

/// Fields present on a message or partial `MESSAGE_UPDATE` payload.
#[derive(Clone, Debug, Default)]
pub(crate) struct PartialLinkTarget {
   pub(crate) guild_id:    Option<String>,
   pub(crate) author_id:   Option<String>,
   pub(crate) author_name: Option<String>,
   pub(crate) content:     Option<String>,
   pub(crate) timestamp:   Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct LinkEmbedCache {
   map:                         HashMap<(String, String), CachedLinkTarget>,
   order:                       VecDeque<(String, String)>,
   pub(crate) last_clear_token: String,
}

impl LinkEmbedCache {
   /// Merges present fields into an existing entry so partial updates (such as
   /// embed unfurls without `content` or `author`) keep earlier data intact.
   pub(crate) fn upsert(&mut self, channel_id: String, msg_id: String, part: PartialLinkTarget) {
      let key = (channel_id, msg_id);
      if let Some(old) = self.map.get_mut(&key) {
         if let Some(g) = part.guild_id {
            old.guild_id = Some(g);
         }
         if let Some(a) = part.author_id {
            old.author_id = Some(a);
         }
         if let Some(name) = part.author_name {
            old.author_name = name;
         }
         if let Some(content) = part.content {
            old.content = content;
         }
         if let Some(ts) = part.timestamp {
            old.timestamp = Some(ts);
         }
         return;
      }
      if part.author_name.is_none() && part.content.is_none() {
         return;
      }
      let target = CachedLinkTarget {
         guild_id:    part.guild_id,
         author_id:   part.author_id,
         author_name: part.author_name.unwrap_or_else(|| "Unknown".to_owned()),
         content:     part.content.unwrap_or_default(),
         timestamp:   part.timestamp,
      };
      self.order.push_back(key.clone());
      while self.order.len() > LINK_EMBED_CACHE_CAPACITY {
         if let Some(oldest) = self.order.pop_front() {
            self.map.remove(&oldest);
         }
      }
      self.map.insert(key, target);
   }

   pub(crate) fn get(&self, channel_id: &str, msg_id: &str) -> Option<&CachedLinkTarget> {
      self.map.get(&(channel_id.to_owned(), msg_id.to_owned()))
   }

   pub(crate) fn clear(&mut self) {
      self.map.clear();
      self.order.clear();
   }

   pub(crate) fn clear_if_token_changed(&mut self, raw_token: &str) -> bool {
      let token = raw_token.trim();
      if token == self.last_clear_token {
         return false;
      }
      self.last_clear_token = token.to_owned();
      if !token.is_empty() {
         self.clear();
         true
      } else {
         false
      }
   }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiscordMessageLink {
   pub(crate) full_url:   String,
   pub(crate) guild_id:   String,
   pub(crate) channel_id: String,
   pub(crate) message_id: String,
}

/// Visits segments of `text` outside fenced (```) and inline (`) Markdown code
/// spans in O(N).
fn visit_outside_code<F>(text: &str, mut visit: F)
where
   F: FnMut(&str),
{
   if text.is_empty() {
      return;
   }
   let bytes = text.as_bytes();
   if !bytes.contains(&b'`') {
      visit(text);
      return;
   }

   let mut runs: Vec<(usize, usize)> = Vec::new();
   let mut by_len: HashMap<usize, (Vec<usize>, usize)> = HashMap::new();
   let mut i = 0usize;
   while i < bytes.len() {
      if bytes[i] == b'`' {
         let start = i;
         while i < bytes.len() && bytes[i] == b'`' {
            i += 1;
         }
         let len = i - start;
         let idx = runs.len();
         runs.push((start, len));
         by_len
            .entry(len)
            .or_insert_with(|| (Vec::new(), 0))
            .0
            .push(idx);
      } else {
         i += 1;
      }
   }

   let mut plain_start = 0usize;
   let mut r = 0usize;
   while r < runs.len() {
      let (start, ticks) = runs[r];
      let mut matched_close = None;
      if let Some((indices, cursor)) = by_len.get_mut(&ticks) {
         while *cursor < indices.len() && indices[*cursor] <= r {
            *cursor += 1;
         }
         if *cursor < indices.len() {
            matched_close = Some(indices[*cursor]);
            *cursor += 1;
         }
      }
      if let Some(close_r) = matched_close {
         let (close_start, close_ticks) = runs[close_r];
         let end = close_start + close_ticks;
         if plain_start < start {
            visit(&text[plain_start..start]);
         }
         plain_start = end;
         r = close_r + 1;
      } else {
         r += 1;
      }
   }

   if plain_start < text.len() {
      visit(&text[plain_start..]);
   }
}

pub(crate) fn extract_discord_message_links(content: &str) -> Vec<DiscordMessageLink> {
   let mut links = Vec::new();
   let mut seen_targets: HashSet<(String, String)> = HashSet::new();
   visit_outside_code(content, |chunk| {
      let mut rest = chunk;
      while let Some(pos) = rest
         .find("http://")
         .into_iter()
         .chain(rest.find("https://"))
         .min()
      {
         let after = &rest[pos..];
         let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | ')' | ']' | '"' | '\''))
            .unwrap_or(after.len());
         let candidate = after[..end].trim_end_matches(['.', ',', ';', '!', '?']);
         if let Some(parsed) = parse_discord_message_url(candidate) {
            if seen_targets.insert((parsed.channel_id.clone(), parsed.message_id.clone())) {
               links.push(parsed);
            }
         }
         rest = &after[end..];
      }
   });
   links
}

pub(crate) fn parse_discord_message_url(url: &str) -> Option<DiscordMessageLink> {
   let without_scheme = url
      .strip_prefix("https://")
      .or_else(|| url.strip_prefix("http://"))?;
   let (host, path_and_query) = without_scheme.split_once('/')?;
   let host_lower = host.to_ascii_lowercase();
   let is_discord = matches!(
      host_lower.as_str(),
      "discord.com"
         | "www.discord.com"
         | "canary.discord.com"
         | "ptb.discord.com"
         | "discordapp.com"
         | "canary.discordapp.com"
         | "ptb.discordapp.com"
   );
   if !is_discord {
      return None;
   }
   let path = path_and_query
      .split(['?', '#'])
      .next()
      .unwrap_or("")
      .trim_end_matches('/');
   let mut parts = path.split('/');
   if parts.next()? != "channels" {
      return None;
   }
   let guild_id = parts.next()?;
   let channel_id = parts.next()?;
   let message_id = parts.next()?;
   if parts.next().is_some() {
      return None;
   }
   if guild_id != "@me" && !is_snowflake(guild_id) {
      return None;
   }
   if !is_snowflake(channel_id) || !is_snowflake(message_id) {
      return None;
   }
   Some(DiscordMessageLink {
      full_url:   url.to_owned(),
      guild_id:   guild_id.to_owned(),
      channel_id: channel_id.to_owned(),
      message_id: message_id.to_owned(),
   })
}
