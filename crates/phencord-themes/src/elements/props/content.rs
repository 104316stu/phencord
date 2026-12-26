//! Parsers for `::before` / `::after` content, `url(...)` lists, `object-fit`,
//! and `-phencord-effect`.

use super::{
   MAX_CONTENT_BYTES,
   ObjectFitVal,
   PseudoEffect,
};

/// Maximum UTF-8 byte length of a relative path inside `content: url(...)`.
const MAX_CONTENT_URL_BYTES: usize = 512;
/// Maximum number of URLs in one `-phencord-pick` list.
const MAX_CONTENT_PICKS: usize = 32;

/// Parsed value of `content` on `::before` / `::after`.
pub(super) enum ParsedContent {
   Text(String),
   Image(String),
}

pub(super) fn parse_object_fit(val: &str) -> Result<ObjectFitVal, String> {
   match val.to_ascii_lowercase().as_str() {
      "fill" => Ok(ObjectFitVal::Fill),
      "contain" => Ok(ObjectFitVal::Contain),
      "cover" => Ok(ObjectFitVal::Cover),
      _ => {
         Err(format!(
            "object-fit must be fill, contain, or cover; got '{val}'"
         ))
      },
   }
}

pub(super) fn parse_pseudo_effect(val: &str) -> Result<PseudoEffect, String> {
   match val.to_ascii_lowercase().as_str() {
      "snow" => Ok(PseudoEffect::Snow),
      "snowman" => Ok(PseudoEffect::Snowman),
      _ => {
         Err(format!(
            "-phencord-effect must be snow or snowman; got '{val}'"
         ))
      },
   }
}

/// Parses a comma-separated list of `url(...)` values for `-phencord-pick`.
pub(super) fn parse_content_url_list(val: &str) -> Result<Vec<String>, String> {
   let mut parts = Vec::new();
   let mut quote: Option<char> = None;
   let mut escaped = false;
   let mut depth = 0usize;
   let mut start = 0usize;
   for (idx, ch) in val.char_indices() {
      if escaped {
         escaped = false;
         continue;
      }
      match quote {
         Some(q) => {
            if ch == '\\' {
               escaped = true;
            } else if ch == q {
               quote = None;
            }
         },
         None => {
            if ch == '"' || ch == '\'' {
               quote = Some(ch);
            } else if ch == '(' {
               depth += 1;
            } else if ch == ')' {
               depth = depth.saturating_sub(1);
            } else if ch == ',' && depth == 0 {
               parts.push(val[start..idx].trim());
               start = idx + 1;
            }
         },
      }
   }
   parts.push(val[start..].trim());
   if parts.is_empty() || parts.len() > MAX_CONTENT_PICKS {
      return Err(format!(
         "-phencord-pick expects 1 to {MAX_CONTENT_PICKS} url() entries"
      ));
   }
   let mut out = Vec::with_capacity(parts.len());
   for part in parts {
      if !is_url(part) {
         return Err(format!(
            "-phencord-pick entry must be url(...), got '{part}'"
         ));
      }
      out.push(parse_content_url(part)?);
   }
   Ok(out)
}

pub(super) fn parse_content_value(val: &str) -> Result<ParsedContent, String> {
   let trimmed = val.trim();
   if is_url(trimmed) {
      return parse_content_url(trimmed).map(ParsedContent::Image);
   }
   parse_content_string(trimmed).map(ParsedContent::Text)
}

/// Whether a value starts with `url(`. Any letter may lie across its fourth
/// byte, so the text is never cut there unasked.
fn is_url(val: &str) -> bool {
   val.get(..4)
      .is_some_and(|head| head.eq_ignore_ascii_case("url("))
}

fn parse_content_url(val: &str) -> Result<String, String> {
   let Some(inner_raw) = val.get(4..).and_then(|s| s.strip_suffix(')')) else {
      return Err(format!("invalid content url() value '{val}'"));
   };
   let inner = inner_raw.trim();
   if inner.is_empty() {
      return Err("empty url() in content".to_owned());
   }
   let bytes = inner.as_bytes();
   let path = if bytes[0] == b'"' || bytes[0] == b'\'' {
      let quote = bytes[0];
      if bytes.len() < 2 || bytes[bytes.len() - 1] != quote {
         return Err(format!("unclosed quote in content url() '{val}'"));
      }
      let unquoted = &inner[1..inner.len() - 1];
      let mut out = String::with_capacity(unquoted.len());
      let mut chars = unquoted.chars();
      while let Some(c) = chars.next() {
         if c == '\\' {
            let Some(next) = chars.next() else {
               return Err("dangling escape in content url()".to_owned());
            };
            // Preserve backslashes unless escaping a quote so Windows-style
            // `\\server\share` prefixes stay intact for path validation.
            if next == '"' || next == '\'' {
               out.push(next);
            } else {
               out.push('\\');
               out.push(next);
            }
         } else if c == quote as char {
            return Err(format!("unescaped quote inside content url() '{val}'"));
         } else {
            out.push(c);
         }
      }
      out
   } else {
      if inner
         .chars()
         .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | ')'))
      {
         return Err(format!("invalid unquoted content url() '{val}'"));
      }
      inner.to_owned()
   };
   let trimmed = path.trim();
   if trimmed.is_empty() {
      return Err("empty url() in content".to_owned());
   }
   if trimmed.len() > MAX_CONTENT_URL_BYTES {
      return Err(format!(
         "content url() exceeds {MAX_CONTENT_URL_BYTES} byte limit ({} bytes)",
         trimmed.len()
      ));
   }
   Ok(trimmed.to_owned())
}

pub(super) fn parse_content_string(val: &str) -> Result<String, String> {
   let bytes = val.as_bytes();
   if bytes.len() < 2 {
      return Err(format!("content must be a quoted string, got '{val}'"));
   }
   let quote = bytes[0];
   if (quote != b'"' && quote != b'\'') || bytes[bytes.len() - 1] != quote {
      return Err(format!("content must be a quoted string, got '{val}'"));
   }
   let inner = &val[1..val.len() - 1];
   let mut out = String::with_capacity(inner.len());
   let mut chars = inner.chars().peekable();
   while let Some(c) = chars.next() {
      if c == '\\' {
         match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(first) if first.is_ascii_hexdigit() => {
               let mut code = first.to_digit(16).unwrap_or(0);
               for _ in 0..5 {
                  if let Some(&next) = chars.peek() {
                     if let Some(d) = next.to_digit(16) {
                        code = (code << 4) | d;
                        chars.next();
                        continue;
                     }
                  }
                  break;
               }
               if let Some(&ws) = chars.peek() {
                  if matches!(ws, ' ' | '\t' | '\n' | '\r' | '\x0C') {
                     chars.next();
                     if ws == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                     }
                  }
               }
               let ch = if code == 0 || (0xD800..=0xDFFF).contains(&code) {
                  '\u{FFFD}'
               } else {
                  char::from_u32(code).unwrap_or('\u{FFFD}')
               };
               out.push(ch);
            },
            Some(esc) => out.push(esc),
            None => return Err("dangling escape in content string".to_owned()),
         }
      } else if c == quote as char {
         return Err(format!("unescaped quote inside content string '{val}'"));
      } else {
         out.push(c);
      }
   }
   if out.len() > MAX_CONTENT_BYTES {
      return Err(format!(
         "content exceeds {MAX_CONTENT_BYTES} byte limit ({} bytes)",
         out.len()
      ));
   }
   Ok(out)
}
