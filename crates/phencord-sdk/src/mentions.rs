//! Finds out whom a mention in the chat stands for.
//!
//! Discord writes a name on the screen and keeps the number behind it to
//! itself. The text of the message has it, and the place of the mention on the
//! screen says which one of that text it is.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::helpers::{
   BoundedCache,
   deserialize_opt_id,
};

const MAX_MESSAGES: usize = 1_024;
const MAX_EMBEDS: usize = 10;
const MAX_MENTIONS_PER_PART: usize = 64;
const CHAT_ROW_PREFIX: &str = "chat-row-";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mention {
   User(String),
   Role(String),
   /// `@everyone` and `@here`.
   Everyone,
}

/// The name of the element around a text of the chat that can be clicked, which
/// every mention is.
pub fn word_around(id_path: &[String]) -> Option<&str> {
   let mut names = id_path.iter().rev().map(String::as_str);
   names.find(|name| name.starts_with(CHAT_ROW_PREFIX))
}

/// Where a mention stands, from the name of its element, for example
/// `chat-row-<message>.2.0.0.kembed-0.1.0.0.r1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
   pub message: String,
   /// The number of the embed, none for what the author wrote.
   pub embed:   Option<u32>,
   /// Discord counts it up when it lays the message out in another way.
   version:     String,
   /// Smaller for what comes earlier in the text.
   order:       Vec<u32>,
}

impl Place {
   pub fn of(word: &str) -> Option<Self> {
      let mut steps = word.strip_prefix(CHAT_ROW_PREFIX)?.split('.');
      let message = steps.next().filter(|id| is_snowflake(id))?.to_owned();
      let version = steps.next()?.to_owned();
      let mut embed = None;
      let mut order = Vec::new();
      for step in steps {
         if let Some(number) = step.strip_prefix("kembed-") {
            embed = Some(number.parse().ok()?);
            order.clear();
         } else {
            order.push(step.strip_prefix('r').unwrap_or(step).parse().ok()?);
         }
      }
      Some(Self {
         message,
         embed,
         version,
         order,
      })
   }
}

fn is_snowflake(id: &str) -> bool {
   (1..=20).contains(&id.len())
      && id.bytes().all(|b| b.is_ascii_digit())
      && id.parse::<u64>().is_ok_and(|id| id != 0)
}

/// The mentions in the text of a message in their order. What stands in code is
/// no mention.
pub fn mentions_in(text: &str) -> Vec<Mention> {
   let mut found = Vec::new();
   let mut rest = text;
   while found.len() < MAX_MENTIONS_PER_PART {
      let Some(at) = rest.find(['\\', '`', '<', '@']) else {
         break;
      };
      rest = &rest[at..];
      let taken = if let Some(escaped) = rest.strip_prefix('\\') {
         1 + escaped.chars().next().map_or(0, char::len_utf8)
      } else if rest.starts_with('`') {
         let fence = rest.len() - rest.trim_start_matches('`').len();
         rest[fence..]
            .find(&rest[..fence])
            .map_or(fence, |end| end + 2 * fence)
      } else if let Some((len, mention)) = mention_at(rest) {
         found.push(mention);
         len
      } else {
         1
      };
      rest = &rest[taken..];
   }
   found
}

/// The length of the mention at the start of `text` and whom it means.
fn mention_at(text: &str) -> Option<(usize, Mention)> {
   for all in ["@everyone", "@here"] {
      if text.starts_with(all) {
         return Some((all.len(), Mention::Everyone));
      }
   }
   let inner = text.strip_prefix("<@")?;
   let inner = &inner[..inner.find('>')?];
   let len = inner.len() + 3;
   let (mention, id): (fn(String) -> Mention, _) = match inner.strip_prefix('&') {
      Some(role) => (Mention::Role, role),
      None => (Mention::User, inner.strip_prefix('!').unwrap_or(inner)),
   };
   is_snowflake(id).then(|| (len, mention(id.to_owned())))
}

#[derive(Deserialize)]
struct Field {
   value: Option<String>,
}

#[derive(Deserialize)]
struct Embed {
   description: Option<String>,
   fields:      Option<Vec<Field>>,
}

/// The parts of a message that can have mentions.
#[derive(Deserialize)]
struct Texts {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:      Option<String>,
   /// Not there when an update leaves the text alone.
   content: Option<String>,
   embeds:  Option<Vec<Embed>>,
}

/// The text of the author or of one embed.
#[derive(Debug, Default)]
struct Part {
   mentions: Vec<Mention>,
   version:  String,
   /// The mentions seen on the screen, and which of them wait for an answer.
   seen:     BTreeMap<Vec<u32>, bool>,
}

impl Part {
   fn whole(&self) -> bool {
      self.seen.len() == self.mentions.len()
   }
}

/// The mentions of the messages that have some.
#[derive(Debug)]
pub struct Mentions {
   messages: BoundedCache<BTreeMap<Option<u32>, Part>>,
   /// Messages on the screen that nobody has read yet.
   missed:   BoundedCache<()>,
}

impl Default for Mentions {
   fn default() -> Self {
      Self {
         messages: BoundedCache::new(MAX_MESSAGES),
         missed:   BoundedCache::new(MAX_MESSAGES),
      }
   }
}

