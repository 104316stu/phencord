//! Puts deleted messages back into the pages of messages Discord loads.
//!
//! `keepDeleted` saves what was deleted. Discord asks the server for a page of
//! a channel, and before it reads the answer the saved messages that belong
//! into the page are added, as Vencord does it. Discord then has them like any
//! other message. Everything here is text from others: it is read and written
//! by `serde_json` only, and never logged.

#![forbid(unsafe_code)]

use std::{
   borrow::Cow,
   collections::{
      BTreeMap,
      HashMap,
   },
};

use serde::{
   Deserialize,
   Serialize,
};
use serde_json::{
   Value,
   value::RawValue,
};

/// Messages put into one page.
const MAX_ADDED: usize = 200;
const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

/// Which part of a channel Discord asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
   Latest,
   Before(u64),
   After(u64),
   Around,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Page {
   pub channel: u64,
   pub part:    Part,
   pub limit:   usize,
}

impl Page {
   /// Whether a deleted message belongs into this page of `real` messages, the
   /// newest first.
   fn has_room_for(self, id: u64, real: &[u64]) -> bool {
      let is_full = real.len() >= self.limit;
      let (Some(&newest), Some(&oldest)) = (real.first(), real.last()) else {
         return match self.part {
            Part::Latest => true,
            Part::Before(anchor) => id < anchor,
            Part::After(anchor) => id > anchor,
            Part::Around => false,
         };
      };
      match self.part {
         Part::Latest => !is_full || id > oldest,
         Part::Before(anchor) => id < anchor && (!is_full || id > oldest),
         Part::After(anchor) => id > anchor && (!is_full || id < newest),
         Part::Around => id > oldest && id < newest,
      }
   }

   /// How many messages may be added. Discord takes a page with fewer messages
   /// than it asked for as the end of the channel, and that has to stay so.
   fn room(self, real: usize) -> usize {
      if real < self.limit {
         (self.limit - 1 - real).min(MAX_ADDED)
      } else {
         MAX_ADDED
      }
   }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Author {
   #[serde(skip_serializing_if = "Option::is_none")]
   id:                     Option<String>,
   username:               String,
   global_name:            Option<String>,
   avatar:                 Option<String>,
   discriminator:          Option<String>,
   #[serde(skip_serializing_if = "Option::is_none")]
   bot:                    Option<bool>,
   #[serde(skip_serializing_if = "Option::is_none")]
   system:                 Option<bool>,
   #[serde(skip_serializing_if = "Option::is_none")]
   public_flags:           Option<u64>,
   #[serde(skip_serializing_if = "Option::is_none")]
   avatar_decoration_data: Option<Value>,
   #[serde(skip_serializing_if = "Option::is_none")]
   primary_guild:          Option<Value>,
   #[serde(skip_serializing_if = "Option::is_none")]
   collectibles:           Option<Value>,
   #[serde(skip_serializing_if = "Option::is_none")]
   display_name_styles:    Option<Value>,
}

impl Author {
   fn complete(&mut self) {
      self.discriminator.get_or_insert_with(|| "0".to_owned());
   }
}

/// What `keepDeleted` saves of a message; see `kept.rs` there.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Saved {
   author:             Option<Author>,
   /// The name of the author in the server.
   nick:               Option<String>,
   content:            String,
   #[serde(rename = "type")]
   kind:               u64,
   flags:              u64,
   edited_timestamp:   Option<String>,
   attachments:        Vec<Value>,
   embeds:             Vec<Value>,
   components:         Vec<Value>,
   sticker_items:      Vec<Value>,
   mentions:           Vec<Author>,
   mention_roles:      Vec<Value>,
   mention_everyone:   bool,
   message_reference:  Option<Value>,
   referenced_message: Option<Value>,
   message_snapshots:  Vec<Value>,
   poll:               Option<Value>,
   webhook_id:         Option<String>,
   application_id:     Option<String>,
}

