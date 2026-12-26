//! The messages Discord read last.

#![forbid(unsafe_code)]

use std::{
   collections::VecDeque,
   sync::Arc,
};

use phencord_sdk::helpers::READ_BEFORE;

/// Enough for the channels people go back and forth between. Discord loads 50
/// messages when it opens one.
const MAX_MESSAGES: usize = 400;
const MAX_BYTES: usize = 1024 * 1024;

/// JSON of messages, oldest first.
#[derive(Default)]
pub(super) struct Heard {
   messages: VecDeque<Arc<str>>,
   bytes:    usize,
}

impl Heard {
   pub(super) fn push(&mut self, message: &str) {
      if message.len() > MAX_BYTES {
         return;
      }
      self.bytes += message.len();
      self.messages.push_back(message.into());
      while self.messages.len() > MAX_MESSAGES || self.bytes > MAX_BYTES {
         let Some(oldest) = self.messages.pop_front() else {
            return;
         };
         self.bytes -= oldest.len();
      }
   }

   pub(super) fn messages(&self) -> Vec<Arc<str>> {
      self.messages.iter().cloned().collect()
   }
}

/// `message` the way a plugin gets it that was switched on after it.
pub(super) fn marked(message: &str) -> String {
   match message.trim_start().strip_prefix('{') {
      Some(fields) if !fields.trim_start().starts_with('}') => format!("{READ_BEFORE}{fields}"),
      _ => message.to_owned(),
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::helpers::was_read_before;

   use super::*;

   #[test]
   fn a_marked_message_is_the_same_but_for_the_mark() {
      let message = r#" {"id":"5","embeds":[{"title":"{"}]}"#;
      let marked = marked(message);
      assert_eq!(
         (was_read_before(message), was_read_before(&marked)),
         (false, true)
      );
      let mut read = serde_json::from_str::<serde_json::Value>(&marked).expect("JSON");
      let mark = read
         .as_object_mut()
         .and_then(|fields| fields.remove("phencord_read_before"));
      assert_eq!(mark, Some(true.into()));
      assert_eq!(
         read,
         serde_json::from_str::<serde_json::Value>(message).unwrap()
      );
      assert_eq!(super::marked("{ }"), "{ }");
   }

   #[test]
   fn only_the_last_messages_are_kept() {
      let mut heard = Heard::default();
      for n in 0..MAX_MESSAGES + 5 {
         heard.push(&n.to_string());
      }
      let kept = heard.messages();
      assert_eq!((kept.len(), &*kept[0]), (MAX_MESSAGES, "5"));

      let long = "x".repeat(MAX_BYTES / 2);
      heard.push(&long);
      heard.push(&long);
      assert_eq!((heard.messages().len(), heard.bytes), (2, MAX_BYTES));
      heard.push("new");
      let kept = [long.as_str().into(), "new".into()];
      assert_eq!(heard.messages(), kept);
      heard.push(&"x".repeat(MAX_BYTES + 1));
      assert_eq!(heard.messages(), kept, "one too long leaves the others");
   }
}
