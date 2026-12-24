//! The messages of this session: which ones Discord has, and what they say, for
//! when one of them is deleted.

use std::{
   borrow::Cow,
   collections::{
      BTreeMap,
      HashMap,
      VecDeque,
   },
};

use serde::{
   Deserialize,
   de::IgnoredAny,
};

const MAX_MESSAGES: usize = 4_096;
const MAX_BYTES: usize = 3 * 1024 * 1024;
/// Longest text Discord allows, in bytes.
const MAX_CONTENT_BYTES: usize = 16 * 1024;
const FLAG_EPHEMERAL: u64 = 1 << 6;

/// What is shown of a deleted message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
   pub name:    String,
   /// The author and the hash of their picture; 0 and empty if not known.
   pub user:    u64,
   pub avatar:  String,
   pub content: String,
   /// Files and stickers, one per line.
   pub extra:   String,
}

impl Text {
   fn bytes(&self) -> usize {
      self.name.len() + self.avatar.len() + self.content.len() + self.extra.len()
   }
}

/// A message by its channel and its own id.
pub type Place = (u64, u64);

#[derive(Debug, Default)]
pub struct Known {
   pub messages: BTreeMap<Place, Text>,
   channels:     HashMap<u64, u64>,
   order:        VecDeque<Place>,
   bytes:        usize,
}

impl Known {
   pub fn channel_of(&self, id: u64) -> Option<u64> {
      self.channels.get(&id).copied()
   }

   /// Remembers that a message is there. An update without a text keeps the
   /// known one.
   pub fn add(&mut self, place: Place, text: Option<Text>) {
      if !self.messages.contains_key(&place) {
         self.order.push_back(place);
         self.channels.insert(place.1, place.0);
      }
      let known = self.messages.entry(place).or_default();
      if let Some(text) = text {
         self.bytes = self.bytes + text.bytes() - known.bytes();
         *known = text;
      }
      while self.order.len() > MAX_MESSAGES || self.bytes > MAX_BYTES {
         let Some(oldest) = self.order.pop_front() else {
            return;
         };
         self.channels.remove(&oldest.1);
         if let Some(text) = self.messages.remove(&oldest) {
            self.bytes -= text.bytes();
         }
      }
   }
}

#[derive(Deserialize)]
struct Message<'a> {
   #[serde(borrow)]
   id:                Cow<'a, str>,
   #[serde(borrow)]
   channel_id:        Cow<'a, str>,
   #[serde(default, borrow)]
   author:            Option<User<'a>>,
   #[serde(default, borrow)]
   member:            Option<Member<'a>>,
   #[serde(default)]
   flags:             Option<u64>,
   #[serde(default, borrow)]
   content:           Option<Cow<'a, str>>,
   #[serde(default, borrow)]
   attachments:       Option<Vec<File<'a>>>,
   #[serde(default, borrow)]
   sticker_items:     Option<Vec<Sticker<'a>>>,
   #[serde(default)]
   embeds:            Option<Vec<IgnoredAny>>,
   #[serde(default, borrow)]
   mentions:          Option<Vec<User<'a>>>,
   #[serde(default)]
   message_snapshots: Option<Vec<IgnoredAny>>,
}

#[derive(Deserialize)]
struct User<'a> {
   #[serde(default, borrow)]
   id:          Option<Cow<'a, str>>,
   #[serde(default, borrow)]
   username:    Option<Cow<'a, str>>,
   #[serde(default, borrow)]
   global_name: Option<Cow<'a, str>>,
   #[serde(default, borrow)]
   avatar:      Option<Cow<'a, str>>,
}

impl User<'_> {
   fn name(&self) -> &str {
      let name = self.global_name.as_deref().or(self.username.as_deref());
      name.unwrap_or("Unknown User")
   }
}

#[derive(Deserialize)]
struct Member<'a> {
   #[serde(default, borrow)]
   nick: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
struct File<'a> {
   #[serde(default, borrow)]
   filename: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
struct Sticker<'a> {
   #[serde(default, borrow)]
   name: Option<Cow<'a, str>>,
}

/// Reads a message Discord parses. An update may come without a text.
pub fn read(json: &str) -> Option<(Place, Option<Text>)> {
   let message: Message<'_> = serde_json::from_str(json).ok()?;
   if message.flags.unwrap_or(0) & FLAG_EPHEMERAL != 0 {
      return None;
   }
   let place = (message.channel_id.parse().ok()?, message.id.parse().ok()?);
   let (Some(author), Some(content)) = (&message.author, &message.content) else {
      return Some((place, None));
   };
   let nick = message.member.as_ref().and_then(|m| m.nick.as_deref());
   let mentions = message.mentions.as_deref().unwrap_or_default();
   let mut extra: Vec<String> = Vec::new();
   for file in message.attachments.iter().flatten().take(10) {
      extra.push(format!("[{}]", file.filename.as_deref().unwrap_or("File")));
   }
   for sticker in message.sticker_items.iter().flatten().take(3) {
      let name = sticker.name.as_deref().unwrap_or_default();
      extra.push(format!("[Sticker: {name}]"));
   }
   if content.is_empty() && extra.is_empty() {
      if message.message_snapshots.is_some_and(|s| !s.is_empty()) {
         extra.push("[Forwarded message]".to_owned());
      } else if message.embeds.is_some_and(|e| !e.is_empty()) {
         extra.push("[Embed]".to_owned());
      }
   }
   let text = Text {
      name:    nick.unwrap_or(author.name()).to_owned(),
      user:    author
         .id
         .as_deref()
         .and_then(|id| id.parse().ok())
         .unwrap_or(0),
      avatar:  cut(author.avatar.as_deref().unwrap_or_default(), 64).to_owned(),
      content: plain(cut(content, MAX_CONTENT_BYTES), mentions),
      extra:   cut(&extra.join("\n"), 1_024).to_owned(),
   };
   Some((place, Some(text)))
}

/// The start of `text`, at most `bytes` long.
pub fn cut(text: &str, bytes: usize) -> &str {
   let mut end = bytes.min(text.len());
   while !text.is_char_boundary(end) {
      end -= 1;
   }
   &text[..end]
}

/// Names instead of the ids in mentions and emojis: `<@1>` is `@Name` and
/// `<:wave:1>` is `:wave:`.
fn plain(text: &str, mentions: &[User<'_>]) -> String {
   let mut out = String::with_capacity(text.len());
   let mut rest = text;
   while let Some(at) = rest.find('<') {
      out.push_str(&rest[..at]);
      rest = &rest[at..];
      let Some((tag, after)) = rest[1..].split_once('>') else {
         break;
      };
      let is_id = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
      let shown = if let Some(id) = tag.strip_prefix("@!").or_else(|| tag.strip_prefix('@')) {
         mentions
            .iter()
            .find(|user| user.id.as_deref() == Some(id))
            .map(|user| format!("@{}", user.name()))
      } else {
         let emoji = tag.strip_prefix("a:").or_else(|| tag.strip_prefix(':'));
         emoji
            .and_then(|e| e.split_once(':'))
            .filter(|(_, id)| is_id(id))
            .map(|(name, _)| format!(":{name}:"))
      };
      if let Some(shown) = shown {
         out.push_str(&shown);
         rest = after;
      } else {
         out.push('<');
         rest = &rest[1..];
      }
   }
   out.push_str(rest);
   out
}
