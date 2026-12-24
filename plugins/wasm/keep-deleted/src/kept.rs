//! What is kept of a message, as Discord's own JSON without what says nothing.
//! The host reads it from the log to give the message back to Discord, see
//! `phencord_host::plugin_bus::message_page`. The ids of the message and of its
//! channel, and the time, are left out: the log has them already.

use std::borrow::Cow;

use serde::{
   Deserialize,
   Serialize,
};
use serde_json::value::RawValue;

use crate::entry::Look;

/// Longest text Discord allows, in bytes.
const MAX_CONTENT_BYTES: usize = 16 * 1024;
/// Limits for the parts taken as they are; longer ones are left out.
const MAX_FILES_BYTES: usize = 8 * 1024;
const MAX_PART_BYTES: usize = 4 * 1024;
const MAX_SMALL_BYTES: usize = 512;
const MAX_MENTIONS: usize = 20;
/// One message in the log, with room for the other fields of the line.
const MAX_BYTES: usize = 40 * 1024;
/// Fits into [`MAX_BYTES`] whatever has to be escaped.
const SHORT_CONTENT_BYTES: usize = 6_000;
const FLAG_EPHEMERAL: u64 = 1 << 6;

/// A message by its channel and its own id.
pub type Place = (u64, u64);
type Part<'a> = Option<&'a RawValue>;

#[derive(Deserialize)]
struct Head<'a> {
   #[serde(borrow)]
   id:               Cow<'a, str>,
   #[serde(borrow)]
   channel_id:       Cow<'a, str>,
   #[serde(default, borrow)]
   member:           Option<Member<'a>>,
   /// Set by the host in a message it gave back.
   #[serde(default, borrow)]
   phencord_deleted: Option<Cow<'a, str>>,
   /// The host does not keep it when it is deleted.
   #[serde(default)]
   phencord_ignored: bool,
}

#[derive(Deserialize)]
struct Member<'a> {
   #[serde(default, borrow)]
   nick: Option<Cow<'a, str>>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct User<'a> {
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   id:                     Option<Cow<'a, str>>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   username:               Option<Cow<'a, str>>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   global_name:            Option<Cow<'a, str>>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   avatar:                 Option<Cow<'a, str>>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   discriminator:          Option<Cow<'a, str>>,
   #[serde(skip_serializing_if = "Option::is_none")]
   bot:                    Option<bool>,
   #[serde(skip_serializing_if = "Option::is_none")]
   system:                 Option<bool>,
   #[serde(skip_serializing_if = "Option::is_none")]
   public_flags:           Option<u64>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   avatar_decoration_data: Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   primary_guild:          Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   collectibles:           Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   display_name_styles:    Part<'a>,
}

impl User<'_> {
   fn slim(&mut self) {
      self.discriminator.take_if(|d| d == "0");
      self.bot.take_if(|bot| !*bot);
      self.system.take_if(|system| !*system);
      self.public_flags.take_if(|flags| *flags == 0);
      for part in [
         &mut self.avatar_decoration_data,
         &mut self.primary_guild,
         &mut self.collectibles,
         &mut self.display_name_styles,
      ] {
         limit(part, MAX_SMALL_BYTES);
      }
   }

   fn name(&self) -> &str {
      let name = self.global_name.as_deref().or(self.username.as_deref());
      name.unwrap_or("Unknown User")
   }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Kept<'a> {
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   author:             Option<User<'a>>,
   /// The name of the author in the server. Discord knows it by itself.
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   nick:               Option<Cow<'a, str>>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   content:            Option<Cow<'a, str>>,
   #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
   kind:               Option<u64>,
   #[serde(skip_serializing_if = "Option::is_none")]
   flags:              Option<u64>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   edited_timestamp:   Option<Cow<'a, str>>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   attachments:        Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   sticker_items:      Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   embeds:             Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   components:         Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   mentions:           Option<Vec<User<'a>>>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   mention_roles:      Part<'a>,
   #[serde(skip_serializing_if = "Option::is_none")]
   mention_everyone:   Option<bool>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   message_reference:  Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   referenced_message: Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   message_snapshots:  Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   poll:               Part<'a>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   webhook_id:         Option<Cow<'a, str>>,
   #[serde(borrow, skip_serializing_if = "Option::is_none")]
   application_id:     Option<Cow<'a, str>>,
}

