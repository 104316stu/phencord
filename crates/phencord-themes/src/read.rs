//! Line-tracking CSS stylesheet reader supporting nested rule blocks,
//! at-rules, comments, and quoted strings without collapsing line numbers.

/// Maximum nesting depth accepted for CSS blocks to prevent stack exhaustion on
/// pathological input.
const MAX_NESTING_DEPTH: usize = 32;

/// A single CSS declaration (`name: value;`) with its 1-based starting line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decl {
   pub name:  String,
   pub value: String,
   pub line:  usize,
}

/// An item inside a rule or at-rule block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockItem {
   Decl(Decl),
   Stmt(Statement),
}

/// Top-level or nested CSS statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Statement {
   Rule {
      selector: String,
      line:     usize,
      items:    Vec<BlockItem>,
   },
   AtRule {
      name:    String,
      prelude: String,
      line:    usize,
      block:   Option<Vec<BlockItem>>,
   },
}

struct Cursor<'a> {
   src:   &'a str,
   bytes: &'a [u8],
   pos:   usize,
   line:  usize,
}

impl<'a> Cursor<'a> {
   fn new(src: &'a str) -> Self {
      Self {
         src,
         bytes: src.as_bytes(),
         pos: 0,
         line: 1,
      }
   }

   fn eof(&self) -> bool {
      self.pos >= self.bytes.len()
   }

   fn peek(&self) -> Option<u8> {
      self.bytes.get(self.pos).copied()
   }

   fn peek_at(&self, offset: usize) -> Option<u8> {
      self.bytes.get(self.pos + offset).copied()
   }

   fn bump_byte(&mut self) -> Option<u8> {
      let b = self.peek()?;
      self.pos += 1;
      if b == b'\n' {
         self.line += 1;
      }
      Some(b)
   }

   fn bump_char(&mut self) -> Option<char> {
      let ch = self.src[self.pos..].chars().next()?;
      self.pos += ch.len_utf8();
      if ch == '\n' {
         self.line += 1;
      }
      Some(ch)
   }

   fn skip_ws_and_comments(&mut self) {
      while !self.eof() {
         match self.peek() {
            Some(b' ' | b'\t' | b'\r' | b'\n' | 0x0C) => {
               self.bump_byte();
            },
            Some(b'/') if self.peek_at(1) == Some(b'*') => {
               self.skip_block_comment();
            },
            _ => break,
         }
      }
   }

   fn skip_block_comment(&mut self) {
      self.bump_byte();
      self.bump_byte();
      while !self.eof() {
         if self.peek() == Some(b'*') && self.peek_at(1) == Some(b'/') {
            self.bump_byte();
            self.bump_byte();
            return;
         }
         self.bump_byte();
      }
   }

   /// Reads a quoted string (including its delimiters and escape sequences)
   /// into `out`, tracking newlines cleanly.
   fn read_quoted_into(&mut self, out: &mut String) {
      let Some(quote) = self.bump_byte() else {
         return;
      };
      out.push(quote as char);
      while !self.eof() {
         let Some(b) = self.peek() else { break };
         if b == b'\\' {
            self.bump_byte();
            out.push('\\');
            if let Some(ch) = self.bump_char() {
               out.push(ch);
            }
            continue;
         }
         if b == quote {
            self.bump_byte();
            out.push(quote as char);
            return;
         }
         if b == b'\n' {
            // Unterminated CSS string stops at newline.
            return;
         }
         if let Some(ch) = self.bump_char() {
            out.push(ch);
         }
      }
   }

