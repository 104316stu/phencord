//! Old versions of edited messages. The host shows them above the message as
//! if they were part of it; the text that Discord has stays what it is, as that
//! is also what is quoted, copied and edited.

use phencord_sdk::{
   Cx,
   UiPanelItem,
};
use serde_json::json;

use crate::{
   MESSAGE_LOGGER_MAX_HISTORY_CHARS,
   MESSAGE_LOGGER_MAX_VERSION_CHARS,
   MessageLogger,
   MessageLoggerSettings,
   state::{
      LoggedMessage,
      is_own_line,
      truncate_chars,
      truncate_utf8_bytes,
      unix_seconds,
   },
};

/// The host takes what is sent under this id message by message, and forgets
/// the first one above [`MAX_SHOWN`].
pub(crate) const EDITS: &str = "messageLogger:edits";
const MAX_SHOWN: usize = 500;
/// Sent by one call, and what of the log is read for that.
const SHOWN_PER_CALL: usize = 20;
const READ_PER_CALL_BYTES: usize = 48 * 1_024;
/// The host takes no longer text.
const MAX_JSON_BYTES: usize = 2 * 1_024;
/// Around the versions: the names, brackets and the longest id.
const FRAME_BYTES: usize = 80;
/// A time and its comma.
const TIME_BYTES: usize = 12;

/// What the host gets for a message: its old versions, the oldest first, and
/// since when the message read like each of them and like it does now, in Unix
/// seconds. That is 0 where it is not known and null for the time the message
/// was sent. The oldest are left out if there are too many.
pub(crate) fn versions_json(id: u64, message: &LoggedMessage, inline: bool) -> String {
   let size = |text: &str| json!(text).to_string().len() + 1 + TIME_BYTES;
   let mut bytes = MAX_JSON_BYTES - FRAME_BYTES;
   let mut chars = MESSAGE_LOGGER_MAX_HISTORY_CHARS;
   let mut old: Vec<String> = Vec::new();
   let mut since = vec![unix_seconds(&message.edited_at)];
   for edit in message.edits.iter().rev() {
      let mut text = truncate_chars(edit.content.trim(), MESSAGE_LOGGER_MAX_VERSION_CHARS);
      // At least the newest one is shown, if only its start.
      while old.is_empty() && size(&text) > bytes {
         text = truncate_chars(&text, text.chars().count() * 3 / 4);
      }
      let count = text.chars().count();
      if text.is_empty() {
         continue;
      }
      if size(&text) > bytes || count > chars {
         break;
      }
      bytes -= size(&text);
      chars -= count;
      old.push(text);
      since.push(unix_seconds(&edit.since));
   }
   old.reverse();
   since.reverse();
   json!({ "id": id.to_string(), "inline": inline, "old": old, "since": since }).to_string()
}

impl MessageLogger {
   fn send(&mut self, cx: &mut Cx<'_, MessageLoggerSettings>, id: u64, message: &LoggedMessage) {
      let item = UiPanelItem {
         id:        EDITS.to_owned(),
         title:     versions_json(id, message, cx.settings().inline_edits),
         subtitle:  Some(truncate_utf8_bytes(&message.latest_content, MAX_JSON_BYTES)),
         action_id: None,
      };
      if cx.ui().upsert_panel_item(&item).is_ok() {
         self.shown.retain(|&known| known != id);
         self.shown.push_back(id);
         if self.shown.len() > MAX_SHOWN {
            self.shown.pop_front();
         }
      }
   }

   /// Tells the host about a message that was just read, unless it knows.
   pub(crate) fn show(&mut self, cx: &mut Cx<'_, MessageLoggerSettings>, id: &str, changed: bool) {
      let Ok(number) = id.parse() else {
         return;
      };
      if changed || !self.shown.contains(&number) {
         if let Some(message) = self.state.entries.get(id).cloned() {
            self.send(cx, number, &message);
         }
      }
   }

   /// Tells the host about the newest messages in the log.
   pub(crate) fn show_all(&mut self, cx: &mut Cx<'_, MessageLoggerSettings>) {
      if !cx.settings().log_edits {
         return;
      }
      let skips_own = cx.settings().ignore_self;
      let log = &self.log;
      self.to_show = log
         .ids()
         .filter(|&id| !skips_own || !log.get(id).is_some_and(is_own_line))
         .collect();
      let extra = self.to_show.len().saturating_sub(MAX_SHOWN);
      if extra > 0 {
         self.to_show.select_nth_unstable(extra - 1);
         self.to_show.drain(..extra);
      }
      // The oldest are at the end and go first, so that the host forgets them
      // first. What is on screen does not wait for this.
      self.to_show.sort_unstable_by(|a, b| b.cmp(a));
      self.show_waiting(cx);
   }

   pub(crate) fn show_waiting(&mut self, cx: &mut Cx<'_, MessageLoggerSettings>) {
      let mut read = 0;
      for _ in 0..SHOWN_PER_CALL {
         if read > READ_PER_CALL_BYTES {
            return;
         }
         let Some(id) = self.to_show.pop() else {
            return;
         };
         if self.shown.contains(&id) {
            continue;
         }
         let line = self.log.get(id);
         read += line.map_or(0, str::len);
         let message = line.and_then(|line| LoggedMessage::from_line(id.to_string(), line));
         if let Some(message) = message {
            self.send(cx, id, &message);
         }
      }
   }

   /// Takes all old versions from the screen.
   pub(crate) fn hide_all(&mut self, cx: &mut Cx<'_, MessageLoggerSettings>) {
      self.shown.clear();
      self.to_show.clear();
      let _ = cx.ui().remove_panel_item(EDITS);
   }
}
