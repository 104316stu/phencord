//! WASM port of `MessageLogger` (`messageLogger`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod disk;
mod shown;
mod state;

use std::collections::VecDeque;

use disk::{
   DiskLog,
   Limits,
};
use phencord_sdk::{
   Cx,
   Plugin,
   PluginError,
   PluginManifest,
   SettingValue,
   Verdict,
};
use serde_json::Value;
pub use state::MessageLoggerSettings;
use state::{
   LoggedMessage,
   MessageLoggerState,
   edited_second,
   json_str_id,
   msg_author_id,
   parse_id_list,
   truncate_utf8_bytes,
};

const MESSAGE_LOGGER_CAPACITY: usize = 1024;
pub(crate) const MESSAGE_LOGGER_MAX_EDITS_PER_MSG: usize = 32;
const MESSAGE_LOGGER_MAX_ENTRY_BYTES: usize = 4096;
const MESSAGE_LOGGER_MAX_HISTORY_CHARS: usize = 2000;
const MESSAGE_LOGGER_MAX_VERSION_CHARS: usize = 1000;
/// What of the log is read when the plugin starts and by each call after that,
/// so that no call takes too long.
const READ_AT_START_BYTES: usize = 96 * 1_024;
const READ_PER_CALL_BYTES: usize = 8 * 1_024;
/// Earlier releases wrote the old versions into the text of the message, and
/// Discord may have saved that. This is around each: invisible (word joiner).
const HISTORY_MARK: char = '\u{2060}';
const HISTORY_BLOCK_END: &str = " *(edited)*\u{2060}\n";
/// End of an old version in still earlier releases.
const HISTORY_LINE_SUFFIX: &str = "~~ *(edited)*";
const HISTORY_EMBED_TITLE: &str = "Edit History";
const HISTORY_EMBED_COLOR: u64 = 0xFAA61A;

#[phencord_sdk::plugin(
    id = "messageLogger",
    name = "MessageLogger",
    description = "Logs edited messages, also over restarts.",
    authors = ["aerosstube"],
    tags = ["Chat", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, IncomingMessage, LocalStore, Time, UiSurface],
)]
#[derive(Debug)]
pub struct MessageLogger {
   enabled: bool,
   state:   MessageLoggerState,
   /// Messages with old versions, as they are on disk.
   log:     DiskLog,
   /// Something of the log is not on disk yet.
   unsaved: bool,
   /// Messages whose old versions the host has, the last sent at the end, and
   /// those it still gets.
   shown:   VecDeque<u64>,
   to_show: Vec<u64>,
}

impl Default for MessageLogger {
   fn default() -> Self {
      Self::with_capacity(MESSAGE_LOGGER_CAPACITY)
   }
}

impl MessageLogger {
   pub fn with_capacity(capacity: usize) -> Self {
      Self {
         enabled: false,
         state:   MessageLoggerState::with_capacity(capacity),
         log:     DiskLog::default(),
         unsaved: false,
         shown:   VecDeque::new(),
         to_show: Vec::new(),
      }
   }

   fn read_log(&mut self, cx: &mut Cx<'_, MessageLoggerSettings>, bytes: usize) {
      if self.log.is_ready() {
         return;
      }
      let now = cx.time().unix_ms().unwrap_or(0) / 1_000;
      let limits = Limits::new(now, cx.settings().keep_hours, cx.settings().max_entries);
      let _ = self.log.read(&mut cx.store(), bytes, limits);
      if self.log.is_ready() {
         self.unsaved = true;
         self.show_all(cx);
      }
   }

   /// The host writes the file on another thread, so this may run in a hook.
   fn write_log(&mut self, cx: &mut Cx<'_, MessageLoggerSettings>) {
      if self.unsaved {
         self.unsaved = !self.log.write(&mut cx.store());
      }
   }

   fn save(&mut self, cx: &mut Cx<'_, MessageLoggerSettings>, id: &str, own: bool) {
      let (Some(entry), Ok(number)) = (self.state.entries.get_mut(id), id.parse()) else {
         return;
      };
      entry.own = own;
      let now = cx.time().unix_ms().unwrap_or(0) / 1_000;
      self.log.put(number, now, entry.to_line());
      self.unsaved = true;
      self.write_log(cx);
   }

   /// Takes a message from the log that this session has not seen yet.
   fn recall(&mut self, id: &str) {
      if self.state.entries.contains_key(id) {
         return;
      }
      let saved = id.parse().ok().and_then(|number| self.log.get(number));
      if let Some(entry) = saved.and_then(|line| LoggedMessage::from_line(id.to_owned(), line)) {
         self.state.upsert(entry);
      }
   }

   fn should_ignore(msg: &Value, settings: &MessageLoggerSettings) -> bool {
      if settings.ignore_bots
         && msg
            .get("author")
            .and_then(|a| a.get("bot"))
            .and_then(Value::as_bool)
            == Some(true)
      {
         return true;
      }
      if let Some(uid) = msg_author_id(msg) {
         if parse_id_list(&settings.ignore_users).contains(&uid.as_str()) {
            return true;
         }
      }
      if let Some(cid) = msg.get("channel_id").and_then(json_str_id) {
         if parse_id_list(&settings.ignore_channels).contains(&cid.as_str()) {
            return true;
         }
      }
      if let Some(gid) = msg.get("guild_id").and_then(json_str_id) {
         if parse_id_list(&settings.ignore_guilds).contains(&gid.as_str()) {
            return true;
         }
      }
      false
   }