   /// Reads text up to one of `stop` bytes at parenthesis/bracket depth 0,
   /// stripping block comments while preserving line numbers.
   fn read_until(&mut self, stop: &[u8]) -> (String, Option<u8>) {
      let mut out = String::new();
      let mut paren_depth = 0usize;
      let mut bracket_depth = 0usize;

      while !self.eof() {
         let Some(b) = self.peek() else { break };
         if b == b'"' || b == b'\'' {
            self.read_quoted_into(&mut out);
            continue;
         }
         if b == b'/' && self.peek_at(1) == Some(b'*') {
            self.skip_block_comment();
            if !out.ends_with(char::is_whitespace) {
               out.push(' ');
            }
            continue;
         }
         if paren_depth == 0 && bracket_depth == 0 && stop.contains(&b) {
            return (out, Some(b));
         }
         match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            _ => {},
         }
         if let Some(ch) = self.bump_char() {
            out.push(ch);
         }
      }
      (out, None)
   }

   fn parse_at_rule(&mut self, depth: usize) -> Statement {
      let line = self.line;
      self.bump_byte(); // '@'
      let mut name = String::new();
      while let Some(b) = self.peek() {
         if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            self.bump_byte();
            name.push(b as char);
         } else {
            break;
         }
      }
      let (prelude_raw, delim) = self.read_until(b"{;}");
      let prelude = prelude_raw.trim().to_owned();
      let block = match delim {
         Some(b'{') => {
            self.bump_byte();
            let items = self.parse_block(depth + 1);
            Some(items)
         },
         Some(b';') => {
            self.bump_byte();
            None
         },
         _ => None,
      };
      Statement::AtRule {
         name,
         prelude,
         line,
         block,
      }
   }

   /// Parses items inside `{ ... }` (ending right after `}` or at EOF).
   fn parse_block(&mut self, depth: usize) -> Vec<BlockItem> {
      let mut items = Vec::new();
      if depth > MAX_NESTING_DEPTH {
         self.skip_balanced_block();
         return items;
      }

      loop {
         self.skip_ws_and_comments();
         match self.peek() {
            None => break,
            Some(b'}') => {
               self.bump_byte();
               break;
            },
            Some(b';') => {
               self.bump_byte();
               continue;
            },
            Some(b'@') => {
               items.push(BlockItem::Stmt(self.parse_at_rule(depth)));
               continue;
            },
            _ => {},
         }

         let line = self.line;
         let (chunk, delim) = self.read_until(b"{;}");
         let trimmed = chunk.trim();
         match delim {
            Some(b'{') => {
               self.bump_byte();
               let inner = self.parse_block(depth + 1);
               if !trimmed.is_empty() {
                  items.push(BlockItem::Stmt(Statement::Rule {
                     selector: trimmed.to_owned(),
                     line,
                     items: inner,
                  }));
               }
            },
            Some(b';') => {
               self.bump_byte();
               if let Some(decl) = split_decl(trimmed, line) {
                  items.push(BlockItem::Decl(decl));
               }
            },
            Some(b'}') => {
               if let Some(decl) = split_decl(trimmed, line) {
                  items.push(BlockItem::Decl(decl));
               }
               self.bump_byte();
               break;
            },
            None => {
               if let Some(decl) = split_decl(trimmed, line) {
                  items.push(BlockItem::Decl(decl));
               }
               break;
            },
            _ => {},
         }
      }
      items
   }

   fn skip_balanced_block(&mut self) {
      let mut depth = 1usize;
      while !self.eof() && depth > 0 {
         match self.peek() {
            Some(b'"' | b'\'') => {
               let mut sink = String::new();
               self.read_quoted_into(&mut sink);
            },
            Some(b'/') if self.peek_at(1) == Some(b'*') => {
               self.skip_block_comment();
            },
            Some(b'{') => {
               depth += 1;
               self.bump_byte();
            },
            Some(b'}') => {
               depth -= 1;
               self.bump_byte();
            },
            _ => {
               self.bump_byte();
            },
         }
      }
   }

   fn parse_top_level(&mut self) -> Vec<Statement> {
      let mut out = Vec::new();
      loop {
         self.skip_ws_and_comments();
         match self.peek() {
            None => break,
            Some(b'}' | b';') => {
               self.bump_byte();
               continue;
            },
            Some(b'@') => {
               out.push(self.parse_at_rule(0));
               continue;
            },
            _ => {},
         }
         let line = self.line;
         let (chunk, delim) = self.read_until(b"{;}");
         match delim {
            Some(b'{') => {
               self.bump_byte();
               let items = self.parse_block(1);
               let selector = chunk.trim();
               if !selector.is_empty() {
                  out.push(Statement::Rule {
                     selector: selector.to_owned(),
                     line,
                     items,
                  });
               }
            },
            Some(b';' | b'}') => {
               self.bump_byte();
            },
            None => break,
            _ => {},
         }
      }
      out
   }
}

fn split_decl(text: &str, line: usize) -> Option<Decl> {
   let (name, value) = text.split_once(':')?;
   let name = name.trim();
   let value = value.trim();
   if name.is_empty() {
      return None;
   }
   Some(Decl {
      name: name.to_owned(),
      value: value.to_owned(),
      line,
   })
}

/// Parses a CSS stylesheet into top-level statements preserving 1-based line
/// numbers.
pub fn parse_stylesheet(src: &str) -> Vec<Statement> {
   Cursor::new(src).parse_top_level()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn preserves_line_numbers_across_comments_and_nested_blocks() {
      let css = "/* line 1\n   line 2 */\n.theme-light {\n  --a: 1;\n  #sidebar-nav {\n    background: #fff;\n  }\n}\n@media (prefers-color-scheme: dark) {\n  #user-panels {\n    gap: 8px;\n  }\n}\n";
      let stmts = parse_stylesheet(css);
      assert_eq!(stmts.len(), 2);
      match &stmts[0] {
         Statement::Rule {
            selector,
            line,
            items,
         } => {
            assert_eq!(selector, ".theme-light");
            assert_eq!(*line, 3);
            assert_eq!(items.len(), 2);
            assert!(
               matches!(&items[0], BlockItem::Decl(Decl { name, line: 4, .. }) if name == "--a")
            );
            assert!(matches!(
               &items[1],
               BlockItem::Stmt(Statement::Rule { selector, line: 5, .. }) if selector == "#sidebar-nav"
            ));
         },
         other => panic!("unexpected statement: {other:?}"),
      }
      assert!(matches!(
         &stmts[1],
         Statement::AtRule { name, prelude, line: 9, block: Some(_) }
         if name == "media" && prelude == "(prefers-color-scheme: dark)"
      ));
   }

   #[test]
   fn preserves_comments_inside_quoted_strings() {
      let css = ":root {\n  --phencord-bg-image: \"backgrounds/not/*a*/comment.png\";\n}\n";
      let stmts = parse_stylesheet(css);
      assert_eq!(stmts.len(), 1);
      if let Statement::Rule { items, .. } = &stmts[0] {
         assert_eq!(items.len(), 1);
         if let BlockItem::Decl(d) = &items[0] {
            assert_eq!(d.value, "\"backgrounds/not/*a*/comment.png\"");
         } else {
            panic!("expected decl");
         }
      }
   }
}
