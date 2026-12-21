//! Strict custom Shiki/VSCode theme URL validation and bounded typed JSON
//! parsing (zero `serde_json::Value` DOM parsing).

use std::{
   fmt,
   net::IpAddr,
};

use serde::{
   Deserialize,
   de::{
      self,
      Deserializer,
      IgnoredAny,
      MapAccess,
      SeqAccess,
      Visitor,
   },
};

use crate::themes::{
   ThemePalette,
   builtin_dark_plus,
   normalize_key,
};

pub const MAX_THEME_JSON_BYTES: usize = 128 * 1024;
pub const MAX_CUSTOM_URL_BYTES: usize = 1024;
pub const MAX_TOKEN_COLOR_RULES: usize = 256;
pub const MAX_SCOPES_PER_RULE: usize = 32;

/// Exact lowercase hosts allowed for optional custom HTTPS theme JSON fetches.
pub const ALLOWED_CUSTOM_THEME_HOSTS: &[&str] =
   &["raw.githubusercontent.com", "unpkg.com", "cdn.jsdelivr.net"];

fn has_ctrl_or_bidi(s: &str) -> bool {
   s.chars().any(|c| {
      let code = c as u32;
      code <= 0x1F
         || (0x7F..=0x9F).contains(&code)
         || matches!(
             code,
             0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
         )
   })
}

/// Validates an optional custom Shiki/VSCode theme URL strictly against the
/// `https://` allowlist (`raw.githubusercontent.com`, `unpkg.com`, `cdn.jsdelivr.net`).
pub fn validate_custom_theme_url(raw: &str) -> Option<String> {
   let trimmed = raw.trim();
   if trimmed.is_empty()
      || trimmed.len() > MAX_CUSTOM_URL_BYTES
      || trimmed.contains('#')
      || trimmed.contains('\\')
      || trimmed.chars().any(char::is_whitespace)
      || has_ctrl_or_bidi(trimmed)
   {
      return None;
   }
   let rest = trimmed.strip_prefix("https://")?;
   let (authority, path_and_query) = rest.split_once('/')?;
   if authority.contains('@') || authority.ends_with('.') {
      return None;
   }
   let host = if let Some((h, port)) = authority.split_once(':') {
      if port != "443" {
         return None;
      }
      h
   } else {
      authority
   };
   if host.parse::<IpAddr>().is_ok() {
      return None;
   }
   let lower_host = host.to_ascii_lowercase();
   if !ALLOWED_CUSTOM_THEME_HOSTS.contains(&lower_host.as_str()) {
      return None;
   }
   let path = path_and_query.split('?').next().unwrap_or(path_and_query);
   if path.is_empty() || path.contains("..") {
      return None;
   }
   let lower_path = path.to_ascii_lowercase();
   if lower_path.contains("%2e") || lower_path.contains("%2f") || lower_path.contains("%5c") {
      return None;
   }
   Some(trimmed.to_owned())
}

#[derive(Deserialize)]
struct RawVscodeTheme {
   #[serde(default)]
   name:         Option<String>,
   #[serde(default)]
   colors:       Option<RawEditorColors>,
   #[serde(default, rename = "tokenColors")]
   token_colors: BoundedTokenColors,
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
   scope:    Option<BoundedScopes>,
   #[serde(default)]
   settings: Option<RawTokenSettings>,
}

#[derive(Default)]
struct BoundedTokenColors(Vec<RawTokenColor>);

impl<'de> Deserialize<'de> for BoundedTokenColors {
   fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
   where
      D: Deserializer<'de>,
   {
      deserializer.deserialize_option(BoundedTokenColorsVisitor)
   }
}

struct BoundedTokenColorsVisitor;

impl<'de> Visitor<'de> for BoundedTokenColorsVisitor {
   type Value = BoundedTokenColors;

   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("null or an array of token color rules")
   }

   fn visit_none<E>(self) -> Result<Self::Value, E>
   where
      E: de::Error,
   {
      Ok(BoundedTokenColors::default())
   }

   fn visit_unit<E>(self) -> Result<Self::Value, E>
   where
      E: de::Error,
   {
      Ok(BoundedTokenColors::default())
   }

   fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
   where
      D: Deserializer<'de>,
   {
      deserializer.deserialize_seq(TokenColorsSeqVisitor)
   }
}

struct TokenColorsSeqVisitor;

impl<'de> Visitor<'de> for TokenColorsSeqVisitor {
   type Value = BoundedTokenColors;

   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("an array of token color rules")
   }

   fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
   where
      A: SeqAccess<'de>,
   {
      let mut rules = Vec::new();
      while rules.len() < MAX_TOKEN_COLOR_RULES {
         let Some(item) = seq.next_element::<Option<RawTokenColor>>()? else {
            return Ok(BoundedTokenColors(rules));
         };
         if let Some(rule) = item {
            rules.push(rule);
         }
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(BoundedTokenColors(rules))
   }
}

