//! Low-level O(N) byte/UTF-8 scanners and span emitter shared by the lexers.

use super::{
   HighlightSpan,
   TokenKind,
   TokenPalette,
   langs::LangId,
};

/// Accumulates merged, monotonic, non-overlapping [`HighlightSpan`]s.
pub(super) struct SpanEmitter<'a> {
   default_fg: [u8; 3],
   palette:    &'a TokenPalette,
   spans:      Vec<HighlightSpan>,
}

impl<'a> SpanEmitter<'a> {
   pub(super) fn new(default_fg: [u8; 3], palette: &'a TokenPalette) -> Self {
      Self {
         default_fg,
         palette,
         spans: Vec::new(),
      }
   }

   pub(super) fn emit(&mut self, start: usize, end: usize, kind: TokenKind) {
      if start >= end {
         return;
      }
      let style = self.palette.style_for(kind);
      let fg = style.fg.or(Some(self.default_fg));
      if let Some(last) = self.spans.last_mut() {
         if last.end == start
            && last.fg == fg
            && last.bg == style.bg
            && last.bold == style.bold
            && last.italic == style.italic
            && last.underline == style.underline
         {
            last.end = end;
            return;
         }
      }
      self.spans.push(HighlightSpan {
         start,
         end,
         fg,
         bg: style.bg,
         bold: style.bold,
         italic: style.italic,
         underline: style.underline,
      });
   }

   pub(super) fn finish(self) -> Vec<HighlightSpan> {
      self.spans
   }
}

/// Advances from `pos` to the end of the UTF-8 character starting at `pos`.
pub(super) fn next_char_boundary(bytes: &[u8], pos: usize) -> usize {
   if pos >= bytes.len() {
      return bytes.len();
   }
   let mut p = pos + 1;
   while p < bytes.len() && (bytes[p] & 0xC0) == 0x80 {
      p += 1;
   }
   p
}

pub(super) fn scan_quoted_single_line(
   bytes: &[u8],
   start: usize,
   line_end: usize,
   quote: u8,
) -> usize {
   let mut p = start + 1;
   while p < line_end {
      let b = bytes[p];
      if b == b'\\' {
         p = if p + 1 >= line_end {
            line_end
         } else {
            next_char_boundary(bytes, p + 1).min(line_end)
         };
         continue;
      }
      if b == quote {
         return p + 1;
      }
      p += 1;
   }
   line_end
}

pub(super) fn scan_quoted_string(
   bytes: &[u8],
   start: usize,
   len: usize,
   quote: u8,
   doubled_quote_escape: bool,
) -> usize {
   let mut p = start + 1;
   while p < len {
      let b = bytes[p];
      if b == b'\\' && !doubled_quote_escape {
         p = next_char_boundary(bytes, (p + 1).min(len));
         continue;
      }
      if b == quote {
         if doubled_quote_escape && bytes.get(p + 1) == Some(&quote) {
            p += 2;
            continue;
         }
         return p + 1;
      }
      p += 1;
   }
   len
}

pub(super) fn scan_triple_string(bytes: &[u8], start: usize, len: usize, quote: u8) -> usize {
   let mut p = start;
   while p < len {
      let b = bytes[p];
      if b == b'\\' {
         p = next_char_boundary(bytes, (p + 1).min(len));
         continue;
      }
      if b == quote && bytes.get(p + 1) == Some(&quote) && bytes.get(p + 2) == Some(&quote) {
         return (p + 3).min(len);
      }
      p += 1;
   }
   len
}

pub(super) fn try_scan_rust_raw_string(bytes: &[u8], pos: usize, len: usize) -> Option<usize> {
   let mut p = pos;
   if bytes.get(p) == Some(&b'b') {
      p += 1;
   }
   if bytes.get(p) != Some(&b'r') {
      return None;
   }
   p += 1;
   let hash_start = p;
   while p < len && bytes[p] == b'#' && p - hash_start < 64 {
      p += 1;
   }
   let hashes = p - hash_start;
   if bytes.get(p) != Some(&b'"') {
      return None;
   }
   p += 1;
   while p < len {
      if bytes[p] == b'"' {
         let mut matched = 0usize;
         while matched < hashes && bytes.get(p + 1 + matched) == Some(&b'#') {
            matched += 1;
         }
         if matched == hashes {
            return Some(p + 1 + hashes);
         }
         // Advance past checked `#` bytes so each byte is scanned at most once.
         p += 1 + matched;
         continue;
      }
      p += 1;
   }
   Some(len)
}