/// A deleted message as the server would send it.
#[derive(Serialize)]
struct Message<'a> {
   id:                 String,
   channel_id:         String,
   #[serde(rename = "type")]
   kind:               u64,
   flags:              u64,
   content:            &'a str,
   timestamp:          String,
   edited_timestamp:   Option<&'a str>,
   author:             &'a RawValue,
   attachments:        &'a [Value],
   embeds:             &'a [Value],
   components:         &'a [Value],
   mentions:           &'a [Author],
   mention_roles:      &'a [Value],
   mention_everyone:   bool,
   pinned:             bool,
   tts:                bool,
   #[serde(skip_serializing_if = "<[Value]>::is_empty")]
   sticker_items:      &'a [Value],
   #[serde(skip_serializing_if = "Option::is_none")]
   message_reference:  Option<&'a Value>,
   #[serde(skip_serializing_if = "Option::is_none")]
   referenced_message: Option<&'a Value>,
   #[serde(skip_serializing_if = "<[Value]>::is_empty")]
   message_snapshots:  &'a [Value],
   #[serde(skip_serializing_if = "Option::is_none")]
   poll:               Option<&'a Value>,
   #[serde(skip_serializing_if = "Option::is_none")]
   webhook_id:         Option<&'a str>,
   #[serde(skip_serializing_if = "Option::is_none")]
   application_id:     Option<&'a str>,
   /// Tells `keepDeleted` how to mark it. Discord ignores what it does not
   /// know.
   phencord_deleted:   &'a str,
}

/// How a line of the log is written; see `entry.rs` of `keepDeleted`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
   Json,
   /// `name, files, user, picture, text`, with escapes.
   Fields,
   /// `name, files, text`: the first version did not save who it was.
   Named,
}

/// A line of the log: a deleted message that may be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line {
   id:     u64,
   look:   char,
   format: Format,
   rest:   String,
}

/// The deleted messages of `channel` in the entries of `keepDeleted`, logged at
/// `oldest` or later in seconds, the newest message first.
pub(super) fn lines_of(entries: &BTreeMap<String, String>, channel: u64, oldest: u64) -> Vec<Line> {
   // By message, with the number of its block: the newer one of two counts.
   let mut found: BTreeMap<u64, (u32, Option<Line>)> = BTreeMap::new();
   let blocks = entries.iter().filter(|(key, _)| key.starts_with("log."));
   for (_, block) in blocks {
      let mut lines = block.split('\n');
      let Some(number) = lines.next().and_then(|n| n.parse().ok()) else {
         continue;
      };
      for (id, line) in lines.filter_map(|line| read_line(line, channel, oldest)) {
         let known = found.entry(id).or_insert((number, None));
         if known.0 <= number {
            *known = (number, line);
         }
      }
   }
   let lines = found.into_values().rev();
   lines.filter_map(|(_, line)| line).collect()
}

/// Whether the message was deleted and then cleared, or is too old by now:
/// Discord may drop it for good.
pub(super) fn is_cleared(entries: &BTreeMap<String, String>, id: u64) -> bool {
   let id = id.to_string();
   let blocks = entries.iter().filter(|(key, _)| key.starts_with("log."));
   let looks = blocks.filter_map(|(_, block)| {
      let (number, lines) = block.split_once('\n')?;
      let mut fields = lines.split('\n').find_map(|line| {
         let fields = line.strip_prefix(&*id)?.strip_prefix('\t')?;
         Some(fields.split('\t'))
      })?;
      Some((number.parse::<u32>().ok()?, fields.nth(2)?))
   });
   looks.max().is_some_and(|(_, look)| look == "G")
}

/// The message of a line in this channel; None inside if it was cleared or
/// cannot be given back.
fn read_line(line: &str, channel: u64, oldest: u64) -> Option<(u64, Option<Line>)> {
   let mut fields = line.splitn(5, '\t');
   let id: u64 = fields.next()?.parse().ok()?;
   let logged: u64 = fields.next()?.parse().ok()?;
   if fields.next()?.parse() != Ok(channel) {
      return None;
   }
   let head = fields.next()?;
   let rest = fields.next().unwrap_or_default();
   let look = head.chars().next().filter(|look| matches!(look, 'R' | 'P'));
   let format = match head.get(1..) {
      Some("*") => Some(Format::Json),
      Some("+") => Some(Format::Fields),
      Some("") if !rest.is_empty() => Some(Format::Named),
      _ => None,
   };
   let line = look.zip(format).filter(|_| logged >= oldest);
   Some((
      id,
      line.map(|(look, format)| {
         Line {
            id,
            look,
            format,
            rest: rest.to_owned(),
         }
      }),
   ))
}

/// Undoes `push_field` of the log.
fn unescape(field: &str) -> String {
   let mut out = String::with_capacity(field.len());
   let mut chars = field.chars();
   while let Some(c) = chars.next() {
      match c {
         '\\' => {
            match chars.next() {
               Some('n') => out.push('\n'),
               Some('t') => out.push('\t'),
               Some('\\') => out.push('\\'),
               _ => {},
            }
         },
         c => out.push(c),
      }
   }
   out
}

