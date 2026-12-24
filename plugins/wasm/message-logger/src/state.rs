//! Settings schema, bounded LRU state, and pure helpers for
//! `MessageLogger`.

use std::collections::{
   HashMap,
   VecDeque,
};

use phencord_sdk::Settings;
use serde_json::Value;

use crate::disk::{
   field_text,
   push_field,
};

/// The settings of `MessageLogger`, with the keys of the native plugin, and the
/// two limits for what is saved.
#[derive(Clone, Debug, PartialEq, Settings)]
pub struct MessageLoggerSettings {
   #[setting(
      key = "logEdits",
      label = "Log Edits",
      description = "Whether to log edited messages",
      default = true
   )]
   pub log_edits:       bool,
   #[setting(
      key = "inlineEdits",
      label = "Inline Edits",
      description = "Whether to display edit history as part of message content",
      default = true
   )]
   pub inline_edits:    bool,
   #[setting(
      key = "ignoreBots",
      label = "Ignore Bots",
      description = "Whether to ignore messages by bots",
      default = true
   )]
   pub ignore_bots:     bool,
   #[setting(
      key = "ignoreSelf",
      label = "Ignore Self",
      description = "Whether to ignore messages by yourself",
      default = false
   )]
   pub ignore_self:     bool,
   #[setting(
      key = "ignoreUsers",
      label = "Ignore Users",
      description = "Comma-separated list of user IDs to ignore",
      default = "",
      placeholder = "123456789012345678, ..."
   )]
   pub ignore_users:    String,
   #[setting(
      key = "ignoreChannels",
      label = "Ignore Channels",
      description = "Comma-separated list of channel IDs to ignore",
      default = "",
      placeholder = "123456789012345678, ..."
   )]
   pub ignore_channels: String,
   #[setting(
      key = "ignoreGuilds",
      label = "Ignore Guilds",
      description = "Comma-separated list of guild IDs to ignore",
      default = "",
      placeholder = "123456789012345678, ..."
   )]
   pub ignore_guilds:   String,
   #[setting(
      key = "keepHours",
      label = "Keep Hours",
      description = "How many hours to keep logged messages on disk. Older ones are deleted when Discord starts.",
      default = 24.0,
      min = 1.0,
      max = 8760.0,
      step = 1.0,
      unit = "h"
   )]
   pub keep_hours:      f64,
   #[setting(
      key = "maxEntries",
      label = "Maximum Entries",
      description = "Maximum number of logged messages to keep on disk (oldest are dropped first). They never take more than 440 KB.",
      default = 5000.0,
      min = 1.0,
      max = 5000.0,
      step = 1.0
   )]
   pub max_entries:     f64,
}

pub(crate) const MAX_TOTAL_HISTORY_BYTES: usize = 4 * 1024 * 1024;
const MAX_ID_BYTES: usize = 64;
/// Old versions of one message that are saved.
const MAX_SAVED_EDITS_BYTES: usize = 16 * 1024;
/// Start of the lines of other people's messages and of own ones.
const LINE_OTHER: &str = "3";
const LINE_OWN: &str = "4";
/// The same in earlier releases, which did not save the times.
const LINE_OTHER_TIMELESS: &str = "1";
const LINE_OWN_TIMELESS: &str = "2";
/// In place of a time that is not known.
const UNKNOWN_TIME: &str = "?";

/// Whether a line of the log is about an own message.
pub(crate) fn is_own_line(line: &str) -> bool {
   matches!(line.split('\t').next(), Some(LINE_OWN | LINE_OWN_TIMELESS))
}

#[derive(Clone, Debug)]
pub(crate) struct EditHistoryEntry {
   pub(crate) content: String,
   /// The edit that wrote this, as in [`LoggedMessage::edited_at`].
   pub(crate) since:   String,
}