/// Distinguishes Rust char literals (`'a'`, `'\n'`, `'\u{1F600}'`) from
/// lifetimes (`'static`).
pub(super) fn scan_rust_apostrophe(bytes: &[u8], pos: usize, len: usize) -> (usize, TokenKind) {
   let look_limit = (pos + 13).min(len);
   let next = pos + 1;
   if next >= len {
      return (len, TokenKind::Punctuation);
   }
   if bytes[next] == b'\\' {
      let mut p = next_char_boundary(bytes, (next + 1).min(len));
      while p < look_limit {
         if bytes[p] == b'\'' {
            return (p + 1, TokenKind::String);
         }
         if bytes[p] == b'\n' {
            break;
         }
         p = next_char_boundary(bytes, p);
      }
      return (pos + 1, TokenKind::Punctuation);
   }
   let char_end = next_char_boundary(bytes, next);
   if bytes.get(char_end) == Some(&b'\'') && bytes[next] != b'\n' {
      return (char_end + 1, TokenKind::String);
   }
   if bytes[next].is_ascii_alphabetic() || bytes[next] == b'_' {
      let end = scan_ident_end(bytes, next + 1, len, false);
      return (end, TokenKind::TypeName);
   }
   (pos + 1, TokenKind::Punctuation)
}

pub(super) fn scan_number_end(bytes: &[u8], start: usize, len: usize) -> usize {
   let mut p = start;
   if bytes[p] == b'0' {
      if let Some(&prefix) = bytes.get(p + 1) {
         if matches!(prefix, b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
            p += 2;
            while p < len && (bytes[p].is_ascii_alphanumeric() || bytes[p] == b'_') {
               p += 1;
            }
            return p;
         }
      }
   }
   while p < len && (bytes[p].is_ascii_digit() || bytes[p] == b'_') {
      p += 1;
   }
   if p + 1 < len && bytes[p] == b'.' && bytes[p + 1].is_ascii_digit() {
      p += 1;
      while p < len && (bytes[p].is_ascii_digit() || bytes[p] == b'_') {
         p += 1;
      }
   }
   if p < len && matches!(bytes[p], b'e' | b'E') {
      let mut e = p + 1;
      if e < len && matches!(bytes[e], b'+' | b'-') {
         e += 1;
      }
      if e < len && bytes[e].is_ascii_digit() {
         p = e;
         while p < len && (bytes[p].is_ascii_digit() || bytes[p] == b'_') {
            p += 1;
         }
      }
   }
   while p < len && (bytes[p].is_ascii_alphanumeric() || bytes[p] == b'_') {
      p += 1;
   }
   p
}

pub(super) fn is_ident_start(lang: LangId, b: u8) -> bool {
   b.is_ascii_alphabetic()
      || b == b'_'
      || (matches!(lang, LangId::JavaScript | LangId::TypeScript) && b == b'$')
}

pub(super) fn scan_ident_end(bytes: &[u8], start: usize, len: usize, allow_dash: bool) -> usize {
   let mut p = start;
   while p < len {
      let b = bytes[p];
      if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || (allow_dash && b == b'-') {
         p += 1;
      } else {
         break;
      }
   }
   p
}

pub(super) fn is_operator_byte(b: u8) -> bool {
   matches!(
      b,
      b'+'
         | b'-'
         | b'*'
         | b'/'
         | b'%'
         | b'='
         | b'!'
         | b'<'
         | b'>'
         | b'&'
         | b'|'
         | b'^'
         | b'~'
         | b'?'
   )
}

pub(super) fn find_byte(bytes: &[u8], start: usize, needle: u8) -> Option<usize> {
   find_byte_until(bytes, start, bytes.len(), needle)
}

pub(super) fn find_byte_until(bytes: &[u8], start: usize, end: usize, needle: u8) -> Option<usize> {
   let mut p = start;
   while p < end {
      if bytes[p] == needle {
         return Some(p);
      }
      p += 1;
   }
   None
}

pub(super) fn find_subslice(
   bytes: &[u8],
   start: usize,
   end: usize,
   needle: &[u8],
) -> Option<usize> {
   if needle.is_empty() || end < start || end - start < needle.len() {
      return None;
   }
   let last = end - needle.len();
   let first = needle[0];
   let mut p = start;
   while p <= last {
      if bytes[p] == first && bytes[p..end].starts_with(needle) {
         return Some(p);
      }
      p += 1;
   }
   None
}

pub(super) fn skip_ws(bytes: &[u8], start: usize, end: usize) -> usize {
   let mut p = start;
   while p < end && matches!(bytes[p], b' ' | b'\t' | b'\r') {
      p += 1;
   }
   p
}

pub(super) fn skip_non_ascii(bytes: &[u8], start: usize, end: usize) -> usize {
   let mut p = start;
   while p < end && bytes[p] >= 0x80 {
      p += 1;
   }
   p
}

pub(super) fn next_non_ws_is_colon(bytes: &[u8], start: usize, len: usize) -> bool {
   bytes.get(skip_ws(bytes, start, len)) == Some(&b':')
}
