//! Strictly linear-time O(N) single-pass lexer for code languages.
//!
//! All transitions occur on ASCII bytes or full UTF-8 character boundaries,
//! guaranteeing valid `str` slicing and zero backtracking on adversarial input.

use super::{
   HighlightSpan,
   TokenKind,
   TokenPalette,
   langs::{
      LangId,
      classify_ident,
   },
   lexer_config::{
      tokenize_toml,
      tokenize_yaml,
   },
   lexer_scan::{
      SpanEmitter,
      find_byte,
      find_subslice,
      is_ident_start,
      is_operator_byte,
      next_non_ws_is_colon,
      scan_ident_end,
      scan_number_end,
      scan_quoted_string,
      scan_rust_apostrophe,
      scan_triple_string,
      skip_non_ascii,
      skip_ws,
      try_scan_rust_raw_string,
   },
   lexer_special::{
      tokenize_diff,
      tokenize_html,
      tokenize_markdown,
   },
};

pub(super) fn tokenize(
   lang: LangId,
   src: &str,
   default_fg: [u8; 3],
   palette: &TokenPalette,
) -> Vec<HighlightSpan> {
   match lang {
      LangId::Diff => return tokenize_diff(src, default_fg, palette),
      LangId::Markdown => return tokenize_markdown(src, default_fg, palette),
      LangId::Html => return tokenize_html(src, default_fg, palette),
      LangId::Yaml => return tokenize_yaml(src, default_fg, palette),
      LangId::Toml => return tokenize_toml(src, default_fg, palette),
      _ => {},
   }

   let mut em = SpanEmitter::new(default_fg, palette);
   let bytes = src.as_bytes();
   let len = bytes.len();
   let mut pos = 0;
   let mut line_start = true;
   let mut css_brace_depth: usize = 0;

   while pos < len {
      let b = bytes[pos];

      if b == b'\n' {
         em.emit(pos, pos + 1, TokenKind::Plain);
         pos += 1;
         line_start = true;
         continue;
      }
      if matches!(b, b' ' | b'\t' | b'\r') {
         let end = skip_ws(bytes, pos, len);
         em.emit(pos, end, TokenKind::Plain);
         pos = end;
         continue;
      }

      if let Some(end) = try_scan_comment(lang, bytes, pos, len, &mut em) {
         pos = end;
         if bytes.get(end.wrapping_sub(1)) != Some(&b'\n') {
            line_start = false;
         }
         continue;
      }

      if let Some(end) = try_scan_sigil(lang, bytes, pos, len, line_start, &mut em) {
         pos = end;
         line_start = false;
         continue;
      }

      if let Some(end) = try_scan_literal(lang, bytes, pos, len, &mut em) {
         pos = end;
         line_start = false;
         continue;
      }

      if is_ident_start(lang, b) {
         let allow_dash = lang == LangId::Css;
         let mut end = scan_ident_end(bytes, pos + 1, len, allow_dash);
         if lang == LangId::Ruby && bytes.get(end) == Some(&b'?') {
            end += 1;
         }
         let word = &src[pos..end];
         let kind = if lang == LangId::Css
            && css_brace_depth > 0
            && next_non_ws_is_colon(bytes, end, len)
         {
            TokenKind::Property
         } else if lang == LangId::Rust
            && bytes.get(end) == Some(&b'!')
            && bytes.get(end + 1) != Some(&b'=')
         {
            end += 1;
            TokenKind::Macro
         } else {
            classify_ident(lang, word, bytes.get(end) == Some(&b'('))
         };
         em.emit(pos, end, kind);
         pos = end;
         line_start = false;
         continue;
      }

      if b == b':' {
         let two = matches!(bytes.get(pos + 1), Some(b':' | b'='));
         let (len_tok, kind) = if two {
            (2, TokenKind::Operator)
         } else {
            (1, TokenKind::Punctuation)
         };
         em.emit(pos, pos + len_tok, kind);
         pos += len_tok;
         line_start = false;
         continue;
      }

      if is_operator_byte(b) {
         let mut end = pos + 1;
         while end < len && is_operator_byte(bytes[end]) && end - pos < 4 {
            if (lang.has_slash_comments() || lang.has_block_comments())
               && bytes[end] == b'/'
               && matches!(bytes.get(end + 1), Some(b'/' | b'*'))
            {
               break;
            }
            if lang.has_dash_comments() && bytes[end] == b'-' && bytes.get(end + 1) == Some(&b'-') {
               break;
            }
            end += 1;
         }
         em.emit(pos, end, TokenKind::Operator);
         pos = end;
         line_start = false;
         continue;
      }

      if matches!(
         b,
         b'{' | b'}' | b'(' | b')' | b'[' | b']' | b',' | b';' | b'.'
      ) {
         if lang == LangId::Css {
            if b == b'{' {
               css_brace_depth += 1;
            } else if b == b'}' {
               css_brace_depth = css_brace_depth.saturating_sub(1);
            }
         }
         em.emit(pos, pos + 1, TokenKind::Punctuation);
         pos += 1;
         line_start = false;
         continue;
      }

      let end = if b >= 0x80 {
         skip_non_ascii(bytes, pos, len)
      } else {
         pos + 1
      };
      em.emit(pos, end, TokenKind::Plain);
      pos = end;
      line_start = false;
   }

   em.finish()
}

