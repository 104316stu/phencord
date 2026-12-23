//! Which words of a bio changed.

/// More pieces than this in one line are drawn as one.
pub(super) const MAX_PIECES: usize = 80;
const MAX_LINES: usize = 40;

/// Text that is drawn, and wrapped, in one go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Piece {
   pub(super) text:    String,
   pub(super) changed: bool,
}

/// Empty for a blank line.
pub(super) type Line = Vec<Piece>;

/// Lines of both sides, with what is only on that side marked as changed. An
/// empty text has no lines.
pub(super) fn diff(before: &str, after: &str) -> [Vec<Line>; 2] {
   let (a, b) = (tokens(before), tokens(after));
   let (mut kept_a, mut kept_b) = kept(&a, &b);
   let words = |t: &[&str]| t.iter().filter(|t| !is_blank(t)).count();
   let common = a
      .iter()
      .zip(&kept_a)
      .filter(|(t, kept)| **kept && !is_blank(t))
      .count();
   // Nearly everything is new: a few equal words would only look messy.
   if common * 5 < words(&a).min(words(&b)) {
      kept_a.fill(false);
      kept_b.fill(false);
   }
   [lines(&a, &kept_a), lines(&b, &kept_b)]
}

fn is_blank(token: &str) -> bool {
   token.trim().is_empty()
}

/// Splits into words, spaces, line breaks and single signs. Anything beyond
/// ASCII stays with its word, so that emojis and accents are never cut.
fn tokens(text: &str) -> Vec<&str> {
   #[derive(PartialEq)]
   enum Class {
      Word,
      Space,
      Single,
   }
   let class = |c: char| {
      match c {
         '\n' => Class::Single,
         c if c.is_whitespace() => Class::Space,
         c if !c.is_ascii() || c.is_ascii_alphanumeric() || c == '_' || c == '\'' => Class::Word,
         _ => Class::Single,
      }
   };
   let mut out = Vec::new();
   let mut start = 0;
   let mut last = None;
   for (i, c) in text.char_indices() {
      let now = class(c);
      if last.is_some_and(|last| last != now || now == Class::Single) {
         out.push(&text[start..i]);
         start = i;
      }
      last = Some(now);
   }
   if start < text.len() {
      out.push(&text[start..]);
   }
   out
}

/// Marks the longest common subsequence in both lists, equal ends first: a mark
/// then never reaches into the space before an unchanged word.
fn kept(a: &[&str], b: &[&str]) -> (Vec<bool>, Vec<bool>) {
   let end = a
      .iter()
      .rev()
      .zip(b.iter().rev())
      .take_while(|(a, b)| a == b)
      .count();
   let (n, m) = (a.len() - end, b.len() - end);
   let width = m + 1;
   // Length of the longest one from `a[i..]` and `b[j..]`.
   let mut best = vec![0u16; (n + 1) * width];
   for i in (0..n).rev() {
      for j in (0..m).rev() {
         best[i * width + j] = if a[i] == b[j] {
            best[(i + 1) * width + j + 1].saturating_add(1)
         } else {
            best[(i + 1) * width + j].max(best[i * width + j + 1])
         };
      }
   }
   let (mut kept_a, mut kept_b) = (vec![true; a.len()], vec![true; b.len()]);
   kept_a[..n].fill(false);
   kept_b[..m].fill(false);
   let (mut i, mut j) = (0, 0);
   while i < n && j < m {
      if a[i] == b[j] {
         kept_a[i] = true;
         kept_b[j] = true;
         i += 1;
         j += 1;
      } else if best[(i + 1) * width + j] >= best[i * width + j + 1] {
         i += 1;
      } else {
         j += 1;
      }
   }
   (kept_a, kept_b)
}