impl Line {
   fn saved(&self) -> Option<Saved> {
      if self.format == Format::Json {
         return serde_json::from_str(&self.rest).ok();
      }
      let has_user = self.format == Format::Fields;
      let count = if has_user { 5 } else { 3 };
      let mut fields = self.rest.splitn(count, '\t').map(unescape);
      let (name, files) = (fields.next()?, fields.next()?);
      let (user, avatar) = if has_user {
         (fields.next()?, fields.next()?)
      } else {
         (String::new(), String::new())
      };
      let mut content = fields.next()?;
      if name.is_empty() {
         return None;
      }
      if !files.is_empty() {
         if !content.is_empty() {
            content.push('\n');
         }
         content.push_str(&files);
      }
      Some(Saved {
         author: Some(Author {
            id: Some(user).filter(|user| !matches!(&**user, "" | "0")),
            username: name.clone(),
            global_name: Some(name),
            avatar: Some(avatar).filter(|avatar| !avatar.is_empty()),
            ..Author::default()
         }),
         content,
         ..Saved::default()
      })
   }

   /// Whether it says who wrote the message only by name.
   fn has_only_name(&self) -> bool {
      self.format == Format::Named
         || (self.format == Format::Fields && self.rest.split('\t').nth(2) == Some("0"))
   }

   /// The message as JSON. `authors` are those of the page: what was saved may
   /// be an old name or picture, and Discord would take it over.
   fn to_message(
      &self,
      channel: u64,
      authors: &HashMap<Cow<'_, str>, &RawValue>,
      names: &Names,
   ) -> Option<Box<RawValue>> {
      let mut saved = self.saved()?;
      let mut author = saved.author.take()?;
      if author.id.is_none() && self.has_only_name() {
         match names.0.get(&author.username) {
            Some(Some((id, avatar))) => {
               author.id = Some(id.clone());
               author.avatar.clone_from(avatar);
            },
            _ => author.id = Some(stand_in(&author.username).to_string()),
         }
      }
      author.complete();
      saved.mentions.iter_mut().for_each(Author::complete);
      let user = author.id.as_deref()?;
      user.parse::<u64>().ok().filter(|&id| id != 0)?;
      let own;
      // A webhook has another name in each message.
      let known = authors.get(user).filter(|_| saved.webhook_id.is_none());
      let author = if let Some(&known) = known {
         known
      } else {
         own = serde_json::value::to_raw_value(&author).ok()?;
         &own
      };
      let look = self.look.to_string();
      serde_json::value::to_raw_value(&Message {
         id: self.id.to_string(),
         channel_id: channel.to_string(),
         kind: saved.kind,
         flags: saved.flags,
         content: &saved.content,
         timestamp: timestamp(self.id),
         edited_timestamp: saved.edited_timestamp.as_deref(),
         author,
         attachments: &saved.attachments,
         embeds: &saved.embeds,
         components: &saved.components,
         mentions: &saved.mentions,
         mention_roles: &saved.mention_roles,
         mention_everyone: saved.mention_everyone,
         pinned: false,
         tts: false,
         sticker_items: &saved.sticker_items,
         message_reference: saved.message_reference.as_ref(),
         referenced_message: saved.referenced_message.as_ref(),
         message_snapshots: &saved.message_snapshots,
         poll: saved.poll.as_ref(),
         webhook_id: saved.webhook_id.as_deref(),
         application_id: saved.application_id.as_deref(),
         phencord_deleted: &look,
      })
      .ok()
   }
}

#[derive(Deserialize)]
struct Head<'a> {
   #[serde(borrow)]
   id:         Cow<'a, str>,
   #[serde(borrow)]
   channel_id: Cow<'a, str>,
   #[serde(borrow)]
   author:     &'a RawValue,
}

#[derive(Deserialize)]
struct UserHead<'a> {
   #[serde(borrow)]
   id: Cow<'a, str>,
}

/// The id and picture behind each name, None if several people have it.
#[derive(Default)]
struct Names(HashMap<String, Option<(String, Option<String>)>>);

