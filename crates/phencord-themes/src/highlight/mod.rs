#![forbid(unsafe_code)]
#![cfg_attr(
   not(test),
   deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]
//! Pure-Rust linear-time syntax highlighter and Shiki/VSCode theme engine.
//!
//! Emits monotonic, non-overlapping UTF-8 byte-range spans (`HighlightSpan`)
//! aligned with Discord Phoenix's native `StyledSpan` representation.

mod lang_keywords;
pub mod langs;
mod lexer;
mod lexer_config;
mod lexer_scan;
mod lexer_special;
pub mod themes;
mod vscode_json;

#[cfg(test)] mod tests;

pub use langs::normalize_language;
pub use themes::{
   available_themes,
   theme_by_name,
};
pub use vscode_json::{
   MAX_THEME_JSON_BYTES,
   parse_vscode_theme_json,
};

/// Maximum input size (in bytes) highlighted per codeblock, matching Discord's
/// `0x2711` / ~10 KiB cap with headroom for multibyte UTF-8.
pub const MAX_HIGHLIGHT_BYTES: usize = 16_384;

/// A single styled byte range inside the source string.
///
/// Every span emitted by [`highlight_code`] satisfies
/// `start < end <= code.len()`, `code.is_char_boundary(start)`,
/// `code.is_char_boundary(end)`, and monotonic non-overlapping ordering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HighlightSpan {
   pub start:     usize,
   pub end:       usize,
   pub fg:        Option<[u8; 3]>,
   pub bg:        Option<[u8; 3]>,
   pub bold:      bool,
   pub italic:    bool,
   pub underline: bool,
}

/// Semantic token category produced by the linear-time lexer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
   Plain,
   Keyword,
   ControlFlow,
   TypeName,
   Function,
   String,
   Number,
   Comment,
   Operator,
   Punctuation,
   Property,
   Macro,
   Constant,
   Tag,
   Attribute,
   DiffAdd,
   DiffDel,
   DiffHeader,
}

/// Resolved visual style for a [`TokenKind`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TokenStyle {
   pub fg:        Option<[u8; 3]>,
   pub bg:        Option<[u8; 3]>,
   pub bold:      bool,
   pub italic:    bool,
   pub underline: bool,
}

impl TokenStyle {
   /// Unstyled token inheriting the theme's default foreground.
   pub const fn plain() -> Self {
      Self {
         fg:        None,
         bg:        None,
         bold:      false,
         italic:    false,
         underline: false,
      }
   }

   pub const fn fg(rgb: [u8; 3]) -> Self {
      Self {
         fg:        Some(rgb),
         bg:        None,
         bold:      false,
         italic:    false,
         underline: false,
      }
   }

   pub const fn italic(rgb: [u8; 3]) -> Self {
      Self {
         fg:        Some(rgb),
         bg:        None,
         bold:      false,
         italic:    true,
         underline: false,
      }
   }

   pub const fn bold(rgb: [u8; 3]) -> Self {
      Self {
         fg:        Some(rgb),
         bg:        None,
         bold:      true,
         italic:    false,
         underline: false,
      }
   }

   pub const fn fg_bg(fg: [u8; 3], bg: [u8; 3]) -> Self {
      Self {
         fg:        Some(fg),
         bg:        Some(bg),
         bold:      false,
         italic:    false,
         underline: false,
      }
   }
}

/// Per-token color and font-style palette for a syntax theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenPalette {
   pub plain:        TokenStyle,
   pub keyword:      TokenStyle,
   pub control_flow: TokenStyle,
   pub type_name:    TokenStyle,
   pub function:     TokenStyle,
   pub string:       TokenStyle,
   pub number:       TokenStyle,
   pub comment:      TokenStyle,
   pub operator:     TokenStyle,
   pub punctuation:  TokenStyle,
   pub property:     TokenStyle,
   pub macro_token:  TokenStyle,
   pub constant:     TokenStyle,
   pub tag:          TokenStyle,
   pub attribute:    TokenStyle,
   pub diff_add:     TokenStyle,
   pub diff_del:     TokenStyle,
   pub diff_header:  TokenStyle,
}