impl Kept<'_> {
   fn slim(&mut self) {
      if let Some(author) = &mut self.author {
         author.slim();
      }
      if let Some(content) = &mut self.content {
         shorten(content, MAX_CONTENT_BYTES);
      }
      self.kind.take_if(|kind| *kind == 0);
      self.flags.take_if(|flags| *flags == 0);
      self.mention_everyone.take_if(|all| !*all);
      if let Some(mentions) = &mut self.mentions {
         mentions.truncate(MAX_MENTIONS);
         mentions.iter_mut().for_each(User::slim);
      }
      self.mentions.take_if(|mentions| mentions.is_empty());
      limit(&mut self.attachments, MAX_FILES_BYTES);
      limit(&mut self.message_reference, MAX_SMALL_BYTES);
      limit(&mut self.mention_roles, MAX_SMALL_BYTES);
      for part in [
         &mut self.sticker_items,
         &mut self.embeds,
         &mut self.components,
         &mut self.referenced_message,
         &mut self.message_snapshots,
         &mut self.poll,
      ] {
         limit(part, MAX_PART_BYTES);
      }
   }
}

/// Leaves out a part that says nothing, is too long or would end the line.
fn limit(part: &mut Part<'_>, bytes: usize) {
   part.take_if(|json| {
      let json = json.get();
      json.len() > bytes
         || matches!(json, "[]" | "{}" | "null")
         || json.bytes().any(|b| b.is_ascii_control())
   });
}

fn shorten(text: &mut Cow<'_, str>, bytes: usize) {
   if text.len() > bytes {
      *text = Cow::Owned(cut(text, bytes).to_owned());
   }
}

/// The start of `text`, at most `bytes` long.
pub fn cut(text: &str, bytes: usize) -> &str {
   let mut end = bytes.min(text.len());
   while !text.is_char_boundary(end) {
      end -= 1;
   }
   &text[..end]
}

/// A message Discord parses.
pub struct Read {
   pub place: Place,
   /// None for an update without a text.
   pub json:  Option<String>,
   /// The host gave it back, and it looks like this.
   pub look:  Option<Look>,
}

pub fn read(json: &str) -> Option<Read> {
   let head: Head<'_> = serde_json::from_str(json).ok()?;
   if head.phencord_ignored {
      return None;
   }
   let mut kept: Kept<'_> = serde_json::from_str(json).ok()?;
   if kept.flags.unwrap_or(0) & FLAG_EPHEMERAL != 0 {
      return None;
   }
   let place = (head.channel_id.parse().ok()?, head.id.parse().ok()?);
   let look = head.phencord_deleted.as_deref().and_then(Look::from_letter);
   let says = kept.author.is_some() && kept.content.is_some();
   kept.nick = head.member.and_then(|member| member.nick);
   Some(Read {
      place,
      json: says.then(|| to_json(kept)).flatten(),
      look,
   })
}

fn to_json(mut kept: Kept<'_>) -> Option<String> {
   kept.slim();
   let json = serde_json::to_string(&kept).ok()?;
   if json.len() <= MAX_BYTES {
      return Some(json);
   }
   let mut content = kept.content.unwrap_or_default();
   shorten(&mut content, SHORT_CONTENT_BYTES);
   let short = Kept {
      author: kept.author,
      content: Some(content),
      ..Kept::default()
   };
   let json = serde_json::to_string(&short).ok()?;
   (json.len() <= MAX_BYTES).then_some(json)
}

/// What is drawn of a message that Discord does not have.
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

#[derive(Deserialize)]
struct Named<'a> {
   #[serde(default, borrow)]
   filename: Option<Cow<'a, str>>,
   #[serde(default, borrow)]
   name:     Option<Cow<'a, str>>,
}

fn named(part: Part<'_>) -> Vec<Named<'_>> {
   part
      .and_then(|json| serde_json::from_str(json.get()).ok())
      .unwrap_or_default()
}

/// Reads what [`read`] made; of the text at most about `bytes`.
pub fn text(json: &str, bytes: usize) -> Option<Text> {
   let kept: Kept<'_> = serde_json::from_str(json).ok()?;
   let author = kept.author?;
   let content = kept.content.unwrap_or_default();
   let mut extra: Vec<String> = Vec::new();
   for file in named(kept.attachments).iter().take(10) {
      extra.push(format!("[{}]", file.filename.as_deref().unwrap_or("File")));
   }
   for sticker in named(kept.sticker_items).iter().take(3) {
      let name = sticker.name.as_deref().unwrap_or_default();
      extra.push(format!("[Sticker: {name}]"));
   }
   if content.is_empty() && extra.is_empty() {
      if kept.message_snapshots.is_some() {
         extra.push("[Forwarded message]".to_owned());
      } else if kept.embeds.is_some() {
         extra.push("[Embed]".to_owned());
      }
   }
   let mentions = kept.mentions.unwrap_or_default();
   Some(Text {
      name:    kept.nick.as_deref().unwrap_or(author.name()).to_owned(),
      user:    author
         .id
         .as_deref()
         .and_then(|id| id.parse().ok())
         .unwrap_or(0),
      avatar:  cut(author.avatar.as_deref().unwrap_or_default(), 64).to_owned(),
      content: plain(cut(&content, bytes), &mentions),
      extra:   cut(&extra.join("\n"), 1_024).to_owned(),
   })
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
