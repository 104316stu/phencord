//! Attachment metadata parsing, strict CDN URL checks, and row matching for
//! `CopyFileContents`.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   HashMap,
   VecDeque,
};

use phencord_sdk::{
   UiAncestorInfo,
   UiNodeSnapshot,
};
use serde::Deserialize;

/// Matches `host-system::copy-text`'s `MAX_CLIPBOARD_BYTES` (256 KiB).
pub const MAX_COPY_FILE_BYTES: usize = 256 * 1024;
pub const MAX_CACHED_ATTACHMENT_MSGS: usize = 512;
pub const MAX_ATTACHMENTS_PER_MSG: usize = 16;
pub const MAX_PENDING_FETCHES: usize = 16;
pub const MAX_FILENAME_BYTES: usize = 256;
pub const MAX_ATTACHMENT_ID_BYTES: usize = 64;
pub const MAX_CACHE_TOTAL_BYTES: usize = 256 * 1024;
pub const MAX_PENDING_FETCH_BYTES: usize = MAX_PENDING_FETCHES * MAX_FILENAME_BYTES;
const MAX_URL_BYTES: usize = 2_048;

const MESSAGE_PREFIXES: &[&str] = &[
   "message-row-",
   "message-header-",
   "message-author-",
   "message-content-",
   "chat-row-",
];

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

/// The channel of `message_id`, Discord writes it into the name of the row,
/// `chat-messages-<channel>-<message>`.
pub fn ancestor_channel_id(ancestors: &[UiAncestorInfo], message_id: u64) -> Option<&str> {
   let message = message_id.to_string();
   ancestors.iter().find_map(|anc| {
      let (channel, row) = anc
         .automation_id
         .as_deref()?
         .strip_prefix("chat-messages-")?
         .split_once('-')?;
      let known = row == message && !channel.is_empty();
      (known && channel.bytes().all(|b| b.is_ascii_digit())).then_some(channel)
   })
}

pub fn node_message_id(node: &UiNodeSnapshot) -> Option<u64> {
   ancestor_message_id(&node.ancestors).or_else(|| {
      [node.id_name.as_deref(), node.automation_id.as_deref()]
         .into_iter()
         .flatten()
         .find_map(|field| parse_prefixed_u64(field, "chat-row-"))
   })
}

pub fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
   if s.len() <= max_bytes {
      return s.to_owned();
   }
   let mut cut = max_bytes;
   while cut > 0 && !s.is_char_boundary(cut) {
      cut -= 1;
   }
   s[..cut].to_owned()
}

/// Strict mirror of `phencord-wasm-host::security_v2::is_valid_attachment_url`.
pub fn is_valid_discord_cdn_url(raw: &str) -> bool {
   if raw.is_empty() || raw.len() > MAX_URL_BYTES || raw.bytes().any(|b| b <= 0x1F || b == 0x7F) {
      return false;
   }
   let Some((scheme, rest)) = raw.split_once("://") else {
      return false;
   };
   if !scheme.eq_ignore_ascii_case("https") {
      return false;
   }
   let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
   let authority = &rest[..authority_end];
   if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
      return false;
   }
   let (host, port_ok) = match authority.split_once(':') {
      Some((h, p)) => (h, p == "443"),
      None => (authority, true),
   };
   if !port_ok {
      return false;
   }
   let lower = host.to_ascii_lowercase();
   matches!(
      lower.as_str(),
      "cdn.discordapp.com" | "media.discordapp.net"
   )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextAttachmentMeta {
   pub att_index: usize,
   pub id:        String,
   pub filename:  String,
   pub url:       String,
   pub size:      Option<u64>,
}

#[derive(Default, Deserialize)]
struct AttachmentPayloadJson {
   #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
   id:           Option<String>,
   #[serde(default)]
   filename:     Option<String>,
   #[serde(default)]
   content_type: Option<String>,
   #[serde(default)]
   url:          Option<String>,
   #[serde(default)]
   proxy_url:    Option<String>,
   #[serde(default)]
   size:         Option<u64>,
}

