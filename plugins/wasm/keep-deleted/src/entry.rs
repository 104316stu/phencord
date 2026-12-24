//! A deleted message, and how it is written to the log.

use crate::{
   disk::field_text,
   kept::{
      Text,
      cut,
      text,
   },
};

/// How a deleted message is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
   Red,
   Plain,
   Gone,
}

impl Look {
   const fn letter(self) -> &'static str {
      match self {
         Self::Red => "R",
         Self::Plain => "P",
         Self::Gone => "G",
      }
   }

   pub fn from_letter(letter: &str) -> Option<Self> {
      [Self::Red, Self::Plain, Self::Gone]
         .into_iter()
         .find(|look| look.letter() == letter)
   }
}

#[derive(Clone, Copy, Debug)]
pub struct Message {
   pub channel: u64,
   pub look:    Look,
   /// Discord does not have it any more.
   pub missing: bool,
   /// How often the message before and the one after it were drawn since it
   /// was drawn itself.
   pub before:  u8,
   pub after:   u8,
}

/// Follow the look: the rest of the line is the JSON of [`crate::kept`], or the
/// fields of the second version, which has the user and their picture.
const WITH_JSON: char = '*';
const WITH_USER: char = '+';

/// A line of the log: channel, look and what the message says. The JSON has no
/// control characters, so it needs no escapes. Lines of the first version have
/// name, files and text; the second has user and picture before the text.
pub fn line_of(message: Message, json: &str) -> String {
   let mut line = format!("{}\t{}", message.channel, message.look.letter());
   if message.look != Look::Gone {
      line.push(WITH_JSON);
      line.push('\t');
      line.push_str(json);
   }
   line
}

/// A line of any version with another look.
pub fn line_with(message: Message, old: &str) -> String {
   let mut fields = old.splitn(3, '\t').skip(1);
   let version = fields
      .next()
      .and_then(|look| look.chars().nth(1))
      .map_or_else(String::new, String::from);
   let mut line = format!("{}\t{}", message.channel, message.look.letter());
   if message.look != Look::Gone {
      line.push_str(&version);
      line.push('\t');
      line.push_str(fields.next().unwrap_or_default());
   }
   line
}

/// What stays of a line that is too old: that the message was deleted. Discord
/// may still have it in its cache.
pub fn trace_of(line: &str) -> Option<String> {
   let (channel, _) = head_of(line)?;
   Some(format!("{channel}\t{}", Look::Gone.letter()))
}

pub fn head_of(line: &str) -> Option<(u64, Look)> {
   let mut fields = line.split('\t');
   let channel = fields.next()?.parse().ok()?;
   let look = fields.next()?.trim_end_matches([WITH_JSON, WITH_USER]);
   Some((channel, Look::from_letter(look)?))
}

/// Whether it is known what the message says.
pub fn has_text(line: &str) -> bool {
   line.split('\t').nth(2).is_some_and(|name| !name.is_empty())
}

/// Whether the host can give the message back to Discord: not without knowing
/// who wrote it.
pub fn can_come_back(line: &str) -> bool {
   let mut fields = line.split('\t').skip(1);
   let look = fields.next().unwrap_or_default();
   let mut user = || fields.nth(2).is_some_and(|user| user != "0");
   look.ends_with(WITH_JSON) || (look.ends_with(WITH_USER) && user())
}

/// What the message says; of its text at most about `bytes`.
pub fn text_of(line: &str, bytes: usize) -> Option<Text> {
   let mut fields = line.splitn(3, '\t').skip(1);
   let look = fields.next()?;
   let rest = fields.next()?;
   if look.ends_with(WITH_JSON) {
      return text(rest, bytes);
   }
   let with_user = look.ends_with(WITH_USER);
   let mut fields = rest.splitn(if with_user { 5 } else { 3 }, '\t');
   let mut text = Text {
      name: field_text(fields.next()?),
      extra: field_text(fields.next()?),
      ..Text::default()
   };
   if with_user {
      text.user = fields.next()?.parse().unwrap_or(0);
      text.avatar = field_text(fields.next()?);
   }
   text.content = field_text(cut(fields.next()?, bytes));
   (!text.name.is_empty()).then_some(text)
}