#[derive(Clone, Debug)]
pub(crate) struct LoggedMessage {
   pub(crate) id:             String,
   pub(crate) latest_content: String,
   /// When Discord says it was edited, to the second; empty if it was not.
   pub(crate) edited_at:      String,
   /// Written by a signed-in account.
   pub(crate) own:            bool,
   pub(crate) edits:          Vec<EditHistoryEntry>,
}

impl LoggedMessage {
   pub(crate) fn byte_size(&self) -> usize {
      self.edits.iter().fold(
         self.id.len().saturating_add(self.latest_content.len()),
         |acc, e| acc.saturating_add(e.content.len() + e.since.len()),
      )
   }

   /// The message as a line of the log, with the newest of its old versions.
   pub(crate) fn to_line(&self) -> String {
      let mut left = MAX_SAVED_EDITS_BYTES;
      let kept = self
         .edits
         .iter()
         .rev()
         .take_while(|e| {
            let fits = e.content.len() <= left;
            left = left.saturating_sub(e.content.len());
            fits
         })
         .count();
      let mut line = if self.own { LINE_OWN } else { LINE_OTHER }.to_owned();
      push_field(&mut line, &self.edited_at);
      push_field(&mut line, &self.latest_content);
      for edit in &self.edits[self.edits.len() - kept..] {
         push_field(&mut line, &edit.since);
         push_field(&mut line, &edit.content);
      }
      line
   }

   pub(crate) fn from_line(id: String, line: &str) -> Option<Self> {
      let mut fields = line.split('\t');
      let (own, has_times) = match fields.next()? {
         LINE_OWN => (true, true),
         LINE_OTHER => (false, true),
         LINE_OWN_TIMELESS => (true, false),
         LINE_OTHER_TIMELESS => (false, false),
         _ => return None,
      };
      let edited_at = field_text(fields.next()?);
      let latest_content = field_text(fields.next()?);
      let mut edits = Vec::new();
      while let Some(field) = fields.next() {
         let (since, content) = if has_times {
            (field_text(field), fields.next()?)
         } else {
            (UNKNOWN_TIME.to_owned(), field)
         };
         edits.push(EditHistoryEntry {
            content: field_text(content),
            since,
         });
      }
      Some(Self {
         id,
         own,
         edited_at,
         latest_content,
         edits,
      })
   }
}

#[derive(Debug)]
pub(crate) struct MessageLoggerState {
   capacity:           usize,
   max_total_bytes:    usize,
   total_bytes:        usize,
   pub(crate) entries: HashMap<String, LoggedMessage>,
   pub(crate) order:   VecDeque<String>,
}

impl MessageLoggerState {
   pub(crate) fn with_capacity(capacity: usize) -> Self {
      Self {
         capacity:        capacity.max(1),
         max_total_bytes: MAX_TOTAL_HISTORY_BYTES,
         total_bytes:     0,
         entries:         HashMap::new(),
         order:           VecDeque::new(),
      }
   }

   #[cfg(test)]
   pub(crate) fn total_bytes(&self) -> usize {
      self.total_bytes
   }

   pub(crate) fn clear(&mut self) {
      self.entries.clear();
      self.order.clear();
      self.total_bytes = 0;
   }