#[derive(Default, Deserialize)]
pub struct IncomingMsgPayload {
   #[serde(default, deserialize_with = "phencord_sdk::deserialize_opt_id")]
   id:          Option<String>,
   #[serde(default)]
   attachments: Vec<AttachmentPayloadJson>,
}

fn is_text_attachment(content_type: Option<&str>, filename: Option<&str>) -> bool {
   if let Some(ct) = content_type {
      let lower = ct.to_ascii_lowercase();
      if lower.starts_with("text/")
         || lower.starts_with("application/json")
         || lower.starts_with("application/xml")
         || lower.starts_with("application/javascript")
         || lower.starts_with("application/toml")
         || lower.starts_with("application/x-yaml")
      {
         return true;
      }
   }
   if let Some(name) = filename {
      if let Some((_, ext)) = name.rsplit_once('.') {
         return matches!(
            ext.to_ascii_lowercase().as_str(),
            "txt"
               | "md"
               | "rs"
               | "js"
               | "ts"
               | "tsx"
               | "jsx"
               | "json"
               | "toml"
               | "yaml"
               | "yml"
               | "py"
               | "sh"
               | "log"
               | "csv"
               | "xml"
               | "html"
               | "css"
               | "c"
               | "cpp"
               | "h"
               | "go"
               | "java"
               | "ini"
               | "cfg"
         );
      }
   }
   false
}

pub fn parse_text_attachments(payload_json: &str) -> Option<(u64, Vec<TextAttachmentMeta>)> {
   let msg: IncomingMsgPayload = serde_json::from_str(payload_json).ok()?;
   let msg_id = msg.id?.parse::<u64>().ok().filter(|&n| n != 0)?;
   let mut items = Vec::new();
   for (att_index, att) in msg
      .attachments
      .into_iter()
      .take(MAX_ATTACHMENTS_PER_MSG)
      .enumerate()
   {
      if !is_text_attachment(att.content_type.as_deref(), att.filename.as_deref()) {
         continue;
      }
      let url = att
         .url
         .filter(|u| is_valid_discord_cdn_url(u))
         .or_else(|| att.proxy_url.filter(|u| is_valid_discord_cdn_url(u)));
      let Some(url) = url else {
         continue;
      };
      let raw_filename = att
         .filename
         .filter(|s| !s.is_empty())
         .unwrap_or_else(|| "file.txt".to_owned());
      let filename = truncate_utf8_bytes(&raw_filename, MAX_FILENAME_BYTES);
      let id = att
         .id
         .filter(|s| s.len() <= MAX_ATTACHMENT_ID_BYTES)
         .unwrap_or_default();
      items.push(TextAttachmentMeta {
         att_index,
         id,
         filename,
         url,
         size: att.size,
      });
   }
   (!items.is_empty()).then_some((msg_id, items))
}

/// Validates fetched attachment bytes against the size cap and UTF-8
/// requirement.
pub fn decode_copyable_text(bytes: &[u8]) -> Result<String, &'static str> {
   if bytes.len() > MAX_COPY_FILE_BYTES {
      return Err("File is too large to copy (256 KiB limit)");
   }
   std::str::from_utf8(bytes)
      .map(str::to_owned)
      .map_err(|_| "Cannot copy non-UTF-8 binary file")
}

/// The number of the file whose name and buttons are in the row `row_id`,
/// `….ktext-<number>.1`.
pub fn text_preview_index(row_id: &str) -> Option<usize> {
   let (_, after) = row_id.split_once(".ktext-")?;
   after.strip_suffix(".1")?.parse().ok()
}

