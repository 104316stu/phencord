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
         let mut nibbles = [0u8; 3];
         for (slot, b) in nibbles.iter_mut().zip(hex.bytes().take(3)) {
            let d = (b as char).to_digit(16)? as u8;
            *slot = (d << 4) | d;
         }
         Some(nibbles)
      },
      6 | 8 => {
         let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
         let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
         let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
         Some([r, g, b])
      },
      _ => None,
   }
}

fn apply_scope_color(palette: &mut ThemePalette, scope: &str, color: [u8; 3]) {
   for part in scope.split(',') {
      let s = part.trim();
      if s.starts_with("keyword.control") {
         palette.control_flow = color;
      } else if s.starts_with("keyword.operator") {
         palette.operator = color;
      } else if s.starts_with("keyword") || s.starts_with("storage") {
         palette.keyword = color;
      } else if s.starts_with("variable.other.property")
         || s.starts_with("support.type.property-name")
      {
         palette.property = color;
      } else if s.starts_with("entity.name.type") || s.starts_with("support.type") {
         palette.type_name = color;
      } else if s.starts_with("entity.name.function") || s.starts_with("support.function") {
         palette.function = color;
      } else if s.starts_with("string") {
         palette.string = color;
      } else if s.starts_with("constant.numeric") {
         palette.number = color;
      } else if s.starts_with("constant") {
         palette.constant = color;
      } else if s.starts_with("comment") {
         palette.comment = color;
      } else if s.starts_with("entity.name.tag") {
         palette.tag = color;
      } else if s.starts_with("markup.inserted") {
         palette.diff_add = color;
      } else if s.starts_with("markup.deleted") {
         palette.diff_del = color;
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
                  apply_scope_color(&mut palette, s, c);
               }
            }
         },
      }
   }
   Ok(palette)
}