   fn evict_excess(&mut self) {
      while self.order.len() > self.capacity || self.total_bytes > self.max_total_bytes {
         let Some(evicted) = self.order.pop_front() else {
            self.total_bytes = 0;
            break;
         };
         if let Some(removed) = self.entries.remove(&evicted) {
            self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size());
         }
      }
   }

   pub(crate) fn touch(&mut self, id: &str) {
      if let Some(pos) = self.order.iter().position(|x| x == id) {
         self.order.remove(pos);
      }
      self.order.push_back(id.to_owned());
      self.evict_excess();
   }

   pub(crate) fn upsert(&mut self, entry: LoggedMessage) {
      let id = entry.id.clone();
      let new_bytes = entry.byte_size();
      if let Some(old) = self.entries.insert(id.clone(), entry) {
         self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
      }
      self.total_bytes = self.total_bytes.saturating_add(new_bytes);
      self.touch(&id);
   }

   /// Takes what a known message says now. Returns whether it has old versions.
   pub(crate) fn record_content_update(
      &mut self,
      id: &str,
      incoming_content: String,
      edited_at: String,
      log_edits: bool,
      max_edits_per_msg: usize,
   ) -> bool {
      let Some(existing) = self.entries.get_mut(id) else {
         return false;
      };
      let old_bytes = existing.byte_size();
      let since = existing.edited_at.clone();
      existing.edited_at = edited_at.max(since.clone());
      if existing.latest_content != incoming_content {
         let prev_content = std::mem::replace(&mut existing.latest_content, incoming_content);
         if log_edits
            && !prev_content.trim().is_empty()
            && existing
               .edits
               .last()
               .is_none_or(|e| e.content != prev_content)
         {
            if existing.edits.len() >= max_edits_per_msg {
               let excess = existing.edits.len() + 1 - max_edits_per_msg;
               existing.edits.drain(..excess);
            }
            existing.edits.push(EditHistoryEntry {
               content: prev_content,
               since,
            });
         }
      }
      let new_bytes = existing.byte_size();
      let has_edits = !existing.edits.is_empty();
      self.total_bytes = self
         .total_bytes
         .saturating_sub(old_bytes)
         .saturating_add(new_bytes);
      self.touch(id);
      has_edits
   }
}

/// When a message was edited, to the second, empty if it was not. Discord
/// writes the rest of the time in more than one way.
pub(crate) fn edited_second(msg: &Value) -> String {
   msg.get("edited_timestamp")
      .and_then(Value::as_str)
      .and_then(|t| t.get(..19))
      .unwrap_or_default()
      .to_owned()
}

/// Unix time of what [`edited_second`] returned: 0 if it is not known, `None`
/// if there was no edit.
pub(crate) fn unix_seconds(second: &str) -> Option<i64> {
   if second.is_empty() {
      return None;
   }
   let part = |range: std::ops::Range<usize>| second.get(range)?.parse::<i64>().ok();
   let parse = || {
      let (year, month, day) = (part(0..4)?, part(5..7)?, part(8..10)?);
      let time = part(11..13)? * 3_600 + part(14..16)? * 60 + part(17..19)?;
      // Years that begin in March, so that a leap day is the last one.
      let (year, month) = if month > 2 {
         (year, month - 3)
      } else {
         (year - 1, month + 9)
      };
      let days = year * 365 + year.div_euclid(4) - year.div_euclid(100)
         + year.div_euclid(400)
         + (month * 153 + 2) / 5
         + day
         - 719_469;
      Some(days * 86_400 + time)
   };
   Some(parse().filter(|&unix| unix > 0).unwrap_or(0))
}

pub(crate) fn json_str_id(val: &Value) -> Option<String> {
   if let Some(s) = val.as_str() {
      if !s.is_empty() && s.len() <= MAX_ID_BYTES {
         return Some(s.to_owned());
      }
   } else if let Some(n) = val.as_u64() {
      return Some(n.to_string());
   }
   None
}

pub(crate) fn msg_author_id(msg: &Value) -> Option<String> {
   msg.get("author")
      .and_then(|a| a.get("id"))
      .and_then(json_str_id)
}

pub(crate) fn parse_id_list(raw: &str) -> Vec<&str> {
   raw.split(|c: char| c == ',' || c == ';' || c == '\n' || c.is_whitespace())
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .collect()
}

pub(crate) fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
   if s.len() <= max_bytes {
      return s.to_owned();
   }
   let mut cut = max_bytes;
   while cut > 0 && !s.is_char_boundary(cut) {
      cut -= 1;
   }
   s[..cut].to_owned()
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
   if s.chars().count() <= max_chars {
      return s.to_owned();
   }
   let keep = max_chars.saturating_sub(3);
   let mut out: String = s.chars().take(keep).collect();
   if max_chars >= 3 {
      out.push_str("...");
   }
   out
}