fn try_scan_comment(
   lang: LangId,
   bytes: &[u8],
   pos: usize,
   len: usize,
   em: &mut SpanEmitter<'_>,
) -> Option<usize> {
   let b = bytes[pos];
   if lang.has_slash_comments() && b == b'/' && bytes.get(pos + 1) == Some(&b'/') {
      let end = find_byte(bytes, pos + 2, b'\n').unwrap_or(len);
      em.emit(pos, end, TokenKind::Comment);
      return Some(end);
   }
   if lang.has_block_comments() && b == b'/' && bytes.get(pos + 1) == Some(&b'*') {
      let end = find_subslice(bytes, pos + 2, len, b"*/").map_or(len, |idx| idx + 2);
      em.emit(pos, end, TokenKind::Comment);
      return Some(end);
   }
   if lang.has_hash_comments() && b == b'#' {
      let end = find_byte(bytes, pos + 1, b'\n').unwrap_or(len);
      em.emit(pos, end, TokenKind::Comment);
      return Some(end);
   }
   if lang.has_dash_comments() && b == b'-' && bytes.get(pos + 1) == Some(&b'-') {
      let end = if lang == LangId::Lua && bytes[pos..].starts_with(b"--[[") {
         find_subslice(bytes, pos + 4, len, b"]]").map_or(len, |idx| idx + 2)
      } else {
         find_byte(bytes, pos + 2, b'\n').unwrap_or(len)
      };
      em.emit(pos, end, TokenKind::Comment);
      return Some(end);
   }
   None
}

