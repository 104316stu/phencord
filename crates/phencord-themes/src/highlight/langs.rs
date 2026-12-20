//! Language definitions, alias normalization, and classifier dispatch for the
//! linear-time syntax highlighter.

use super::{
   TokenKind,
   lang_keywords::{
      classify_sql,
      is_constant,
      is_control_flow,
      is_keyword,
      is_type_name,
   },
};

/// Canonical language identifiers supported by the highlighter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LangId {
   Rust,
   JavaScript,
   TypeScript,
   Python,
   Go,
   C,
   Cpp,
   Java,
   CSharp,
   Json,
   Html,
   Css,
   Sql,
   Shell,
   Yaml,
   Toml,
   Markdown,
   Diff,
   Lua,
   Ruby,
   Php,
}

impl LangId {
   pub(crate) const fn canonical_name(self) -> &'static str {
      match self {
         Self::Rust => "rust",
         Self::JavaScript => "javascript",
         Self::TypeScript => "typescript",
         Self::Python => "python",
         Self::Go => "go",
         Self::C => "c",
         Self::Cpp => "cpp",
         Self::Java => "java",
         Self::CSharp => "csharp",
         Self::Json => "json",
         Self::Html => "html",
         Self::Css => "css",
         Self::Sql => "sql",
         Self::Shell => "shell",
         Self::Yaml => "yaml",
         Self::Toml => "toml",
         Self::Markdown => "markdown",
         Self::Diff => "diff",
         Self::Lua => "lua",
         Self::Ruby => "ruby",
         Self::Php => "php",
      }
   }

   pub(crate) const fn has_slash_comments(self) -> bool {
      matches!(
         self,
         Self::Rust
            | Self::JavaScript
            | Self::TypeScript
            | Self::Go
            | Self::C
            | Self::Cpp
            | Self::Java
            | Self::CSharp
            | Self::Json
            | Self::Css
            | Self::Php
      )
   }

   pub(crate) const fn has_block_comments(self) -> bool {
      matches!(
         self,
         Self::Rust
            | Self::JavaScript
            | Self::TypeScript
            | Self::Go
            | Self::C
            | Self::Cpp
            | Self::Java
            | Self::CSharp
            | Self::Json
            | Self::Css
            | Self::Sql
            | Self::Php
      )
   }

   pub(crate) const fn has_hash_comments(self) -> bool {
      matches!(
         self,
         Self::Python | Self::Shell | Self::Yaml | Self::Toml | Self::Ruby | Self::Php
      )
   }

   pub(crate) const fn has_dash_comments(self) -> bool {
      matches!(self, Self::Sql | Self::Lua)
   }

   pub(crate) const fn has_backtick_strings(self) -> bool {
      matches!(
         self,
         Self::JavaScript | Self::TypeScript | Self::Go | Self::Sql | Self::Shell
      )
   }

   pub(crate) const fn has_triple_strings(self) -> bool {
      matches!(self, Self::Python | Self::Toml)
   }

   pub(crate) const fn has_at_decorators(self) -> bool {
      matches!(
         self,
         Self::Python | Self::JavaScript | Self::TypeScript | Self::Java | Self::CSharp | Self::Css
      )
   }

   pub(crate) const fn has_pascal_types(self) -> bool {
      matches!(
         self,
         Self::Rust
            | Self::JavaScript
            | Self::TypeScript
            | Self::Python
            | Self::Go
            | Self::Cpp
            | Self::Java
            | Self::CSharp
            | Self::Ruby
            | Self::Php
      )
   }
}

/// Normalizes a codeblock language tag or alias to its canonical name.
///
/// Returns `None` for empty or unrecognized language tags.
pub fn normalize_language(lang: &str) -> Option<&'static str> {
   resolve_lang(lang).map(LangId::canonical_name)
}

