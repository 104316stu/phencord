//! A deleted message, and how it is written to the log.

use crate::{
   disk::{
      field_text,
      push_field,
   },
   known::{
      Text,
      cut,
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

   fn from_letter(letter: &str) -> Option<Self> {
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

/// Follows the look in lines that say who the author is.
const WITH_USER: char = '+';

/// A line of the log: channel, look, author, files, user, picture, text. Lines
/// of the first version have neither user nor picture.
pub fn line_of(message: Message, text: &Text) -> String {
   let mut line = message.channel.to_string();
   push_field(&mut line, message.look.letter());
   if message.look != Look::Gone {
      line.push(WITH_USER);
      let user = text.user.to_string();
      for field in [&text.name, &text.extra, &user, &text.avatar, &text.content] {
         push_field(&mut line, field);
      }
   }
   line
}

pub fn head_of(line: &str) -> Option<(u64, Look)> {
   let mut fields = line.split('\t');
   let channel = fields.next()?.parse().ok()?;
   let look = fields.next()?.trim_end_matches(WITH_USER);
   Some((channel, Look::from_letter(look)?))
}

/// Whether it is known what the message says.
pub fn has_text(line: &str) -> bool {
   line.split('\t').nth(2).is_some_and(|name| !name.is_empty())
}

/// What the message says; of its text at most about `bytes`.
pub fn text_of(line: &str, bytes: usize) -> Option<Text> {
   let mut fields = line.splitn(3, '\t').skip(1);
   let with_user = fields.next()?.ends_with(WITH_USER);
   let mut fields = fields.next()?.splitn(if with_user { 5 } else { 3 }, '\t');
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