fn try_scan_sigil(
   lang: LangId,
   bytes: &[u8],
   pos: usize,
   len: usize,
   line_start: bool,
   em: &mut SpanEmitter<'_>,
) -> Option<usize> {
   let b = bytes[pos];
   if lang == LangId::Rust && b == b'#' {
      if bytes.get(pos + 1) == Some(&b'[') {
         em.emit(pos, pos + 2, TokenKind::Macro);
         return Some(pos + 2);
      }
      if bytes.get(pos + 1) == Some(&b'!') && bytes.get(pos + 2) == Some(&b'[') {
         em.emit(pos, pos + 3, TokenKind::Macro);
         return Some(pos + 3);
      }
   }
   if matches!(lang, LangId::C | LangId::Cpp) && b == b'#' && line_start {
      let dir_start = skip_ws(bytes, pos + 1, len);
      let dir_end = scan_ident_end(bytes, dir_start, len, false);
      em.emit(pos, dir_end, TokenKind::Macro);
      return Some(dir_end);
   }
   if lang == LangId::Css && b == b'#' {
      let end = scan_ident_end(bytes, pos + 1, len, true);
      let is_hex = matches!(end - (pos + 1), 3 | 4 | 6 | 8)
         && bytes[pos + 1..end].iter().all(u8::is_ascii_hexdigit);
      em.emit(
         pos,
         end,
         if is_hex {
            TokenKind::Number
         } else {
            TokenKind::Tag
         },
      );
      return Some(end);
   }
   if lang == LangId::Php {
      if b == b'<' && bytes[pos..].starts_with(b"<?php") {
         em.emit(pos, pos + 5, TokenKind::Tag);
         return Some(pos + 5);
      }
      if b == b'?' && bytes.get(pos + 1) == Some(&b'>') {
         em.emit(pos, pos + 2, TokenKind::Tag);
         return Some(pos + 2);
      }
      if b == b'$'
         && bytes
            .get(pos + 1)
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
      {
         let end = scan_ident_end(bytes, pos + 2, len, false);
         em.emit(pos, end, TokenKind::Property);
         return Some(end);
      }
   }
   if lang == LangId::Shell && b == b'$' {
      if bytes.get(pos + 1) == Some(&b'{') {
         let close = find_byte(bytes, pos + 2, b'}').map_or(len, |i| i + 1);
         em.emit(pos, close, TokenKind::Property);
         return Some(close);
      }
      if bytes
         .get(pos + 1)
         .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
      {
         let end = scan_ident_end(bytes, pos + 2, len, false);
         em.emit(pos, end, TokenKind::Property);
         return Some(end);
      }
   }
   if lang.has_at_decorators()
      && b == b'@'
      && bytes
         .get(pos + 1)
         .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
   {
      let end = scan_ident_end(bytes, pos + 2, len, lang == LangId::Css);
      em.emit(pos, end, TokenKind::Macro);
      return Some(end);
   }
   None
}

fn try_scan_literal(
   lang: LangId,
   bytes: &[u8],
   pos: usize,
   len: usize,
   em: &mut SpanEmitter<'_>,
) -> Option<usize> {
   let b = bytes[pos];
   if lang == LangId::Rust {
      if let Some(end) = try_scan_rust_raw_string(bytes, pos, len) {
         em.emit(pos, end, TokenKind::String);
         return Some(end);
      }
   }
   if lang.has_triple_strings()
      && (b == b'"' || b == b'\'')
      && bytes.get(pos + 1) == Some(&b)
      && bytes.get(pos + 2) == Some(&b)
   {
      let end = scan_triple_string(bytes, pos + 3, len, b);
      em.emit(pos, end, TokenKind::String);
      return Some(end);
   }
   if b == b'"' {
      let end = scan_quoted_string(bytes, pos, len, b'"', false);
      let kind = if lang == LangId::Json && next_non_ws_is_colon(bytes, end, len) {
         TokenKind::Property
      } else {
         TokenKind::String
      };
      em.emit(pos, end, kind);
      return Some(end);
   }
   if b == b'\'' {
      let (end, kind) = if lang == LangId::Rust {
         scan_rust_apostrophe(bytes, pos, len)
      } else {
         (
            scan_quoted_string(bytes, pos, len, b'\'', lang == LangId::Sql),
            TokenKind::String,
         )
      };
      em.emit(pos, end, kind);
      return Some(end);
   }
   if lang.has_backtick_strings() && b == b'`' {
      let end = scan_quoted_string(bytes, pos, len, b'`', false);
      em.emit(pos, end, TokenKind::String);
      return Some(end);
   }
   if b.is_ascii_digit() {
      let end = scan_number_end(bytes, pos, len);
      em.emit(pos, end, TokenKind::Number);
      return Some(end);
   }
   None
}