fn lines(tokens: &[&str], kept: &[bool]) -> Vec<Line> {
   if tokens.iter().all(|t| is_blank(t)) {
      return Vec::new();
   }
   let mut marked: Vec<(&str, bool)> = Vec::with_capacity(tokens.len());
   for (i, token) in tokens.iter().enumerate() {
      let new = |i: usize| kept.get(i).is_some_and(|kept| !kept);
      // A space between two changed words reads better as part of the change.
      let between = is_blank(token) && i > 0 && new(i - 1) && new(i + 1);
      marked.push((token, new(i) || between));
   }
   let mut out: Vec<Line> = marked
      .split(|(token, _)| *token == "\n")
      .map(line)
      .collect();
   if out.len() > MAX_LINES {
      out.truncate(MAX_LINES);
      out.push(vec![Piece {
         text:    "…".to_owned(),
         changed: false,
      }]);
   }
   out
}

fn line(tokens: &[(&str, bool)]) -> Line {
   let mut words = tokens.iter().filter(|(t, _)| !is_blank(t));
   let Some((_, first)) = words.next() else {
      return Line::new();
   };
   let mixed = words.any(|(_, changed)| changed != first);
   let whole = |changed| {
      let text: String = tokens.iter().map(|(t, _)| *t).collect();
      vec![Piece {
         text: text.trim_end().to_owned(),
         changed,
      }]
   };
   if !mixed {
      return whole(*first);
   }
   // Pieces are laid out from left to right.
   if tokens.iter().any(|(t, _)| t.chars().any(is_right_to_left)) {
      return whole(true);
   }
   let mut out = Line::new();
   for (token, changed) in tokens {
      match out.last_mut() {
         Some(last) if last.changed == *changed && !last.text.ends_with(char::is_whitespace) => {
            last.text.push_str(token);
         },
         _ => {
            out.push(Piece {
               text:    (*token).to_owned(),
               changed: *changed,
            })
         },
      }
   }
   if out.len() > MAX_PIECES {
      return whole(true);
   }
   out
}

pub(super) fn is_right_to_left(c: char) -> bool {
   matches!(c, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}')
}

#[cfg(test)]
mod tests {
   use super::*;

   /// Changed pieces in brackets, `|` between pieces, `/` between lines.
   fn show(lines: &[Line]) -> String {
      let lines: Vec<String> = lines
         .iter()
         .map(|line| {
            let pieces: Vec<String> = line
               .iter()
               .map(|p| {
                  if p.changed {
                     format!("[{}]", p.text)
                  } else {
                     p.text.clone()
                  }
               })
               .collect();
            pieces.join("|")
         })
         .collect();
      lines.join("/")
   }

   fn both(a: &str, b: &str) -> (String, String) {
      let [a, b] = diff(a, b);
      (show(&a), show(&b))
   }

   #[test]
   fn marks_only_what_changed() {
      assert_eq!(
         both("i like red cars\nbye", "i like very blue cars\nbye"),
         (
            "i |like |[red]| |cars/bye".to_owned(),
            "i |like |[very ]|[blue]| |cars/bye".to_owned()
         )
      );
   }

   #[test]
   fn unrelated_texts_are_marked_whole() {
      assert_eq!(
         both("a b c d e f", "a u v w x y\n\nz"),
         ("[a b c d e f]".to_owned(), "[a u v w x y]//[z]".to_owned())
      );
   }

   #[test]
   fn a_missing_side_has_no_lines() {
      assert_eq!(both("", "new"), (String::new(), "[new]".to_owned()));
      assert!(diff("", " \n ").iter().all(Vec::is_empty));
   }

   #[test]
   fn never_cuts_emojis_or_reorders_other_scripts() {
      assert_eq!(tokens("a👨‍👩‍👧 é, b"), [
         "a👨‍👩‍👧",
         " ",
         "é",
         ",",
         " ",
         "b"
      ]);
      let (_, after) = both("שלום לכם x", "שלום לכם y");
      assert_eq!(after, "[שלום לכם y]");
   }

   #[test]
   fn long_texts_stay_small() {
      let many = "a, ".repeat(400);
      let [_, after] = diff(&"\n".repeat(400), &format!("x{}", "\nb".repeat(400)));
      assert_eq!(after.len(), MAX_LINES + 1);
      let [before, _] = diff(&many, &format!("{many}b"));
      assert!(before.iter().all(|l| l.len() <= MAX_PIECES));
   }
}
