//! How deleted messages are drawn that Discord itself does not have any more,
//! after a restart, and that the host has not given back yet or cannot. They
//! stand below the message before them, and the host draws them.

use phencord_sdk::{
   UiBoxSpec,
   UiElement,
   UiIconSpec,
   UiLeafElement,
   UiOp,
   UiTextSpec,
};

use crate::kept::{
   Text,
   cut,
};

/// Messages drawn below one other, the newest.
pub const MAX_SHOWN: usize = 6;
/// Text drawn below one message; each frame it has to be made anew.
pub const MAX_BYTES: usize = 6_000;
/// The host takes 512 bytes per text and 16 children per column: the kind, name
/// and time are the others.
const MAX_PART_BYTES: usize = 500;
const MAX_PARTS: usize = 13;
const LOST: &str = "KeepDeleted:lost:";

/// Discord shows the author again after this many seconds.
const GROUP_SECS: i64 = 7 * 60;

/// A deleted message with the time to show; `red` if it needs a background.
pub struct Missing {
   pub text: Text,
   pub sent: i64,
   pub time: String,
   pub red:  bool,
}

/// The author and the time of a message.
#[derive(Clone, Copy)]
pub struct Sent<'a> {
   pub user: u64,
   pub name: &'a str,
   pub at:   i64,
}

impl Sent<'_> {
   /// Whether a message right after this one is shown without its author.
   fn is_followed_by(self, next: Sent<'_>) -> bool {
      let same = if self.user == 0 || next.user == 0 {
         !self.name.is_empty() && self.name == next.name
      } else {
         self.user == next.user
      };
      same && next.at - self.at < GROUP_SECS
   }
}

/// An element for the host, which draws it like a message of Discord; see
/// `phencord_host::gpui::lost_message`.
fn element<'a>(kind: &str, texts: impl IntoIterator<Item = &'a str>) -> UiOp {
   let icon = UiLeafElement::Icon(UiIconSpec {
      icon_name: format!("{LOST}{kind}"),
      size_px:   None,
      color:     None,
      tooltip:   None,
   });
   let texts = texts.into_iter().map(|text| {
      UiLeafElement::Text(UiTextSpec {
         text:         text.to_owned(),
         color:        None,
         font_size_px: None,
         bold:         false,
         tooltip:      None,
      })
   });
   UiOp::PushElement(UiElement::Column(UiBoxSpec {
      gap_px:     None,
      padding_px: None,
      children:   std::iter::once(icon).chain(texts).collect(),
   }))
}

/// All a message says, at most about `bytes` of it.
fn body(message: &Text, bytes: usize) -> String {
   let mut out = cut(&message.content, bytes).to_owned();
   if out.len() < message.content.len() {
      out.push('…');
   } else if !message.extra.is_empty() {
      if !out.is_empty() {
         out.push('\n');
      }
      out.push_str(&message.extra);
   }
   out
}

/// Cuts a text into parts the host takes and joins again.
fn parts(mut text: &str) -> impl Iterator<Item = &str> {
   std::iter::from_fn(move || {
      let part = cut(text, MAX_PART_BYTES);
      text = &text[part.len()..];
      (!part.is_empty()).then_some(part)
   })
   .take(MAX_PARTS)
}

/// Draws `missing` at the end of the message `before` them; `more` were left
/// out between.
pub fn draw(before: Option<Sent<'_>>, missing: &[Missing], more: usize) -> Vec<UiOp> {
   let mut ops = Vec::with_capacity(missing.len() + 1);
   let mut last = before;
   if more > 0 {
      let hint = format!("{more} more deleted messages");
      ops.push(element("hint", [hint.as_str()]));
      last = None;
   }
   for (number, one) in missing.iter().enumerate() {
      let sent = Sent {
         user: one.text.user,
         name: &one.text.name,
         at:   one.sent,
      };
      let look = if one.red { "R" } else { "P" };
      let text = body(&one.text, MAX_BYTES / missing.len());
      if last.is_some_and(|last| last.is_followed_by(sent)) {
         ops.push(element(look, parts(&text)));
      } else {
         let kind = format!("{look}:{number}:{}:{}", one.text.user, one.text.avatar);
         let author = [cut(&one.text.name, MAX_PART_BYTES), one.time.as_str()];
         ops.push(element(&kind, author.into_iter().chain(parts(&text))));
      }
      last = Some(sent);
   }
   ops
}

/// Unix time in seconds of the message with this id.
pub fn sent_at(id: u64) -> i64 {
   const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
   i64::try_from(((id >> 22) + DISCORD_EPOCH_MS) / 1_000).unwrap_or(0)
}

/// `14:05` for today; both times are local ones, in seconds.
pub fn when(sent: i64, now: i64) -> String {
   const DAY: i64 = 86_400;
   let clock = sent.rem_euclid(DAY) / 60;
   let clock = format!("{:02}:{:02}", clock / 60, clock % 60);
   let day = sent.div_euclid(DAY);
   match now.div_euclid(DAY) - day {
      0 => clock,
      1 => format!("Yesterday at {clock}"),
      _ => {
         let (y, m, d) = date(day);
         format!("{d:02}/{m:02}/{y} {clock}")
      },
   }
}

/// Year, month and day, from the days since 1970 (Howard Hinnant's algorithm).
fn date(days: i64) -> (i64, i64, i64) {
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   (year, month, doy - (153 * mp + 2) / 5 + 1)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn times_read_like_discords() {
      let at = |d: i64, h: i64, m: i64| d * 86_400 + h * 3_600 + m * 60;
      assert_eq!(when(at(20_811, 9, 5), at(20_811, 23, 0)), "09:05");
      assert_eq!(
         when(at(20_811, 23, 59), at(20_812, 0, 1)),
         "Yesterday at 23:59"
      );
      assert_eq!(when(at(20_811, 0, 0), at(20_900, 0, 0)), "24/12/2026 00:00");
      assert_eq!(date(11_016), (2000, 2, 29));
   }

   #[test]
   fn long_messages_stay_within_what_the_host_takes() {
      let mut message = Text {
         content: "wörter 🎉 ".repeat(900),
         extra: "[a.png]".to_owned(),
         ..Text::default()
      };
      let text = body(&message, MAX_BYTES);
      assert!(text.ends_with('…') && text.len() <= MAX_BYTES + 3);
      let all: Vec<&str> = parts(&text).collect();
      assert!(all.len() <= MAX_PARTS && all.iter().all(|p| p.len() <= 512));
      assert_eq!(all.concat(), text, "nothing is lost");
      message.content = "a\n\nb".to_owned();
      assert_eq!(body(&message, 100), "a\n\nb\n[a.png]");
      message.content.clear();
      assert_eq!(body(&message, 100), "[a.png]");
   }

   #[test]
   fn the_author_is_shown_again_after_a_while() {
      let sent = |user, name, at| Sent { user, name, at };
      let first = sent(1, "a", 1_000);
      assert!(first.is_followed_by(sent(1, "b", 1_419)));
      assert!(!first.is_followed_by(sent(1, "a", 1_420)));
      assert!(!first.is_followed_by(sent(2, "a", 1_001)));
      assert!(first.is_followed_by(sent(0, "a", 1_001)), "an old line");
      assert!(!sent(0, "", 1).is_followed_by(sent(0, "", 1)));
   }
}
