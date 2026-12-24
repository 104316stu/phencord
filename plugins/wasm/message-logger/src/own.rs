//! Old versions of own messages. The host draws them above the message, as the
//! text of the message itself has to stay what it is.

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
      EditHistoryEntry,
      LoggedMessage,
      is_own_line,
      truncate_chars,
   },
};

/// The host takes what is sent under this id message by message, and forgets
/// the first one above [`MAX_SHOWN`].
pub(crate) const OWN_EDITS: &str = "messageLogger:edits";
const MAX_SHOWN: usize = 200;
/// Sent by one call, and what of the log is read for that.
const SHOWN_PER_CALL: usize = 20;
const READ_PER_CALL_BYTES: usize = 48 * 1_024;
/// The host takes no longer text.
const MAX_JSON_BYTES: usize = 2 * 1_024;
/// Around the versions: the names, brackets and the longest id.
const FRAME_BYTES: usize = 48;

/// What the host gets for a message: its old versions, the oldest first. The
/// oldest are left out if there are too many.
pub(crate) fn versions_json(id: u64, edits: &[EditHistoryEntry]) -> String {
   let size = |text: &str| json!(text).to_string().len() + 1;
   let mut bytes = MAX_JSON_BYTES - FRAME_BYTES;
   let mut chars = MESSAGE_LOGGER_MAX_HISTORY_CHARS;
   let mut old: Vec<String> = Vec::new();
   for edit in edits.iter().rev() {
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
   }
   old.reverse();
   json!({ "id": id.to_string(), "old": old }).to_string()
}

impl MessageLogger {
   fn send_own(
      &mut self,
      cx: &mut Cx<'_, MessageLoggerSettings>,
      id: u64,
      edits: &[EditHistoryEntry],
   ) {
      let item = UiPanelItem {
         id:        OWN_EDITS.to_owned(),
         title:     versions_json(id, edits),
         subtitle:  None,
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
   pub(crate) fn show_own(
      &mut self,
      cx: &mut Cx<'_, MessageLoggerSettings>,
      id: &str,
      edits: &[EditHistoryEntry],
      changed: bool,
   ) {
      if let Ok(id) = id.parse() {
         if changed || !self.shown.contains(&id) {
            self.send_own(cx, id, edits);
         }
      }
   }

   /// Tells the host about the newest own messages in the log.
   pub(crate) fn show_all_own(&mut self, cx: &mut Cx<'_, MessageLoggerSettings>) {
      if !cx.settings().log_edits || cx.settings().ignore_self {
         return;
      }
      let log = &self.log;
      self.to_show = log
         .ids()
         .filter(|&id| log.get(id).is_some_and(is_own_line))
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
         let entry = line.and_then(|line| LoggedMessage::from_line(id.to_string(), line));
         if let Some(entry) = entry {
            self.send_own(cx, id, &entry.edits);
         }
      }
   }

   /// Takes all old versions of own messages from the screen.
   pub(crate) fn hide_own(&mut self, cx: &mut Cx<'_, MessageLoggerSettings>) {
      self.shown.clear();
      self.to_show.clear();
      let _ = cx.ui().remove_panel_item(OWN_EDITS);
   }
}
