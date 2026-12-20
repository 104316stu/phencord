//! Linear-time tokenizers for configuration languages (`yaml`, `toml`).

use super::{
   HighlightSpan,
   TokenKind,
   TokenPalette,
   lexer_scan::{
      SpanEmitter,
      find_byte,
      find_byte_until,
      next_char_boundary,
      scan_number_end,
      scan_quoted_single_line,
      skip_non_ascii,
      skip_ws,
   },
};

/// Highlights YAML keys, comments, quoted strings, numbers, and booleans/nulls.
pub(super) fn tokenize_yaml(
   src: &str,
   default_fg: [u8; 3],
   palette: &TokenPalette,
) -> Vec<HighlightSpan> {
   let mut em = SpanEmitter::new(default_fg, palette);
   let bytes = src.as_bytes();
   let len = bytes.len();
   let mut pos = 0;

   while pos < len {
      let line_end = find_byte(bytes, pos, b'\n').unwrap_or(len);
      let mut p = skip_ws(bytes, pos, line_end);
      if p > pos {
         em.emit(pos, p, TokenKind::Plain);
      }

      if p < line_end && bytes[p] == b'-' && matches!(bytes.get(p + 1), Some(b' ' | b'\t') | None) {
         em.emit(p, p + 1, TokenKind::Operator);
         p += 1;
         let ws_end = skip_ws(bytes, p, line_end);
         em.emit(p, ws_end, TokenKind::Plain);
         p = ws_end;
      }

      if p < line_end && bytes[p] == b'#' {
         em.emit(p, line_end, TokenKind::Comment);
      } else if p < line_end {
         if let Some(colon) = find_yaml_key_colon(bytes, p, line_end) {
            em.emit(p, colon, TokenKind::Property);
            em.emit(colon, colon + 1, TokenKind::Punctuation);
            scan_config_value(&mut em, src, bytes, colon + 1, line_end, true);
         } else {
            scan_config_value(&mut em, src, bytes, p, line_end, true);
         }
      }

      if line_end < len {
         em.emit(line_end, line_end + 1, TokenKind::Plain);
         pos = line_end + 1;
      } else {
         pos = len;
      }
   }
   em.finish()
}

/// Highlights TOML tables, keys, comments, strings (including multiline),
/// numbers, and bools.
pub(super) fn tokenize_toml(
   src: &str,
   default_fg: [u8; 3],
   palette: &TokenPalette,
) -> Vec<HighlightSpan> {
   let mut em = SpanEmitter::new(default_fg, palette);
   let bytes = src.as_bytes();
   let len = bytes.len();
   let mut pos = 0;
   let mut in_triple: Option<u8> = None;

   while pos < len {
      let line_end = find_byte(bytes, pos, b'\n').unwrap_or(len);
      if let Some(quote) = in_triple {
         let (end, closed) = scan_triple_continuation(bytes, pos, line_end, quote);
         em.emit(pos, end, TokenKind::String);
         if closed {
            in_triple = None;
            scan_config_value(&mut em, src, bytes, end, line_end, false);
         }
      } else {
         let mut p = skip_ws(bytes, pos, line_end);
         if p > pos {
            em.emit(pos, p, TokenKind::Plain);
         }
         if p < line_end && bytes[p] == b'#' {
            em.emit(p, line_end, TokenKind::Comment);
         } else if p < line_end && bytes[p] == b'[' {
            let close = find_byte_until(bytes, p, line_end, b']').map_or(line_end, |idx| {
               if bytes.get(idx + 1) == Some(&b']') {
                  idx + 2
               } else {
                  idx + 1
               }
            });
            em.emit(p, close, TokenKind::Tag);
            scan_config_value(&mut em, src, bytes, close, line_end, false);
         } else if p < line_end {
            if let Some(eq) = find_toml_key_eq(bytes, p, line_end) {
               let mut key_end = eq;
               while key_end > p && matches!(bytes[key_end - 1], b' ' | b'\t') {
                  key_end -= 1;
               }
               em.emit(p, key_end, TokenKind::Property);
               em.emit(key_end, eq, TokenKind::Plain);
               em.emit(eq, eq + 1, TokenKind::Operator);
               p = eq + 1;
            }
            in_triple = scan_toml_value(&mut em, src, bytes, p, line_end);
         }
      }

      if line_end < len {
         em.emit(line_end, line_end + 1, TokenKind::Plain);
         pos = line_end + 1;
      } else {
         pos = len;
      }
   }
   em.finish()
}