#[derive(Default)]
struct BoundedScopes(Vec<String>);

impl<'de> Deserialize<'de> for BoundedScopes {
   fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
   where
      D: Deserializer<'de>,
   {
      deserializer.deserialize_any(BoundedScopesVisitor)
   }
}

struct BoundedScopesVisitor;

impl<'de> Visitor<'de> for BoundedScopesVisitor {
   type Value = BoundedScopes;

   fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      f.write_str("a scope string, an array of scope strings, null, or an object")
   }

   fn visit_none<E>(self) -> Result<Self::Value, E>
   where
      E: de::Error,
   {
      Ok(BoundedScopes::default())
   }

   fn visit_unit<E>(self) -> Result<Self::Value, E>
   where
      E: de::Error,
   {
      Ok(BoundedScopes::default())
   }

   fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
   where
      E: de::Error,
   {
      Ok(BoundedScopes(vec![value.to_owned()]))
   }

   fn visit_string<E>(self, value: String) -> Result<Self::Value, E>
   where
      E: de::Error,
   {
      Ok(BoundedScopes(vec![value]))
   }

   fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
   where
      A: SeqAccess<'de>,
   {
      let mut scopes = Vec::new();
      while scopes.len() < MAX_SCOPES_PER_RULE {
         let Some(item) = seq.next_element::<Option<String>>()? else {
            return Ok(BoundedScopes(scopes));
         };
         if let Some(scope) = item {
            scopes.push(scope);
         }
      }
      while seq.next_element::<IgnoredAny>()?.is_some() {}
      Ok(BoundedScopes(scopes))
   }

   fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
   where
      A: MapAccess<'de>,
   {
      while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
      Ok(BoundedScopes::default())
   }
}

#[derive(Default, Deserialize)]
struct RawTokenSettings {
   #[serde(default)]
   foreground: Option<String>,
   #[serde(default)]
   background: Option<String>,
}

fn parse_hex_rgb(raw: &str) -> Option<[u8; 3]> {
   let hex = raw.trim().strip_prefix('#')?;
   if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
      return None;
   }
   match hex.len() {
      3 | 4 => {
         if hex.len() == 4 && (hex.as_bytes()[3] as char).to_digit(16)? == 0 {
            return None;
         }
         let mut nibbles = [0u8; 3];
         for (slot, b) in nibbles.iter_mut().zip(hex.bytes().take(3)) {
            let d = (b as char).to_digit(16)? as u8;
            *slot = (d << 4) | d;
         }
         Some(nibbles)
      },
      6 | 8 => {
         if hex.len() == 8 && u8::from_str_radix(&hex[6..8], 16).ok()? == 0 {
            return None;
         }
         let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
         let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
         let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
         Some([r, g, b])
      },
      _ => None,
   }
}

const SLOT_CONTROL_FLOW: usize = 0;
const SLOT_OPERATOR: usize = 1;
const SLOT_KEYWORD: usize = 2;
const SLOT_PROPERTY: usize = 3;
const SLOT_TYPE_NAME: usize = 4;
const SLOT_FUNCTION: usize = 5;
const SLOT_STRING: usize = 6;
const SLOT_NUMBER: usize = 7;
const SLOT_CONSTANT: usize = 8;
const SLOT_COMMENT: usize = 9;
const SLOT_TAG: usize = 10;
const SLOT_DIFF_ADD: usize = 11;
const SLOT_DIFF_DEL: usize = 12;

fn scope_matches(s: &str, prefix: &str) -> bool {
   s == prefix || s.strip_prefix(prefix).is_some_and(|r| r.starts_with('.'))
}

fn set_ranked(slot: &mut [u8; 3], rank_slot: &mut u8, exact: bool, color: [u8; 3]) {
   let rank = if exact { 2 } else { 1 };
   if rank > *rank_slot || (rank == 2 && *rank_slot == 2) {
      *rank_slot = rank;
      *slot = color;
   }
}