impl TokenPalette {
   /// Returns the style slot for `kind`.
   pub const fn style_for(&self, kind: TokenKind) -> TokenStyle {
      match kind {
         TokenKind::Plain => self.plain,
         TokenKind::Keyword => self.keyword,
         TokenKind::ControlFlow => self.control_flow,
         TokenKind::TypeName => self.type_name,
         TokenKind::Function => self.function,
         TokenKind::String => self.string,
         TokenKind::Number => self.number,
         TokenKind::Comment => self.comment,
         TokenKind::Operator => self.operator,
         TokenKind::Punctuation => self.punctuation,
         TokenKind::Property => self.property,
         TokenKind::Macro => self.macro_token,
         TokenKind::Constant => self.constant,
         TokenKind::Tag => self.tag,
         TokenKind::Attribute => self.attribute,
         TokenKind::DiffAdd => self.diff_add,
         TokenKind::DiffDel => self.diff_del,
         TokenKind::DiffHeader => self.diff_header,
      }
   }

   /// Updates the style slot for `kind`.
   pub fn set_style(&mut self, kind: TokenKind, style: TokenStyle) {
      match kind {
         TokenKind::Plain => self.plain = style,
         TokenKind::Keyword => self.keyword = style,
         TokenKind::ControlFlow => self.control_flow = style,
         TokenKind::TypeName => self.type_name = style,
         TokenKind::Function => self.function = style,
         TokenKind::String => self.string = style,
         TokenKind::Number => self.number = style,
         TokenKind::Comment => self.comment = style,
         TokenKind::Operator => self.operator = style,
         TokenKind::Punctuation => self.punctuation = style,
         TokenKind::Property => self.property = style,
         TokenKind::Macro => self.macro_token = style,
         TokenKind::Constant => self.constant = style,
         TokenKind::Tag => self.tag = style,
         TokenKind::Attribute => self.attribute = style,
         TokenKind::DiffAdd => self.diff_add = style,
         TokenKind::DiffDel => self.diff_del = style,
         TokenKind::DiffHeader => self.diff_header = style,
      }
   }
}

/// Static built-in Shiki/VSCode syntax theme definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightTheme {
   pub id:     &'static str,
   pub name:   &'static str,
   pub bg:     [u8; 3],
   pub fg:     [u8; 3],
   pub colors: TokenPalette,
}

impl HighlightTheme {
   /// Returns the effective [`TokenStyle`] for `kind`, falling back to
   /// `self.fg`.
   pub const fn style_for(&self, kind: TokenKind) -> TokenStyle {
      let mut style = self.colors.style_for(kind);
      if style.fg.is_none() {
         style.fg = Some(self.fg);
      }
      style
   }
}

/// Owned custom syntax theme parsed from a VSCode/TextMate JSON subset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedHighlightTheme {
   pub id:     String,
   pub name:   String,
   pub bg:     [u8; 3],
   pub fg:     [u8; 3],
   pub colors: TokenPalette,
}

impl OwnedHighlightTheme {
   /// Returns the effective [`TokenStyle`] for `kind`, falling back to
   /// `self.fg`.
   pub const fn style_for(&self, kind: TokenKind) -> TokenStyle {
      let mut style = self.colors.style_for(kind);
      if style.fg.is_none() {
         style.fg = Some(self.fg);
      }
      style
   }

   /// Highlights `code` in `lang` using this custom theme.
   pub fn highlight_code(&self, lang: &str, code: &str) -> Vec<HighlightSpan> {
      highlight_with_palette(lang, code, self.fg, &self.colors)
   }
}

/// Highlights `code` using a linear-time O(N) single-pass scanner and `theme`.
///
/// Inputs longer than [`MAX_HIGHLIGHT_BYTES`] are truncated safely at a UTF-8
/// character boundary. Unknown languages emit a single plain span in
/// `theme.fg`.
pub fn highlight_code(lang: &str, code: &str, theme: &HighlightTheme) -> Vec<HighlightSpan> {
   highlight_with_palette(lang, code, theme.fg, &theme.colors)
}

fn highlight_with_palette(
   lang: &str,
   code: &str,
   default_fg: [u8; 3],
   palette: &TokenPalette,
) -> Vec<HighlightSpan> {
   let src = truncate_utf8(code, MAX_HIGHLIGHT_BYTES);
   if src.is_empty() {
      return Vec::new();
   }
   let Some(lang_id) = langs::resolve_lang(lang) else {
      return vec![HighlightSpan {
         start:     0,
         end:       src.len(),
         fg:        Some(default_fg),
         bg:        None,
         bold:      false,
         italic:    false,
         underline: false,
      }];
   };
   lexer::tokenize(lang_id, src, default_fg, palette)
}

/// Truncates `s` to at most `max_bytes` bytes without splitting a UTF-8 char.
pub(crate) fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
   if s.len() <= max_bytes {
      return s;
   }
   let mut end = max_bytes;
   while end > 0 && !s.is_char_boundary(end) {
      end -= 1;
   }
   &s[..end]
}
