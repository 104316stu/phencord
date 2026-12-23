//! Bios as their owner sees them, as far as text can be drawn here: no place in
//! Discord's text styles is known for italic, so only the signs for it go away.

use super::diff::{
   MAX_PIECES,
   is_right_to_left,
};
use crate::actions::validate_open_url;

const TEXT_PX: f32 = 14.0;
const HEADING_PX: f32 = 16.0;
const SMALL_PX: f32 = 12.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Look<'a> {
   bold:      bool,
   underline: bool,
   strike:    bool,
   code:      bool,
   link:      Option<&'a str>,
}

/// Text that is drawn, and wrapped, in one go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Span {
   pub(super) text:      String,
   pub(super) bold:      bool,
   pub(super) underline: bool,
   pub(super) strike:    bool,
   pub(super) code:      bool,
   /// Address to open, always `https`.
   pub(super) link:      Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct TextLine {
   /// Empty for a blank line.
   pub(super) spans: Vec<Span>,
   pub(super) px:    f32,
   pub(super) muted: bool,
   pub(super) quote: bool,
}

/// No lines for an empty text.
pub(super) fn lines(text: &str) -> Vec<TextLine> {
   let mut out = Vec::new();
   if text.trim().is_empty() {
      return out;
   }
   let mut in_code = false;
   for line in text.split('\n') {
      let trimmed = line.trim();
      if trimmed.starts_with("```") && !trimmed[3..].contains("```") {
         in_code = !in_code;
         continue;
      }
      if in_code {
         let look = Look {
            code: true,
            ..Look::default()
         };
         out.push(finish(vec![(line.to_owned(), look)], TEXT_PX));
         continue;
      }
      out.push(text_line(line));
   }
   out
}

fn text_line(line: &str) -> TextLine {
   let (line, quote) = match line
      .strip_prefix(">>> ")
      .or_else(|| line.strip_prefix("> "))
   {
      Some(rest) => (rest, true),
      None => (line, false),
   };
   let (mut px, mut look, mut muted) = (TEXT_PX, Look::default(), false);
   let mut spans = Vec::new();
   let heading = ["# ", "## ", "### "]
      .iter()
      .find_map(|sign| line.strip_prefix(sign));
   let start = line.trim_start();
   let rest = if let Some(rest) = heading {
      px = HEADING_PX;
      look.bold = true;
      rest.trim_start()
   } else if let Some(rest) = line.strip_prefix("-# ") {
      px = SMALL_PX;
      muted = true;
      rest
   } else if let Some(rest) = start
      .strip_prefix("- ")
      .or_else(|| start.strip_prefix("* "))
   {
      let dot = if start.len() < line.len() {
         "    ◦ "
      } else {
         "• "
      };
      spans.push((dot.to_owned(), look));
      rest
   } else {
      line
   };
   inline(rest, look, &mut spans);
   TextLine {
      muted,
      quote,
      ..finish(spans, px)
   }
}

/// Adds `text` to the last span if it looks the same.
fn push<'a>(out: &mut Vec<(String, Look<'a>)>, text: &str, look: Look<'a>) {
   match out.last_mut() {
      Some((last, l)) if *l == look => last.push_str(text),
      _ if text.is_empty() => {},
      _ => out.push((text.to_owned(), look)),
   }
}

/// What starts at the beginning of a text: its content, how that looks, whether
/// it can hold more signs, and its whole length.
type Found<'a> = (&'a str, Look<'a>, bool, usize);

fn inline<'a>(text: &'a str, look: Look<'a>, out: &mut Vec<(String, Look<'a>)>) {
   let mut at = 0;
   let mut before = None;
   while let Some(c) = text[at..].chars().next() {
      let rest = &text[at..];
      if let Some((inner, inner_look, nested, len)) = special(rest, before, look) {
         if nested {
            inline(inner, inner_look, out);
         } else {
            push(out, inner, inner_look);
         }
         at += len;
         before = text[..at].chars().next_back();
         continue;
      }
      let escaped = rest
         .strip_prefix('\\')
         .and_then(|rest| rest.chars().next())
         .filter(char::is_ascii_punctuation);
      if let Some(sign) = escaped {
         push(out, sign.encode_utf8(&mut [0; 4]), look);
         at += 2;
         before = Some(sign);
         continue;
      }
      push(out, c.encode_utf8(&mut [0; 4]), look);
      at += c.len_utf8();
      before = Some(c);
   }
}