pub(crate) fn resolve_lang(lang: &str) -> Option<LangId> {
   let trimmed = lang.trim();
   if trimmed.is_empty() || trimmed.len() > 24 {
      return None;
   }
   let mut buf = [0u8; 24];
   for (dst, src) in buf.iter_mut().zip(trimmed.bytes()) {
      *dst = src.to_ascii_lowercase();
   }
   match &buf[..trimmed.len()] {
      b"rs" | b"rust" => Some(LangId::Rust),
      b"js" | b"jsx" | b"mjs" | b"cjs" | b"javascript" => Some(LangId::JavaScript),
      b"ts" | b"tsx" | b"mts" | b"cts" | b"typescript" => Some(LangId::TypeScript),
      b"py" | b"pyi" | b"pyw" | b"python" => Some(LangId::Python),
      b"go" | b"golang" => Some(LangId::Go),
      b"c" | b"h" => Some(LangId::C),
      b"cpp" | b"cc" | b"cxx" | b"hpp" | b"hh" | b"hxx" | b"c++" | b"h++" => Some(LangId::Cpp),
      b"java" => Some(LangId::Java),
      b"cs" | b"csharp" | b"c#" => Some(LangId::CSharp),
      b"json" | b"jsonc" | b"json5" => Some(LangId::Json),
      b"html" | b"htm" | b"xml" | b"svg" | b"xhtml" => Some(LangId::Html),
      b"css" | b"scss" | b"sass" | b"less" => Some(LangId::Css),
      b"sql" | b"sqlite" | b"postgres" | b"postgresql" | b"mysql" => Some(LangId::Sql),
      b"sh" | b"bash" | b"zsh" | b"shell" | b"fish" | b"console" => Some(LangId::Shell),
      b"yaml" | b"yml" => Some(LangId::Yaml),
      b"toml" => Some(LangId::Toml),
      b"md" | b"markdown" | b"mdx" => Some(LangId::Markdown),
      b"diff" | b"patch" => Some(LangId::Diff),
      b"lua" => Some(LangId::Lua),
      b"rb" | b"ruby" => Some(LangId::Ruby),
      b"php" | b"phtml" => Some(LangId::Php),
      _ => None,
   }
}

/// Classifies an identifier word according to language-specific keyword tables.
pub(crate) fn classify_ident(lang: LangId, word: &str, followed_by_paren: bool) -> TokenKind {
   if lang == LangId::Sql {
      let mut buf = [0u8; 32];
      if word.len() <= buf.len() {
         for (dst, src) in buf.iter_mut().zip(word.bytes()) {
            *dst = src.to_ascii_lowercase();
         }
         if let Ok(lower) = std::str::from_utf8(&buf[..word.len()]) {
            return classify_sql(lower, followed_by_paren);
         }
      }
      return if followed_by_paren {
         TokenKind::Function
      } else {
         TokenKind::Plain
      };
   }

   if is_control_flow(lang, word) {
      return TokenKind::ControlFlow;
   }
   if is_keyword(lang, word) {
      return TokenKind::Keyword;
   }
   if is_constant(lang, word) {
      return TokenKind::Constant;
   }
   if is_type_name(lang, word) {
      return TokenKind::TypeName;
   }
   if followed_by_paren {
      return TokenKind::Function;
   }
   if lang.has_pascal_types() {
      if is_pascal_case(word) {
         return TokenKind::TypeName;
      }
      if is_screaming_snake(word) {
         return TokenKind::Constant;
      }
   }
   TokenKind::Plain
}

fn is_pascal_case(word: &str) -> bool {
   let bytes = word.as_bytes();
   let Some(&first) = bytes.first() else {
      return false;
   };
   first.is_ascii_uppercase() && bytes.iter().any(u8::is_ascii_lowercase)
}

fn is_screaming_snake(word: &str) -> bool {
   let bytes = word.as_bytes();
   if bytes.len() < 2 {
      return false;
   }
   let mut has_upper = false;
   for &b in bytes {
      if b.is_ascii_uppercase() {
         has_upper = true;
      } else if !b.is_ascii_digit() && b != b'_' {
         return false;
      }
   }
   has_upper
}