   fn is_msg_self(msg: &Value, cx: &mut Cx<'_, MessageLoggerSettings>) -> bool {
      if msg.get("is_self").and_then(Value::as_bool) == Some(true) {
         return true;
      }
      let author_id = msg_author_id(msg);
      if let Some(cur) = msg.get("current_user_id").and_then(json_str_id) {
         if !cur.is_empty() && author_id.as_deref() == Some(cur.as_str()) {
            return true;
         }
      }
      author_id
         .as_deref()
         .is_some_and(|id| cx.gateway().is_own_account(id).unwrap_or(false))
   }

   fn is_foreign_author(msg: &Value, cx: &mut Cx<'_, MessageLoggerSettings>) -> bool {
      msg_author_id(msg)
         .as_deref()
         .is_some_and(|id| cx.gateway().is_foreign_user(id).unwrap_or(false))
   }
}

impl Plugin for MessageLogger {
   type Settings = MessageLoggerSettings;

   fn manifest() -> PluginManifest {
      MessageLogger::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.read_log(cx, READ_AT_START_BYTES);
      self.write_log(cx);
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      self.write_log(cx);
      self.enabled = false;
      self.state.clear();
      self.log = DiskLog::default();
      self.unsaved = false;
      self.hide_all(cx);
   }

   fn on_setting_changed(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      key: &str,
      _value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      if matches!(key, "logEdits" | "ignoreSelf" | "inlineEdits") {
         self.hide_all(cx);
         self.show_all(cx);
      }
   }

   fn on_tick(&mut self, cx: &mut Cx<'_, Self::Settings>, _now_ms: u64) {
      if self.enabled {
         self.read_log(cx, READ_PER_CALL_BYTES);
         self.write_log(cx);
         self.show_waiting(cx);
      }
   }

   fn on_incoming_message(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      self.read_log(cx, READ_PER_CALL_BYTES);
      let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
         return Verdict::Pass;
      };
      let settings = cx.settings().clone();
      if Self::should_ignore(&msg, &settings) {
         return Verdict::Pass;
      }
      let own = Self::is_msg_self(&msg, cx);
      if own && settings.ignore_self {
         return Verdict::Pass;
      }
      let Some(id) = msg.get("id").and_then(json_str_id) else {
         return Verdict::Pass;
      };

      // Text as the server sent it: a copy from Discord's disk cache may carry
      // what earlier releases wrote.
      let is_cleaned = remove_rendered_history(&mut msg);
      let verdict = || {
         match serde_json::to_string(&msg) {
            Ok(cleaned) if is_cleaned => Verdict::Modified(cleaned),
            _ => Verdict::Pass,
         }
      };
      let content = msg.get("content").and_then(Value::as_str);

      self.recall(&id);

      // Skip edit recording when `"content"` field is absent (e.g. embed-only
      // `MESSAGE_UPDATE`).
      let Some(content) = content else {
         if self.state.entries.contains_key(&id) {
            self.state.touch(&id);
         }
         return verdict();
      };
      let incoming_content = truncate_utf8_bytes(content, MESSAGE_LOGGER_MAX_ENTRY_BYTES);

      let edited_at = edited_second(&msg);
      let Some(known) = self.state.entries.get(&id) else {
         // First sighting: only remember it.
         self.state.upsert(LoggedMessage {
            id,
            latest_content: incoming_content,
            edited_at,
            own,
            edits: Vec::new(),
         });
         return verdict();
      };
      let changed = known.latest_content != incoming_content;
      // After a restart Discord may show an older copy from its cache first.
      if changed && edited_at < known.edited_at {
         return verdict();
      }
      let has_edits = self.state.record_content_update(
         &id,
         incoming_content,
         edited_at,
         settings.log_edits,
         MESSAGE_LOGGER_MAX_EDITS_PER_MSG,
      );
      if has_edits && settings.log_edits && (own || Self::is_foreign_author(&msg, cx)) {
         if changed {
            self.save(cx, &id, own);
         }
         // Again on every parse, as the host forgets the oldest ones.
         self.show(cx, &id, changed);
      }
      verdict()
   }
}

/// Removes what earlier releases put in front of the text of a message.
pub fn strip_rendered_history(content: &str) -> &str {
   let mut rest = content;
   loop {
      if let Some((_, tail)) = rest
         .strip_prefix(HISTORY_MARK)
         .and_then(|r| r.split_once(HISTORY_BLOCK_END))
      {
         rest = tail;
         continue;
      }
      match rest.split_once('\n') {
         Some((line, tail))
            if line.len() > HISTORY_LINE_SUFFIX.len() + 2
               && line.starts_with("~~")
               && line.ends_with(HISTORY_LINE_SUFFIX) =>
         {
            rest = tail;
         },
         _ => return rest,
      }
   }
}

/// Takes out of a message what earlier releases added. Returns whether there
/// was something.
fn remove_rendered_history(msg: &mut Value) -> bool {
   let mut found = false;
   if let Some(Value::String(content)) = msg.get_mut("content") {
      let len = strip_rendered_history(content).len();
      if len < content.len() {
         content.drain(..content.len() - len);
         found = true;
      }
   }
   if let Some(Value::Array(embeds)) = msg.get_mut("embeds") {
      let count = embeds.len();
      embeds.retain(|embed| !is_history_embed(embed));
      found |= embeds.len() < count;
   }
   found
}

fn is_history_embed(embed: &Value) -> bool {
   embed.get("title").and_then(Value::as_str) == Some(HISTORY_EMBED_TITLE)
      && embed.get("color").and_then(Value::as_u64) == Some(HISTORY_EMBED_COLOR)
}

#[cfg(test)] mod tests;