fn special<'a>(rest: &'a str, before: Option<char>, look: Look<'a>) -> Option<Found<'a>> {
   let code = Look { code: true, ..look };
   let to = |address: &'a str| {
      Look {
         link: look.link.or(Some(address).filter(|a| validate_open_url(a))),
         ..look
      }
   };
   for sign in ["```", "``", "`"] {
      if let Some(inner) = between(rest, sign, sign) {
         return Some((inner, code, false, inner.len() + 2 * sign.len()));
      }
   }
   if let Some(inside) = rest.strip_prefix('[') {
      let (title, target) = inside.split_once("](")?;
      let (target, _) = target.split_once(')')?;
      let address = target.trim_start_matches('<').trim_end_matches('>');
      // Like Discord: no title may pass for another address.
      let is_link =
         !title.is_empty() && !title.contains('[') && !title.contains("://") && is_address(address);
      return is_link.then(|| (title, to(address), true, title.len() + target.len() + 4));
   }
   if let Some(address) = between(rest, "<", ">").filter(|inner| is_address(inner)) {
      return Some((address, to(address), false, address.len() + 2));
   }
   let in_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
   if is_address(rest) && !in_word(before) {
      let end = rest
         .find(|c: char| c.is_whitespace() || matches!(c, '<' | ']'))
         .unwrap_or(rest.len());
      let address = rest[..end].trim_end_matches(['.', ',', ':', ';', '!', '?', ')', '*', '_']);
      return Some((address, to(address), false, address.len()));
   }
   for sign in ["***", "**", "__", "~~", "||", "*", "_"] {
      let Some(inner) = between(rest, sign, sign) else {
         continue;
      };
      let len = inner.len() + 2 * sign.len();
      let loose = inner.starts_with(char::is_whitespace) || inner.ends_with(char::is_whitespace);
      let apart = !in_word(before) && !in_word(rest[len..].chars().next());
      if (sign == "*" && loose) || (sign == "_" && !apart) {
         continue;
      }
      let look = Look {
         bold: look.bold || sign.starts_with("**"),
         underline: look.underline || sign == "__",
         strike: look.strike || sign == "~~",
         ..look
      };
      return Some((inner, look, true, len));
   }
   None
}

/// What is between `open`, which `text` has to start with, and `close`.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
   let inner = text.strip_prefix(open)?;
   inner
      .find(close)
      .filter(|end| *end > 0)
      .map(|end| &inner[..end])
}

fn is_address(text: &str) -> bool {
   ["https://", "http://"].iter().any(|start| {
      text
         .strip_prefix(start)
         .is_some_and(|rest| rest.starts_with(char::is_alphanumeric))
   })
}

