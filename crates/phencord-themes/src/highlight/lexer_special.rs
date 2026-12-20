//! Linear-time tokenizers for markup and diff languages (`diff`, `markdown`,
//! `html`/`xml`/`svg`).

use super::{
   HighlightSpan,
   TokenKind,
   TokenPalette,
   lexer_scan::{
      SpanEmitter,
      find_byte,
      find_byte_until,
      find_subslice,
      skip_non_ascii,
   },
};

/// Highlights unified diff / patch lines (`+`, `-`, `@@`, `diff `, `---`,
/// `+++`).
pub(super) fn tokenize_diff(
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
      if pos < line_end {
         let line = &bytes[pos..line_end];
         let kind = if line.starts_with(b"@@")
            || line.starts_with(b"diff ")
            || line.starts_with(b"index ")
            || line.starts_with(b"---")
            || line.starts_with(b"+++")
         {
            TokenKind::DiffHeader
         } else if line.first() == Some(&b'+') {
            TokenKind::DiffAdd
         } else if line.first() == Some(&b'-') {
            TokenKind::DiffDel
         } else {
            TokenKind::Plain
         };
         em.emit(pos, line_end, kind);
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

/// Highlights Markdown headings, fences, blockquotes, comments, and inline
/// code.
pub(super) fn tokenize_markdown(
   src: &str,
   default_fg: [u8; 3],
   palette: &TokenPalette,
) -> Vec<HighlightSpan> {
   let mut em = SpanEmitter::new(default_fg, palette);
   let bytes = src.as_bytes();
   let len = bytes.len();
   let mut pos = 0;
   let mut in_fence = false;

   while pos < len {
      let line_end = find_byte(bytes, pos, b'\n').unwrap_or(len);
      let line = &bytes[pos..line_end];

      if line.starts_with(b"```") || line.starts_with(b"~~~") {
         in_fence = !in_fence;
         em.emit(pos, line_end, TokenKind::Macro);
      } else if in_fence {
         em.emit(pos, line_end, TokenKind::String);
      } else if is_md_heading(line) {
         em.emit(pos, line_end, TokenKind::DiffHeader);
      } else if line.starts_with(b">") {
         em.emit(pos, line_end, TokenKind::Comment);
      } else {
         scan_markdown_inline(&mut em, bytes, pos, line_end);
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

fn is_md_heading(line: &[u8]) -> bool {
   let hashes = line.iter().take_while(|&&b| b == b'#').count();
   (1..=6).contains(&hashes) && matches!(line.get(hashes), Some(b' ' | b'\t') | None)
}

fn scan_markdown_inline(em: &mut SpanEmitter<'_>, bytes: &[u8], start: usize, line_end: usize) {
   let mut pos = start;
   let mut backticks_exhausted = false;

   while pos < line_end {
      let b = bytes[pos];
      if b == b'`' && !backticks_exhausted {
         if let Some(close) = find_byte_until(bytes, pos + 1, line_end, b'`') {
            em.emit(pos, close + 1, TokenKind::String);
            pos = close + 1;
         } else {
            backticks_exhausted = true;
            em.emit(pos, pos + 1, TokenKind::Punctuation);
            pos += 1;
         }
      } else if b == b'<' && bytes[pos..line_end].starts_with(b"<!--") {
         let end = find_subslice(bytes, pos + 4, line_end, b"-->").map_or(line_end, |i| i + 3);
         em.emit(pos, end, TokenKind::Comment);
         pos = end;
      } else if b == b'*' || b == b'_' {
         em.emit(pos, pos + 1, TokenKind::Operator);
         pos += 1;
      } else if matches!(b, b'[' | b']' | b'(' | b')') {
         em.emit(pos, pos + 1, TokenKind::Punctuation);
         pos += 1;
      } else {
         let next = if b >= 0x80 {
            skip_non_ascii(bytes, pos, line_end)
         } else {
            pos + 1
         };
         em.emit(pos, next, TokenKind::Plain);
         pos = next;
      }
   }
}

/// Highlights HTML, XML, and SVG tags, attributes, comments, and entities.
pub(super) fn tokenize_html(
   src: &str,
   default_fg: [u8; 3],
   palette: &TokenPalette,
) -> Vec<HighlightSpan> {
   let mut em = SpanEmitter::new(default_fg, palette);
   let bytes = src.as_bytes();
   let len = bytes.len();
   let mut pos = 0;
   let mut in_tag = false;

   while pos < len {
      let b = bytes[pos];
      if in_tag {
         if b.is_ascii_whitespace() {
            // Advance past every ASCII whitespace byte including `\n` and
            // `\x0C`.
            let mut end = pos + 1;
            while end < len && bytes[end].is_ascii_whitespace() {
               end += 1;
            }
            em.emit(pos, end, TokenKind::Plain);
            pos = end;
         } else if b == b'>' {
            em.emit(pos, pos + 1, TokenKind::Punctuation);
            pos += 1;
            in_tag = false;
         } else if b == b'/' && bytes.get(pos + 1) == Some(&b'>') {
            em.emit(pos, pos + 2, TokenKind::Punctuation);
            pos += 2;
            in_tag = false;
         } else if b == b'=' {
            em.emit(pos, pos + 1, TokenKind::Operator);
            pos += 1;
         } else if b == b'"' || b == b'\'' {
            let end = scan_quoted_html(bytes, pos, len, b);
            em.emit(pos, end, TokenKind::String);
            pos = end;
         } else if is_tag_name_start(b) {
            let end = scan_tag_name_end(bytes, pos + 1, len);
            em.emit(pos, end, TokenKind::Attribute);
            pos = end;
         } else {
            let end = if b >= 0x80 {
               skip_non_ascii(bytes, pos, len)
            } else {
               pos + 1
            };
            em.emit(
               pos,
               end,
               if b >= 0x80 {
                  TokenKind::Plain
               } else {
                  TokenKind::Punctuation
               },
            );
            pos = end;
         }
         continue;
      }

      if b == b'<' {
         if bytes[pos..].starts_with(b"<!--") {
            let end = find_subslice(bytes, pos + 4, len, b"-->").map_or(len, |i| i + 3);
            em.emit(pos, end, TokenKind::Comment);
            pos = end;
         } else if matches!(bytes.get(pos + 1), Some(b'!' | b'?')) {
            let p_end = pos + 2;
            em.emit(pos, p_end, TokenKind::Punctuation);
            let name_end = scan_tag_name_end(bytes, p_end, len);
            if name_end > p_end {
               em.emit(p_end, name_end, TokenKind::Macro);
               pos = name_end;
            } else {
               pos = p_end;
            }
            in_tag = true;
         } else if bytes.get(pos + 1) == Some(&b'/')
            && bytes.get(pos + 2).copied().is_some_and(is_tag_name_start)
         {
            em.emit(pos, pos + 2, TokenKind::Punctuation);
            let name_end = scan_tag_name_end(bytes, pos + 3, len);
            em.emit(pos + 2, name_end, TokenKind::Tag);
            pos = name_end;
            in_tag = true;
         } else if bytes.get(pos + 1).copied().is_some_and(is_tag_name_start) {
            em.emit(pos, pos + 1, TokenKind::Punctuation);
            let name_end = scan_tag_name_end(bytes, pos + 2, len);
            em.emit(pos + 1, name_end, TokenKind::Tag);
            pos = name_end;
            in_tag = true;
         } else {
            em.emit(pos, pos + 1, TokenKind::Plain);
            pos += 1;
         }
      } else if b == b'&' {
         if let Some(entity_end) = scan_html_entity_end(bytes, pos, len) {
            em.emit(pos, entity_end, TokenKind::Constant);
            pos = entity_end;
         } else {
            em.emit(pos, pos + 1, TokenKind::Plain);
            pos += 1;
         }
      } else {
         let end = if b >= 0x80 {
            skip_non_ascii(bytes, pos, len)
         } else {
            pos + 1
         };
         em.emit(pos, end, TokenKind::Plain);
         pos = end;
      }
   }
   em.finish()
}

fn scan_quoted_html(bytes: &[u8], start: usize, len: usize, quote: u8) -> usize {
   let mut p = start + 1;
   while p < len {
      if bytes[p] == quote {
         return p + 1;
      }
      p += 1;
   }
   len
}

fn scan_html_entity_end(bytes: &[u8], start: usize, len: usize) -> Option<usize> {
   let limit = (start + 12).min(len);
   let mut p = start + 1;
   while p < limit {
      let b = bytes[p];
      if b == b';' {
         return (p > start + 1).then_some(p + 1);
      }
      if !b.is_ascii_alphanumeric() && b != b'#' {
         return None;
      }
      p += 1;
   }
   None
}

fn is_tag_name_start(b: u8) -> bool {
   b.is_ascii_alphabetic() || b == b'_' || b == b':'
}

fn scan_tag_name_end(bytes: &[u8], start: usize, len: usize) -> usize {
   let mut p = start;
   while p < len {
      let b = bytes[p];
      if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.') {
         p += 1;
      } else {
         break;
      }
   }
   p
}
