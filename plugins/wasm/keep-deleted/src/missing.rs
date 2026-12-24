//! How deleted messages are drawn that Discord itself does not have any more,
//! after a restart. They stand below the message before them, as text: a plugin
//! cannot give a message back to Discord.

use phencord_sdk::{
   UiBoxSpec,
   UiColor,
   UiElement,
   UiLeafElement,
   UiOp,
   UiTextSpec,
};

use crate::known::{
   Text,
   cut,
};

/// Messages drawn below one other, the newest.
pub const MAX_SHOWN: usize = 6;
/// Text drawn below one message; each frame it has to be made anew.
pub const MAX_BYTES: usize = 6_000;
/// The host takes 512 bytes per text and 16 texts per column.
const MAX_LINE_BYTES: usize = 500;
const MAX_LINES: usize = 15;

fn text(text: String, color: &str, size: Option<f32>, bold: bool) -> UiLeafElement {
   UiLeafElement::Text(UiTextSpec {
      text,
      color: Some(UiColor::SemanticToken(color.to_owned())),
      font_size_px: size,
      bold,
      tooltip: None,
   })
}

/// Cuts a message into texts the host takes.
fn lines(message: &Text, mut left: usize) -> Vec<String> {
   let mut out = Vec::new();
   let all = message.content.split('\n').chain(message.extra.split('\n'));
   for mut line in all.filter(|line| !line.trim().is_empty()) {
      while !line.is_empty() {
         if out.len() == MAX_LINES || left == 0 {
            out.push("…".to_owned());
            return out;
         }
         let mut part = cut(line, MAX_LINE_BYTES.min(left));
         if part.is_empty() {
            left = 0;
            continue;
         }
         if part.len() < line.len() {
            part = part.rfind(' ').map_or(part, |at| &part[..=at]);
         }
         left -= part.len();
         line = &line[part.len()..];
         out.push(part.trim_end().to_owned());
      }
   }
   out
}

/// A deleted message with the time to show; `red` as it is marked.
pub struct Missing {
   pub text: Text,
   pub time: String,
   pub red:  bool,
}

/// Draws `missing` at the end of a message; `more` were left out before them.
pub fn draw(missing: &[Missing], more: usize) -> Vec<UiOp> {
   let mut ops = Vec::with_capacity(missing.len() * 2 + 1);
   if more > 0 {
      let hint = format!("{more} more deleted messages");
      ops.push(UiOp::PushElement(UiElement::Leaf(text(
         hint,
         "text-muted",
         Some(12.0),
         false,
      ))));
   }
   for one in missing {
      let color = if one.red {
         "text-danger"
      } else {
         "text-normal"
      };
      ops.push(UiOp::PushElement(UiElement::Row(UiBoxSpec {
         gap_px:     Some(8.0),
         padding_px: None,
         children:   vec![
            text(one.text.name.clone(), "text-strong", None, true),
            text(one.time.clone(), "text-muted", Some(12.0), false),
         ],
      })));
      ops.push(UiOp::PushElement(UiElement::Column(UiBoxSpec {
         gap_px:     Some(2.0),
         padding_px: None,
         children:   lines(&one.text, MAX_BYTES / missing.len())
            .into_iter()
            .map(|line| text(line, color, None, false))
            .collect(),
      })));
   }
   ops
}

/// Unix time in seconds of the message with this id.
pub fn sent_at(id: u64) -> i64 {
   const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
   i64::try_from(((id >> 22) + DISCORD_EPOCH_MS) / 1_000).unwrap_or(0)
}

/// `Today at 14:05`; both times are local ones, in seconds.
pub fn when(sent: i64, now: i64) -> String {
   const DAY: i64 = 86_400;
   let clock = sent.rem_euclid(DAY) / 60;
   let clock = format!("{:02}:{:02}", clock / 60, clock % 60);
   let day = sent.div_euclid(DAY);
   match now.div_euclid(DAY) - day {
      0 => format!("Today at {clock}"),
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
      assert_eq!(when(at(20_811, 9, 5), at(20_811, 23, 0)), "Today at 09:05");
      assert_eq!(
         when(at(20_811, 23, 59), at(20_812, 0, 1)),
         "Yesterday at 23:59"
      );
      assert_eq!(when(at(20_811, 0, 0), at(20_900, 0, 0)), "24/12/2026 00:00");
      assert_eq!(date(11_016), (2000, 2, 29));
   }

   #[test]
   fn long_messages_stay_within_what_the_host_takes() {
      let message = Text {
         name:    String::new(),
         content: "wörter 🎉 ".repeat(900),
         extra:   "[a.png]".to_owned(),
      };
      let all = lines(&message, MAX_BYTES);
      assert!(all.len() <= MAX_LINES + 1);
      assert!(all.iter().all(|l| l.len() <= 512));
      assert_eq!(all.last().map(String::as_str), Some("…"));
      assert_eq!(lines(&message, 0), ["…"]);
      assert_eq!(
         lines(
            &Text {
               name:    String::new(),
               content: "a\n\nb".to_owned(),
               extra:   "[c]".to_owned(),
            },
            100
         ),
         ["a", "b", "[c]"]
      );
      let emoji = Text {
         content: "🎉".repeat(300),
         ..Text::default()
      };
      assert_eq!(lines(&emoji, 6), ["🎉", "…"], "never within a character");
   }
}