/// Matches Discord Phoenix plaintext preview controls row
/// (`.ktext-<att_idx>.1`), attachment id, or `chat-row-<msg_id>-<att_idx>`
/// suffix.
pub fn match_attachment_for_row<'a>(
   items: &'a [TextAttachmentMeta],
   row_id: Option<&str>,
) -> Option<(usize, &'a TextAttachmentMeta)> {
   if items.is_empty() {
      return None;
   }
   let id_str = row_id?;
   if id_str.contains(".kembed-") {
      return None;
   }
   if let Some((_, tail)) = id_str.rsplit_once('.') {
      if tail
         .strip_prefix('r')
         .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
      {
         return None;
      }
   }
   if id_str.contains(".ktext-") {
      let att_idx = text_preview_index(id_str)?;
      return items
         .iter()
         .enumerate()
         .find(|(_, a)| a.att_index == att_idx);
   }
   if let Some((idx, att)) = items
      .iter()
      .enumerate()
      .find(|(_, a)| !a.id.is_empty() && id_str.contains(&a.id))
   {
      return Some((idx, att));
   }
   if let Some((prefix, suffix)) = id_str.rsplit_once('-') {
      let is_msg_row = prefix
         .strip_prefix("chat-row-")
         .is_some_and(|s| s.len() >= 16 && s.bytes().all(|b| b.is_ascii_digit()));
      if is_msg_row {
         if let Ok(idx) = suffix.parse::<usize>() {
            return items.iter().enumerate().find(|(_, a)| a.att_index == idx);
         }
      }
   }
   None
}

fn meta_list_bytes(items: &[TextAttachmentMeta]) -> usize {
   items
      .iter()
      .map(|item| item.id.len() + item.filename.len() + item.url.len())
      .sum()
}

#[derive(Debug, Default)]
pub struct AttachmentCache {
   by_msg:              HashMap<u64, Vec<TextAttachmentMeta>>,
   order:               VecDeque<u64>,
   total_bytes:         usize,
   pub pending_fetches: BTreeMap<u64, String>,
   pending_bytes:       usize,
}

impl AttachmentCache {
   pub fn total_bytes(&self) -> usize {
      self.total_bytes
   }

   pub fn pending_bytes(&self) -> usize {
      self.pending_bytes
   }

   pub fn clear(&mut self) {
      self.by_msg.clear();
      self.order.clear();
      self.total_bytes = 0;
      self.pending_fetches.clear();
      self.pending_bytes = 0;
   }

   pub fn insert_pending(&mut self, req_id: u64, filename: String) -> bool {
      let bounded = truncate_utf8_bytes(&filename, MAX_FILENAME_BYTES);
      let old_len = self.pending_fetches.get(&req_id).map_or(0, String::len);
      let next_bytes = self
         .pending_bytes
         .saturating_sub(old_len)
         .saturating_add(bounded.len());
      if next_bytes > MAX_PENDING_FETCH_BYTES {
         return false;
      }
      self.pending_bytes = next_bytes;
      self.pending_fetches.insert(req_id, bounded);
      true
   }

   pub fn remove_pending(&mut self, req_id: u64) -> Option<String> {
      let removed = self.pending_fetches.remove(&req_id)?;
      self.pending_bytes = self.pending_bytes.saturating_sub(removed.len());
      Some(removed)
   }

   pub fn record(&mut self, msg_id: u64, items: Vec<TextAttachmentMeta>) {
      if items.is_empty() {
         return;
      }
      let added_bytes = meta_list_bytes(&items);
      if let Some(prev) = self.by_msg.remove(&msg_id) {
         self.total_bytes = self.total_bytes.saturating_sub(meta_list_bytes(&prev));
         self.order.retain(|&id| id != msg_id);
      }
      self.order.push_back(msg_id);
      self.total_bytes = self.total_bytes.saturating_add(added_bytes);
      self.by_msg.insert(msg_id, items);
      while self.order.len() > MAX_CACHED_ATTACHMENT_MSGS
         || self.total_bytes > MAX_CACHE_TOTAL_BYTES
      {
         let Some(old) = self.order.pop_front() else {
            break;
         };
         if let Some(removed) = self.by_msg.remove(&old) {
            self.total_bytes = self.total_bytes.saturating_sub(meta_list_bytes(&removed));
         }
      }
   }

   pub fn get(&self, msg_id: u64) -> Option<&[TextAttachmentMeta]> {
      self.by_msg.get(&msg_id).map(Vec::as_slice)
   }
}
