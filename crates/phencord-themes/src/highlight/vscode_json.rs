//! Bounded custom VSCode/TextMate JSON theme subset parser using typed
//! `serde::Deserialize` structs (no `serde_json::Value` DOM allocations).

use serde::Deserialize;

use super::{
   OwnedHighlightTheme,
   TokenKind,
   TokenStyle,
   themes::{
      DARK_PLUS,
      normalize_theme_key,
   },
};
use crate::color::parse_css_color;

/// Maximum accepted byte length for custom VSCode/TextMate theme JSON files.
pub const MAX_THEME_JSON_BYTES: usize = 128 * 1024;

#[derive(Deserialize)]
struct RawVscodeTheme {
   #[serde(default)]
   name:         Option<String>,
   #[serde(default)]
   colors:       Option<RawEditorColors>,
   #[serde(default, rename = "tokenColors")]
   token_colors: Vec<RawTokenColor>,
}

#[derive(Deserialize)]
struct RawEditorColors {
   #[serde(default, rename = "editor.background")]
   editor_background: Option<String>,
   #[serde(default, rename = "editor.foreground")]
   editor_foreground: Option<String>,
}

#[derive(Deserialize)]
struct RawTokenColor {
   #[serde(default)]
   scope:    Option<RawScope>,
   #[serde(default)]
   settings: RawTokenSettings,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawScope {
   One(String),
   Many(Vec<String>),
}

#[derive(Default, Deserialize)]
struct RawTokenSettings {
   #[serde(default)]
   foreground: Option<String>,
   #[serde(default)]
   background: Option<String>,
   #[serde(default, rename = "fontStyle")]
   font_style: Option<String>,
}

const TOKEN_SLOTS: usize = 18;

const fn kind_index(kind: TokenKind) -> usize {
   match kind {
      TokenKind::Plain => 0,
      TokenKind::Keyword => 1,
      TokenKind::ControlFlow => 2,
      TokenKind::TypeName => 3,
      TokenKind::Function => 4,
      TokenKind::String => 5,
      TokenKind::Number => 6,
      TokenKind::Comment => 7,
      TokenKind::Operator => 8,
      TokenKind::Punctuation => 9,
      TokenKind::Property => 10,
      TokenKind::Macro => 11,
      TokenKind::Constant => 12,
      TokenKind::Tag => 13,
      TokenKind::Attribute => 14,
      TokenKind::DiffAdd => 15,
      TokenKind::DiffDel => 16,
      TokenKind::DiffHeader => 17,
   }
}

/// Parses a VSCode / TextMate JSON theme subset (bounded to `128 KiB`).
///
/// Missing colors and token rules inherit defaults from [`DARK_PLUS`].
pub fn parse_vscode_theme_json(json: &str) -> Result<OwnedHighlightTheme, String> {
   if json.len() > MAX_THEME_JSON_BYTES {
      return Err(format!(
         "theme JSON exceeds maximum allowed size ({} > {} bytes)",
         json.len(),
         MAX_THEME_JSON_BYTES
      ));
   }

   let raw: RawVscodeTheme =
      serde_json::from_str(json).map_err(|err| format!("invalid VSCode theme JSON: {err}"))?;

   let name = raw
      .name
      .as_deref()
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .unwrap_or("Custom Theme")
      .to_owned();
   let id = {
      let key = normalize_theme_key(&name);
      if key.is_empty() {
         "custom".to_owned()
      } else {
         key
      }
   };

   let mut bg = raw
      .colors
      .as_ref()
      .and_then(|c| c.editor_background.as_deref())
      .and_then(parse_rgb);
   let mut fg = raw
      .colors
      .as_ref()
      .and_then(|c| c.editor_foreground.as_deref())
      .and_then(parse_rgb);

   let mut colors = DARK_PLUS.colors;
   let mut priorities = [(0u8, 0usize); TOKEN_SLOTS];

   for (order, rule) in raw.token_colors.iter().enumerate() {
      let Some(ref scope) = rule.scope else {
         if fg.is_none() {
            fg = rule.settings.foreground.as_deref().and_then(parse_rgb);
         }
         if bg.is_none() {
            bg = rule.settings.background.as_deref().and_then(parse_rgb);
         }
         continue;
      };

      let rule_fg = rule.settings.foreground.as_deref().and_then(parse_rgb);
      let rule_bg = rule.settings.background.as_deref().and_then(parse_rgb);
      let font_style = rule.settings.font_style.as_deref();
      if rule_fg.is_none() && rule_bg.is_none() && font_style.is_none() {
         continue;
      }

      let apply_scope = |entry: &str,
                         colors: &mut super::TokenPalette,
                         priorities: &mut [(u8, usize); TOKEN_SLOTS]| {
         for raw_part in entry.split(',') {
            let trimmed = raw_part.trim();
            if let Some((kind, spec)) = map_scope(trimmed) {
               let slot = kind_index(kind);
               let candidate = (spec, order + 1);
               if candidate >= priorities[slot] {
                  priorities[slot] = candidate;
                  let mut style = colors.style_for(kind);
                  if let Some(c) = rule_fg {
                     style.fg = Some(c);
                  }
                  if let Some(c) = rule_bg {
                     style.bg = Some(c);
                  }
                  if let Some(fs) = font_style {
                     apply_font_style(&mut style, fs);
                  }
                  colors.set_style(kind, style);
               }
            }
         }
      };

      match scope {
         RawScope::One(s) => apply_scope(s, &mut colors, &mut priorities),
         RawScope::Many(list) => {
            for s in list {
               apply_scope(s, &mut colors, &mut priorities);
            }
         },
      }
   }

   Ok(OwnedHighlightTheme {
      id,
      name,
      bg: bg.unwrap_or(DARK_PLUS.bg),
      fg: fg.unwrap_or(DARK_PLUS.fg),
      colors,
   })
}

fn parse_rgb(raw: &str) -> Option<[u8; 3]> {
   let c = parse_css_color(raw)?;
   if c.a == 0 {
      return None;
   }
   Some([c.r, c.g, c.b])
}

fn apply_font_style(style: &mut TokenStyle, raw: &str) {
   style.bold = false;
   style.italic = false;
   style.underline = false;
   for token in raw.split_whitespace() {
      if token.eq_ignore_ascii_case("bold") {
         style.bold = true;
      } else if token.eq_ignore_ascii_case("italic") {
         style.italic = true;
      } else if token.eq_ignore_ascii_case("underline") {
         style.underline = true;
      }
   }
}

/// Maps a TextMate scope selector to `(TokenKind, specificity)`.
/// Higher specificity wins regardless of rule order in the JSON array.
fn map_scope(scope: &str) -> Option<(TokenKind, u8)> {
   let s = scope.to_ascii_lowercase();
   if s == "comment" || s.starts_with("comment.") || s.starts_with("punctuation.definition.comment")
   {
      let spec = if s == "comment" { 2 } else { 3 };
      return Some((TokenKind::Comment, spec));
   }
   if s.starts_with("keyword.control") {
      return Some((TokenKind::ControlFlow, 4));
   }
   if s.starts_with("keyword.operator") {
      return Some((TokenKind::Operator, 4));
   }
   if s.starts_with("entity.name.function.macro")
      || s.starts_with("meta.macro")
      || s.starts_with("entity.name.tag.macro")
      || s.starts_with("meta.annotation")
      || s.starts_with("storage.type.annotation")
   {
      return Some((TokenKind::Macro, 5));
   }
   if s.starts_with("entity.name.function")
      || s.starts_with("support.function")
      || s.starts_with("meta.function-call")
   {
      return Some((TokenKind::Function, 3));
   }
   if s.starts_with("storage.type")
      || s.starts_with("entity.name.type")
      || s.starts_with("entity.name.class")
      || s.starts_with("entity.name.struct")
      || s.starts_with("entity.name.enum")
      || s.starts_with("entity.name.trait")
      || s.starts_with("support.type")
      || s.starts_with("support.class")
   {
      return Some((TokenKind::TypeName, 3));
   }
   if s == "storage" || s.starts_with("storage.") || s == "keyword" || s.starts_with("keyword.") {
      return Some((TokenKind::Keyword, 2));
   }
   if s == "string" || s.starts_with("string.") {
      return Some((TokenKind::String, 2));
   }
   if s.starts_with("constant.numeric") {
      return Some((TokenKind::Number, 4));
   }
   if s.starts_with("constant.language")
      || s.starts_with("constant.character")
      || s == "constant"
      || s.starts_with("constant.")
      || s.starts_with("variable.other.constant")
   {
      return Some((TokenKind::Constant, 2));
   }
   if s.starts_with("variable.other.property")
      || s.starts_with("variable.other.member")
      || s.starts_with("support.type.property-name")
      || s.starts_with("meta.object-literal.key")
   {
      return Some((TokenKind::Property, 4));
   }
   if s.starts_with("entity.name.tag") {
      return Some((TokenKind::Tag, 3));
   }
   if s.starts_with("entity.other.attribute-name") {
      return Some((TokenKind::Attribute, 3));
   }
   if s.starts_with("markup.inserted") {
      return Some((TokenKind::DiffAdd, 3));
   }
   if s.starts_with("markup.deleted") {
      return Some((TokenKind::DiffDel, 3));
   }
   if s.starts_with("meta.diff.range")
      || s.starts_with("meta.diff.header")
      || s.starts_with("markup.changed")
   {
      return Some((TokenKind::DiffHeader, 3));
   }
   if s == "punctuation" || s.starts_with("punctuation.") {
      return Some((TokenKind::Punctuation, 1));
   }
   None
}