fn apply_scope_color(
   palette: &mut ThemePalette,
   ranks: &mut [u8; 13],
   scope: &str,
   color: [u8; 3],
) {
   for part in scope.split(',') {
      let s = part.trim().to_ascii_lowercase();
      if scope_matches(&s, "keyword.control") {
         set_ranked(
            &mut palette.control_flow,
            &mut ranks[SLOT_CONTROL_FLOW],
            s == "keyword.control",
            color,
         );
      } else if scope_matches(&s, "keyword.operator") {
         set_ranked(
            &mut palette.operator,
            &mut ranks[SLOT_OPERATOR],
            s == "keyword.operator",
            color,
         );
      } else if scope_matches(&s, "keyword") || scope_matches(&s, "storage") {
         set_ranked(
            &mut palette.keyword,
            &mut ranks[SLOT_KEYWORD],
            s == "keyword" || s == "storage",
            color,
         );
      } else if scope_matches(&s, "variable.other.property")
         || scope_matches(&s, "support.type.property-name")
      {
         set_ranked(
            &mut palette.property,
            &mut ranks[SLOT_PROPERTY],
            s == "variable.other.property" || s == "support.type.property-name",
            color,
         );
      } else if scope_matches(&s, "entity.name.type") || scope_matches(&s, "support.type") {
         set_ranked(
            &mut palette.type_name,
            &mut ranks[SLOT_TYPE_NAME],
            s == "entity.name.type" || s == "support.type",
            color,
         );
      } else if scope_matches(&s, "entity.name.function") || scope_matches(&s, "support.function") {
         set_ranked(
            &mut palette.function,
            &mut ranks[SLOT_FUNCTION],
            s == "entity.name.function" || s == "support.function",
            color,
         );
      } else if scope_matches(&s, "string") {
         set_ranked(
            &mut palette.string,
            &mut ranks[SLOT_STRING],
            s == "string",
            color,
         );
      } else if scope_matches(&s, "constant.numeric") {
         set_ranked(
            &mut palette.number,
            &mut ranks[SLOT_NUMBER],
            s == "constant.numeric",
            color,
         );
      } else if scope_matches(&s, "constant") {
         set_ranked(
            &mut palette.constant,
            &mut ranks[SLOT_CONSTANT],
            s == "constant",
            color,
         );
      } else if scope_matches(&s, "comment") {
         set_ranked(
            &mut palette.comment,
            &mut ranks[SLOT_COMMENT],
            s == "comment",
            color,
         );
      } else if scope_matches(&s, "entity.name.tag") {
         set_ranked(
            &mut palette.tag,
            &mut ranks[SLOT_TAG],
            s == "entity.name.tag",
            color,
         );
      } else if scope_matches(&s, "markup.inserted") {
         set_ranked(
            &mut palette.diff_add,
            &mut ranks[SLOT_DIFF_ADD],
            s == "markup.inserted",
            color,
         );
      } else if scope_matches(&s, "markup.deleted") {
         set_ranked(
            &mut palette.diff_del,
            &mut ranks[SLOT_DIFF_DEL],
            s == "markup.deleted",
            color,
         );
      }
   }
}

/// Parses a bounded (`<= 128 KiB`) custom VSCode/Shiki theme JSON subset using
/// typed `serde::Deserialize` structs. Missing slots inherit from `dark-plus`.
pub fn parse_custom_theme_json(json: &str) -> Result<ThemePalette, &'static str> {
   if json.len() > MAX_THEME_JSON_BYTES {
      return Err("theme JSON exceeds 128 KiB limit");
   }
   let raw: RawVscodeTheme = serde_json::from_str(json).map_err(|_| "invalid Shiki theme JSON")?;
   let mut palette = builtin_dark_plus();
   palette.is_custom = true;
   let name = raw
      .name
      .as_deref()
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .unwrap_or("Custom Theme");
   palette.name = name.chars().take(64).collect();
   let key = normalize_key(&palette.name);
   palette.id = if key.is_empty() {
      "custom".to_owned()
   } else {
      key
   };
   if let Some(ref colors) = raw.colors {
      if let Some(bg) = colors.editor_background.as_deref().and_then(parse_hex_rgb) {
         palette.bg = bg;
      }
      if let Some(fg) = colors.editor_foreground.as_deref().and_then(parse_hex_rgb) {
         palette.fg = fg;
      }
   }
   let mut ranks = [0u8; 13];
   for rule in &raw.token_colors.0 {
      let Some(ref settings) = rule.settings else {
         continue;
      };
      let fg = settings.foreground.as_deref().and_then(parse_hex_rgb);
      match rule.scope {
         None => {
            if raw
               .colors
               .as_ref()
               .and_then(|c| c.editor_foreground.as_ref())
               .is_none()
            {
               if let Some(c) = fg {
                  palette.fg = c;
               }
            }
            if raw
               .colors
               .as_ref()
               .and_then(|c| c.editor_background.as_ref())
               .is_none()
            {
               if let Some(bg) = settings.background.as_deref().and_then(parse_hex_rgb) {
                  palette.bg = bg;
               }
            }
         },
         Some(ref scopes) => {
            if let Some(c) = fg {
               for s in &scopes.0 {
                  apply_scope_color(&mut palette, &mut ranks, s, c);
               }
            }
         },
      }
   }
   Ok(palette)
}