impl Names {
   fn add(&mut self, author: Author, nick: Option<String>) {
      let Some(id) = author.id else {
         return;
      };
      for name in [Some(author.username), author.global_name, nick] {
         let Some(name) = name.filter(|name| !name.is_empty()) else {
            continue;
         };
         let known = self
            .0
            .entry(name)
            .or_insert_with(|| Some((id.clone(), author.avatar.clone())));
         if known.as_ref().is_some_and(|(other, _)| *other != id) {
            *known = None;
         }
      }
   }

   /// The people in the page and those who wrote `lines`.
   fn of(page: &[&RawValue], lines: &[Line]) -> Self {
      let mut names = Self::default();
      for author in page {
         if let Ok(author) = serde_json::from_str(author.get()) {
            names.add(author, None);
         }
      }
      for saved in lines.iter().filter_map(Line::saved) {
         // A webhook has any name.
         if let Some(author) = saved.author.filter(|_| saved.webhook_id.is_none()) {
            names.add(author, saved.nick);
         }
      }
      names
   }
}

/// The id of somebody of whom only the name is known: always the same, and far
/// below that of any account.
fn stand_in(name: &str) -> u64 {
   let hash = name.bytes().fold(0xCBF2_9CE4_8422_2325_u64, |hash, byte| {
      (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
   });
   (hash >> 24) | 1
}

/// A page with the deleted messages in it.
#[derive(Debug, Default)]
pub(super) struct Merged {
   /// Empty if nothing was added.
   pub body:  String,
   /// The messages that were added.
   pub added: Vec<u64>,
}

/// Adds `lines`, the newest first, to the page `body`. None if the page is not
/// what is expected.
pub(super) fn merge(body: &str, page: Page, lines: &[Line]) -> Option<Merged> {
   if lines.is_empty() {
      return Some(Merged::default());
   }
   let real: Vec<&RawValue> = serde_json::from_str(body).ok()?;
   let mut ids = Vec::with_capacity(real.len());
   let mut authors = HashMap::new();
   for message in &real {
      let head: Head<'_> = serde_json::from_str(message.get()).ok()?;
      let id: u64 = head.id.parse().ok()?;
      let is_next = ids.last().is_none_or(|&last| id < last);
      if !is_next || head.channel_id.parse() != Ok(page.channel) {
         return None;
      }
      ids.push(id);
      let user: UserHead<'_> = serde_json::from_str(head.author.get()).ok()?;
      authors.entry(user.id).or_insert(head.author);
   }
   let names = if lines.iter().any(Line::has_only_name) {
      Names::of(&authors.values().copied().collect::<Vec<_>>(), lines)
   } else {
      Names::default()
   };
   let added: Vec<(u64, Box<RawValue>)> = lines
      .iter()
      .filter(|line| page.has_room_for(line.id, &ids))
      .filter(|line| ids.binary_search_by(|id| line.id.cmp(id)).is_err())
      .filter_map(|line| Some((line.id, line.to_message(page.channel, &authors, &names)?)))
      .take(page.room(ids.len()))
      .collect();
   if added.is_empty() {
      return Some(Merged::default());
   }
   let mut all: Vec<(u64, &RawValue)> = ids.into_iter().zip(real).collect();
   all.extend(added.iter().map(|(id, message)| (*id, &**message)));
   all.sort_unstable_by_key(|&(id, _)| std::cmp::Reverse(id));
   let all: Vec<&RawValue> = all.into_iter().map(|(_, message)| message).collect();
   Some(Merged {
      body:  serde_json::to_string(&all).ok()?,
      added: added.iter().map(|&(id, _)| id).collect(),
   })
}

/// When the message with this id was sent, as the server writes it.
fn timestamp(id: u64) -> String {
   let ms = (id >> 22) + DISCORD_EPOCH_MS;
   let (day, in_day) = (ms / 86_400_000, ms % 86_400_000);
   let (year, month, date) = civil(day);
   let secs = in_day / 1_000;
   format!(
      "{year:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}.{:03}000+00:00",
      secs / 3_600,
      secs / 60 % 60,
      secs % 60,
      in_day % 1_000
   )
}

/// Year, month and day, from the days since 1970 (Howard Hinnant's algorithm).
fn civil(days: u64) -> (u64, u64, u64) {
   let z = days + 719_468;
   let (era, doe) = (z / 146_097, z % 146_097);
   let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   (
      yoe + era * 400 + u64::from(month <= 2),
      month,
      doy - (153 * mp + 2) / 5 + 1,
   )
}

#[cfg(test)]
#[path = "message_page_tests.rs"]
mod tests;