impl Mentions {
   /// Reads the text of a message and those of its embeds. True if a mention in
   /// it is on the screen already and waits for this.
   pub fn read(&mut self, message_json: &str) -> bool {
      let Ok(Texts {
         id: Some(message),
         content: Some(content),
         embeds,
      }) = serde_json::from_str(message_json)
      else {
         return false;
      };
      let mut parts = BTreeMap::<Option<u32>, Part>::new();
      let mut add = |embed, text: &str| {
         let mentions = mentions_in(text);
         if !mentions.is_empty() {
            parts.entry(embed).or_default().mentions.extend(mentions);
         }
      };
      add(None, &content);
      for (number, embed) in (0..).zip(embeds.into_iter().flatten().take(MAX_EMBEDS)) {
         let fields = embed.fields.into_iter().flatten().map(|field| field.value);
         for text in std::iter::once(embed.description).chain(fields).flatten() {
            add(Some(number), &text);
         }
      }
      if parts.is_empty() {
         self.messages.remove(&message);
         return false;
      }
      let waits = self.missed.remove(&message).is_some();
      self.messages.insert(message, parts);
      waits
   }

   /// All mentions of the text that `place` is in.
   pub fn around(&self, place: &Place) -> &[Mention] {
      let part = self.messages.get(&place.message);
      part
         .and_then(|parts| parts.get(&place.embed))
         .map_or(&[], |part| &part.mentions)
   }

   /// Notes the mention at `place`, `waits` if it needs the answer. Tells which
   /// one it is as soon as all of its text have been drawn, and whether others
   /// drawn before can be told apart only now.
   pub fn look_up(&mut self, place: &Place, waits: bool) -> (Option<Mention>, bool) {
      let Some(parts) = self.messages.get_mut(&place.message) else {
         if waits {
            self.missed.insert(place.message.clone(), ());
         }
         return (None, false);
      };
      let Some(part) = parts.get_mut(&place.embed) else {
         return (None, false);
      };
      if part.version != place.version {
         part.version.clone_from(&place.version);
         part.seen.clear();
      }
      let was_whole = part.whole();
      if part.seen.len() <= MAX_MENTIONS_PER_PART {
         part.seen.insert(place.order.clone(), waits);
      }
      if !part.whole() {
         return (None, false);
      }
      let index = part.seen.keys().position(|order| *order == place.order);
      let others_wait = !was_whole
         && part
            .seen
            .iter()
            .any(|(order, waits)| *waits && *order != place.order);
      (
         index.and_then(|index| part.mentions.get(index)).cloned(),
         others_wait,
      )
   }

   pub fn clear(&mut self) {
      self.messages.clear();
      self.missed.clear();
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn user(id: &str) -> Mention {
      Mention::User(id.to_owned())
   }

   #[test]
   fn the_text_names_everybody_it_mentions_in_order() {
      let text = "<@1> <@!2>, `<@3>` ``a ` <@4>`` <@&5> @here \\<@6> <@x> <@0> <#7> @everyone";
      assert_eq!(mentions_in(text), [
         user("1"),
         user("2"),
         Mention::Role("5".to_owned()),
         Mention::Everyone,
         Mention::Everyone,
      ]);
   }

   #[test]
   fn a_mention_is_the_word_around_its_text() {
      let path = ["msg", "chat-row-42.2.0.0.0.r1", "{}/word/{}/{}"].map(str::to_owned);
      let word = word_around(&path).expect("in a word");
      assert_eq!(word, "chat-row-42.2.0.0.0.r1");
      assert_eq!(word_around(&path[..1]), None);

      let place = Place::of(word).expect("a place");
      assert_eq!((place.message.as_str(), place.embed), ("42", None));
      let embed = Place::of("chat-row-42.2.0.0.kembed-1.3.0.r0").expect("a place");
      assert_eq!((embed.message.as_str(), embed.embed), ("42", Some(1)));
      for other in [
         "chat-row-x.1.r0",
         "chat-row-42",
         "chat-row-42.1.other",
         "row-42.1.r0",
      ] {
         assert_eq!(Place::of(other), None, "{other}");
      }
   }

   #[test]
   fn the_place_counts_once_all_have_been_drawn() {
      let at = |place: &str| Place::of(&format!("chat-row-42.{place}")).expect("a place");
      let mut mentions = Mentions::default();
      assert_eq!(mentions.look_up(&at("1.0.r0"), true), (None, false));
      // The message was on the screen before anybody read it.
      let message = r#"{ "id": "42", "content": "<@1> <@2>", "embeds": [
         { "description": "<@3>", "fields": [{ "value": "<@&4>" }, {}] }, {}
      ] }"#;
      assert!(mentions.read(message));
      assert!(!mentions.read(message));
      assert_eq!(mentions.around(&at("1.0.r0")), [user("1"), user("2")]);

      assert_eq!(mentions.look_up(&at("1.0.r2"), true), (None, false));
      assert_eq!(
         mentions.look_up(&at("1.0.r0"), false),
         (Some(user("1")), true)
      );
      assert_eq!(
         mentions.look_up(&at("1.0.r2"), true),
         (Some(user("2")), false)
      );
      // An embed is a text of its own, and so is the message laid out anew.
      let role = Some(Mention::Role("4".to_owned()));
      let _ = mentions.look_up(&at("1.0.kembed-0.0.r0"), false);
      assert_eq!(
         mentions.look_up(&at("1.0.kembed-0.1.r0"), false),
         (role, false)
      );
      assert_eq!(mentions.look_up(&at("2.0.r0"), true), (None, false));

      assert!(!mentions.read(r#"{ "id": "42", "content": "nobody" }"#));
      assert_eq!(mentions.around(&at("1.0.r0")), []);
   }
}