fn scan_toml_value(
   em: &mut SpanEmitter<'_>,
   src: &str,
   bytes: &[u8],
   start: usize,
   line_end: usize,
) -> Option<u8> {
   let mut pos = start;
   while pos < line_end {
      let b = bytes[pos];
      if (b == b'"' || b == b'\'')
         && bytes.get(pos + 1) == Some(&b)
         && bytes.get(pos + 2) == Some(&b)
      {
         let (end, closed) = scan_triple_continuation(bytes, pos + 3, line_end, b);
         em.emit(pos, end, TokenKind::String);
         pos = end;
         if !closed {
            return Some(b);
         }
      } else {
         let next = scan_config_step(em, src, bytes, pos, line_end, false);
         if next == line_end {
            break;
         }
         pos = next;
      }
   }
   None
}

fn scan_config_value(
   em: &mut SpanEmitter<'_>,
   src: &str,
   bytes: &[u8],
   start: usize,
   line_end: usize,
   yaml_hash_needs_ws: bool,
) {
   let mut pos = start;
   while pos < line_end {
      pos = scan_config_step(em, src, bytes, pos, line_end, yaml_hash_needs_ws);
   }
}

fn scan_config_step(
   em: &mut SpanEmitter<'_>,
   src: &str,
   bytes: &[u8],
   pos: usize,
   line_end: usize,
   yaml_hash_needs_ws: bool,
) -> usize {
   let b = bytes[pos];
   if b == b'#' && (!yaml_hash_needs_ws || pos == 0 || bytes[pos - 1].is_ascii_whitespace()) {
      em.emit(pos, line_end, TokenKind::Comment);
      return line_end;
   }
   if b == b'"' || b == b'\'' {
      let end = scan_quoted_single_line(bytes, pos, line_end, b);
      em.emit(pos, end, TokenKind::String);
      return end;
   }
   if b.is_ascii_digit() {
      let end = scan_number_end(bytes, pos, line_end);
      em.emit(pos, end, TokenKind::Number);
      return end;
   }
   if b.is_ascii_alphabetic() || b == b'_' {
      let mut end = pos + 1;
      while end < line_end
         && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'-')
      {
         end += 1;
      }
      let word = &src[pos..end];
      let kind = if matches!(word, "true" | "false" | "null" | "nil" | "yes" | "no") {
         TokenKind::Constant
      } else {
         TokenKind::Plain
      };
      em.emit(pos, end, kind);
      return end;
   }
   if matches!(b, b'[' | b']' | b'{' | b'}' | b',' | b':') {
      em.emit(pos, pos + 1, TokenKind::Punctuation);
      return pos + 1;
   }
   if b == b'=' {
      em.emit(pos, pos + 1, TokenKind::Operator);
      return pos + 1;
   }
   let end = if b >= 0x80 {
      skip_non_ascii(bytes, pos, line_end)
   } else {
      pos + 1
   };
   em.emit(pos, end, TokenKind::Plain);
   end
}

fn scan_triple_continuation(
   bytes: &[u8],
   start: usize,
   line_end: usize,
   quote: u8,
) -> (usize, bool) {
   let mut p = start;
   while p < line_end {
      let b = bytes[p];
      if b == b'\\' && quote == b'"' {
         p = if p + 1 >= line_end {
            line_end
         } else {
            next_char_boundary(bytes, p + 1).min(line_end)
         };
         continue;
      }
      if b == quote && bytes.get(p + 1) == Some(&quote) && bytes.get(p + 2) == Some(&quote) {
         return ((p + 3).min(line_end), true);
      }
      p += 1;
   }
   (line_end, false)
}

fn find_yaml_key_colon(bytes: &[u8], start: usize, line_end: usize) -> Option<usize> {
   let first = *bytes.get(start)?;
   if !(first.is_ascii_alphanumeric() || first == b'_' || first == b'.') {
      return None;
   }
   let mut p = start + 1;
   while p < line_end {
      let b = bytes[p];
      if b == b':' && matches!(bytes.get(p + 1), Some(b' ' | b'\t') | None) {
         return Some(p);
      }
      if !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/')) {
         return None;
      }
      p += 1;
   }
   None
}

fn find_toml_key_eq(bytes: &[u8], start: usize, line_end: usize) -> Option<usize> {
   let first = *bytes.get(start)?;
   if !(first.is_ascii_alphanumeric() || matches!(first, b'_' | b'-' | b'"' | b'\'')) {
      return None;
   }
   let mut p = start;
   while p < line_end {
      let b = bytes[p];
      if b == b'=' {
         return Some(p);
      }
      if b == b'#' {
         return None;
      }
      if b == b'"' || b == b'\'' {
         let quote = b;
         let mut q = p + 1;
         let mut closed = false;
         while q < line_end {
            let qb = bytes[q];
            if quote == b'"' && qb == b'\\' {
               q = if q + 1 >= line_end {
                  line_end
               } else {
                  next_char_boundary(bytes, q + 1).min(line_end)
               };
               continue;
            }
            if qb == quote {
               p = q + 1;
               closed = true;
               break;
            }
            q += 1;
         }
         if !closed {
            return None;
         }
         continue;
      }
      if !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b' ' | b'\t')) {
         return None;
      }
      p += 1;
   }
   None
}