/// Splits a line of mixed looks into words, as only whole pieces wrap.
fn finish(spans: Vec<(String, Look<'_>)>, px: f32) -> TextLine {
   let span = |text: &str, look: Look<'_>| {
      Span {
         text:      text.to_owned(),
         bold:      look.bold,
         underline: look.underline,
         strike:    look.strike,
         code:      look.code,
         link:      look.link.map(str::to_owned),
      }
   };
   let whole = || {
      let text: String = spans.iter().map(|(text, _)| text.as_str()).collect();
      let look = match spans.as_slice() {
         [(_, look)] => {
            Look {
               underline: false,
               strike: false,
               ..*look
            }
         },
         _ => Look::default(),
      };
      vec![span(text.trim_end(), look)]
   };
   let blank = spans.iter().all(|(text, _)| text.trim().is_empty());
   // Pieces are laid out from left to right.
   // The lines for underlined and struck out text only fit single words.
   let plain = spans.len() == 1 && !spans.iter().any(|(_, l)| l.underline || l.strike);
   let one = plain
      || spans
         .iter()
         .any(|(text, _)| text.chars().any(is_right_to_left));
   let spans = if blank {
      Vec::new()
   } else if one {
      whole()
   } else {
      let words: Vec<Span> = spans
         .iter()
         .flat_map(|(text, look)| text.split_inclusive(' ').map(|word| span(word, *look)))
         .collect();
      if words.len() > MAX_PIECES {
         whole()
      } else {
         words
      }
   };
   TextLine {
      spans,
      px,
      muted: false,
      quote: false,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   /// Spans with `b`, `u`, `s`, `l` and `c` for how they look, `|`
   /// between them.
   fn show(text: &str) -> String {
      let spans: Vec<String> = lines(text)[0]
         .spans
         .iter()
         .map(|s| {
            let look: String = [
               (s.bold, 'b'),
               (s.underline, 'u'),
               (s.strike, 's'),
               (s.link.is_some(), 'l'),
               (s.code, 'c'),
            ]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, c)| *c)
            .collect();
            if look.is_empty() {
               s.text.clone()
            } else {
               format!("{look}({})", s.text)
            }
         })
         .collect();
      spans.join("|")
   }

   #[test]
   fn draws_bold_text_code_and_links() {
      assert_eq!(show("a **b c** d"), "a |b(b )|b(c)| |d");
      assert_eq!(show("***a***"), "b(a)");
      assert_eq!(show("**a *b* c**"), "b(a b c)");
      assert_eq!(show("`**a**`"), "c(**a**)");
      assert_eq!(show("[my site](https://a.b/c)"), "l(my site)");
      assert_eq!(
         show("see https://a.b/c_d_e."),
         "see |l(https://a.b/c_d_e)|."
      );
      assert_eq!(show("<https://a.b>"), "l(https://a.b)");
   }

   #[test]
   fn takes_other_signs_away_only_in_pairs() {
      assert_eq!(show("*a* _b_ ||c||"), "a b c");
      assert_eq!(show("__a b__ ~~c~~"), "u(a )|u(b)| |s(c)");
      for plain in [
         "2 * 3 * 4",
         "a_b_c",
         ":cat_hi: :x_y:",
         "**",
         "a ** b",
         "[x](y)",
         "http://",
      ] {
         assert_eq!(show(plain), plain);
      }
      assert_eq!(show(r"\*a\* \é"), r"*a* \é");
   }

   #[test]
   fn links_open_only_safe_addresses() {
      let link = |text: &str| lines(text)[0].spans[0].link.clone();
      let site = Some("https://a.b/c".to_owned());
      for text in ["https://a.b/c", "<https://a.b/c>", "[x](<https://a.b/c>)"] {
         assert_eq!(link(text), site, "{text}");
      }
      for text in ["http://a.b", "[x](http://a.b)", "[x](file:///c:/a)"] {
         assert_eq!(link(text), None, "{text}");
      }
      assert_eq!(
         show("[https://b.c](https://a.b/c)"),
         "[|l(https://b.c)|](|l(https://a.b/c)|)"
      );
      assert_eq!(lines("**[x y](https://a.b/c)** z")[0].spans[1].link, site);
   }

   #[test]
   fn knows_kinds_of_lines() {
      let all = lines("# big\n-# small\n- one\n  - two\n> said\n\n```rs\n*x*\n```\nend");
      let text = |i: usize| -> String { all[i].spans.iter().map(|s| s.text.as_str()).collect() };
      let texts: Vec<String> = (0..all.len()).map(text).collect();
      assert_eq!(texts, [
         "big",
         "small",
         "• one",
         "    ◦ two",
         "said",
         "",
         "*x*",
         "end"
      ]);
      assert!(all[0].spans[0].bold && all[0].px > all[2].px);
      assert!(all[1].muted && all[1].px < all[2].px);
      assert!(all[4].quote && all[6].spans[0].code);
      assert!(lines(" \n ").is_empty());
   }

   #[test]
   fn keeps_other_scripts_and_long_lines_whole() {
      assert_eq!(lines("**שלום** לכם")[0].spans.len(), 1);
      let long = format!("**a** {}", "b ".repeat(200));
      assert_eq!(lines(&long)[0].spans.len(), 1);
      for odd in ["\\", "`", "[](", "<", "*é*", "é**ü**", "https://é"] {
         let _ = lines(odd);
      }
   }
}
