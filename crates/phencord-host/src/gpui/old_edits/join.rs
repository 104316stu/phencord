//! Puts the old versions of a message in front of its text, as the markdown
//! that Discord then reads as one text.

use super::Versions;

/// Stands between an old version and its [`NOTE`], with whose space it is as
/// wide as a normal one. Nobody types these. Discord takes characters without a
/// width out of a text, which is why they have one.
pub(crate) const MARK: &str = "\u{200a}\u{200a}";
/// What stands behind an old version. The space tells it from Discord's own
/// "(edited)" where it is drawn apart.
pub(crate) const NOTE: &str = "\u{200a}(edited)";

/// The old versions, each on lines of its own and with its mark, then `now`.
pub(crate) fn join(versions: &Versions, now: &str) -> String {
   let mut all = String::with_capacity(now.len() + 64);
   for (index, old) in versions.old.iter().enumerate() {
      all.push_str(&closed(&old.replace(MARK, "")));
      all.push_str(MARK);
      // Discord shows the full date over a time; `old_edits_hooks` gives it
      // another text.
      match versions.replaced_at(index) {
         Some(unix) => all.push_str(&format!("<t:{unix}:F>")),
         None => all.push_str(NOTE),
      }
      all.push('\n');
   }
   all.push_str(&now.replace(MARK, ""));
   all
}

/// `text` so that none of its markdown goes on behind it.
fn closed(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 8);
   let mut is_code = false;
   let mut quotes_rest = false;
   for (index, line) in text.trim().split('\n').enumerate() {
      if index > 0 {
         out.push('\n');
      }
      let mut line = line;
      if !is_code {
         if quotes_rest {
            out.push_str("> ");
         } else if let Some(rest) = line.strip_prefix(">>> ") {
            // Quotes all that follows, `> ` only its line.
            quotes_rest = true;
            out.push_str("> ");
            line = rest;
         }
      }
      is_code ^= line.matches("```").count() % 2 == 1;
      out.push_str(line);
   }
   if is_code {
      out.push_str("\n```");
   }
   for at in open_marks(&out).into_iter().rev() {
      out.insert(at, '\\');
   }
   // On the line of the closing mark it would be taken for a language.
   if out.ends_with("```") {
      out.push('\n');
   }
   out
}

/// Where the marks begin that have no counterpart, in order.
fn open_marks(text: &str) -> Vec<usize> {
   const MARKS: [&str; 6] = ["||", "**", "__", "~~", "*", "`"];
   let mut last = [None; MARKS.len()];
   let mut at = 0;
   while at < text.len() {
      let rest = &text[at..];
      if let Some(escaped) = rest.strip_prefix('\\') {
         let next = escaped.chars().next().map_or(0, char::len_utf8);
         at += 1 + next;
         continue;
      }
      if rest.starts_with('`') {
         // What is between as many of them on both sides is code.
         let ticks = rest.bytes().take_while(|&b| b == b'`').count();
         let body = &rest[ticks..];
         if let Some(len) = end_of_code(body, ticks) {
            at += ticks + len + ticks;
         } else {
            last[MARKS.len() - 1] = Some(at);
            at += ticks;
         }
         continue;
      }
      if let Some(mark) = MARKS.iter().position(|mark| rest.starts_with(mark)) {
         last[mark] = last[mark].is_none().then_some(at);
         at += MARKS[mark].len();
         continue;
      }
      at += rest.chars().next().map_or(1, char::len_utf8);
   }
   let mut open: Vec<usize> = last.into_iter().flatten().collect();
   open.sort_unstable();
   open
}

/// Where `ticks` of them in a row, no more and no fewer, are in `body`.
fn end_of_code(body: &str, ticks: usize) -> Option<usize> {
   let mut at = 0;
   while let Some(found) = body[at..].find('`') {
      let start = at + found;
      let count = body[start..].bytes().take_while(|&b| b == b'`').count();
      if count == ticks {
         return Some(start);
      }
      at = start + count;
   }
   None
}

#[cfg(test)]
mod tests {
   use super::*;

   fn versions(old: &[&str], since: &[Option<i64>]) -> Versions {
      Versions {
         old:    old.iter().map(|&text| text.to_owned()).collect(),
         since:  since.to_vec(),
         now:    String::new(),
         inline: true,
      }
   }

   #[test]
   fn old_versions_stand_above_the_text() {
      let both = versions(&["a", "b\nc"], &[Some(1), Some(2), None]);
      assert_eq!(
         join(&both, "now"),
         format!("a{MARK}<t:2:F>\nb\nc{MARK}{NOTE}\nnow")
      );
      assert_eq!(join(&versions(&[], &[]), "now"), "now");
      let sly = versions(&[&format!("x{MARK}y")], &[None, Some(5)]);
      assert_eq!(join(&sly, ""), format!("xy{MARK}<t:5:F>\n"));
      assert_eq!(join(&sly, MARK), join(&sly, ""));
   }

   #[test]
   fn markdown_ends_with_its_version() {
      for (text, wanted) in [
         ("plain, 2 < 3", "plain, 2 < 3"),
         ("**bold** and *more*", "**bold** and *more*"),
         ("**open", "\\**open"),
         ("a * b", "a \\* b"),
         ("||a|| ||b", "||a|| \\||b"),
         ("~~a __b", "\\~~a \\__b"),
         ("one ` tick", "one \\` tick"),
         ("`** in code` **out**", "`** in code` **out**"),
         ("``a ` b``", "``a ` b``"),
         ("\\** and \\", "\\*\\* and \\"),
         ("```rs\nlet a = 1;", "```rs\nlet a = 1;\n```\n"),
         ("```\n>>> **\n```", "```\n>>> **\n```\n"),
         (">>> a\nb", "> a\n> b"),
         ("a\n>>> b\n```\nc\n```", "a\n> b\n> ```\nc\n```\n"),
         ("🎉 ** ß", "🎉 \\** ß"),
      ] {
         assert_eq!(closed(text), wanted, "{text}");
      }
   }
}
