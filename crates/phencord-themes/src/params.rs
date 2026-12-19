//! Sunbird-compatible `@param` theme header tags and value resolution.
//!
//! Supported header comment tags:
//! ```text
//! @param speed number 1 0.25..4 Speed
//! @param glow color #ff7a3c Glow
//! @param trails switch on Trails
//! @param mood select calm|wild Mood
//! ```
//!
//! Values are exposed to CSS as `var(--param-<name>)` (and as a fallback
//! `var(--<name>)` when the stylesheet does not define `--<name>` itself).

use std::collections::{
   BTreeMap,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use crate::color::{
   Color,
   parse_css_color,
};

/// Maximum number of `@param` tags accepted from a single theme file.
pub const MAX_PARAMS: usize = 16;
/// Maximum number of options accepted by a `select` parameter.
pub const MAX_OPTIONS: usize = 16;
/// Maximum byte length of a parameter name.
pub const MAX_PARAM_NAME: usize = 32;

/// Parsed `@param` declaration from a `.theme.css` header block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamSpec {
   pub name:  String,
   #[serde(default)]
   pub label: String,
   #[serde(flatten)]
   pub kind:  ParamKind,
}

impl Eq for ParamSpec {}

/// Typed parameter kind and default value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ParamKind {
   Number {
      default: f64,
      #[serde(default, skip_serializing_if = "Option::is_none")]
      min:     Option<f64>,
      #[serde(default, skip_serializing_if = "Option::is_none")]
      max:     Option<f64>,
   },
   Color {
      default: Color,
   },
   Switch {
      default: bool,
   },
   Select {
      options: Vec<String>,
   },
}

impl ParamSpec {
   /// Returns the human-readable display label (falling back to `name`).
   pub fn display_label(&self) -> &str {
      if self.label.is_empty() {
         &self.name
      } else {
         &self.label
      }
   }

   /// Formats the parameter's default value as stored/displayed text.
   pub fn default_value_str(&self) -> String {
      match &self.kind {
         ParamKind::Number { default, .. } => format_number(*default),
         ParamKind::Color { default } => default.to_hex(),
         ParamKind::Switch { default } => if *default { "1" } else { "0" }.to_owned(),
         ParamKind::Select { options } => options.first().cloned().unwrap_or_default(),
      }
   }

   /// Normalizes an optional saved user value against this parameter's type and
   /// bounds, returning the canonical CSS custom-property string.
   pub fn resolve_css_value(&self, saved: Option<&str>) -> String {
      let raw = saved.map(str::trim).filter(|s| !s.is_empty());
      match &self.kind {
         ParamKind::Number { default, min, max } => {
            let mut val = raw
               .and_then(|s| s.parse::<f64>().ok())
               .filter(|v| v.is_finite())
               .unwrap_or(*default);
            if let Some(lo) = *min {
               val = val.max(lo);
            }
            if let Some(hi) = *max {
               val = val.min(hi);
            }
            format_number(val)
         },
         ParamKind::Color { default } => raw.and_then(parse_css_color).unwrap_or(*default).to_hex(),
         ParamKind::Switch { default } => {
            let on = raw.and_then(parse_switch_bool).unwrap_or(*default);
            if on { "1" } else { "0" }.to_owned()
         },
         ParamKind::Select { options } => {
            if let Some(pick) = raw {
               if let Some(exact) = options.iter().find(|o| o.as_str() == pick) {
                  return exact.clone();
               }
            }
            options.first().cloned().unwrap_or_default()
         },
      }
   }

   /// Validates and canonicalizes live user input for this parameter. Returns
   /// `None` when `raw` is incomplete or invalid (e.g. a partial `#12` color or
   /// non-numeric text) so UI inputs do not overwrite saved config mid-edit.
   pub fn validate_input(&self, raw: &str) -> Option<String> {
      let s = raw.trim();
      if s.is_empty() {
         return None;
      }
      match &self.kind {
         ParamKind::Number { min, max, .. } => {
            let mut val = s.parse::<f64>().ok().filter(|v| v.is_finite())?;
            if let Some(lo) = *min {
               val = val.max(lo);
            }
            if let Some(hi) = *max {
               val = val.min(hi);
            }
            Some(format_number(val))
         },
         ParamKind::Color { .. } => parse_css_color(s).map(|c| c.to_hex()),
         ParamKind::Switch { .. } => {
            parse_switch_bool(s).map(|on| if on { "1" } else { "0" }.to_owned())
         },
         ParamKind::Select { options } => options.iter().find(|o| o.as_str() == s).cloned(),
      }
   }

   /// Resolves a `switch` parameter into a boolean.
   pub fn resolve_bool(&self, saved: Option<&str>) -> bool {
      match self.kind {
         ParamKind::Switch { default } => {
            saved
               .map(str::trim)
               .and_then(parse_switch_bool)
               .unwrap_or(default)
         },
         _ => false,
      }
   }

   /// Resolves a `number` parameter into a bounded `f64`.
   pub fn resolve_number(&self, saved: Option<&str>) -> f64 {
      match self.kind {
         ParamKind::Number { default, min, max } => {
            let mut v = saved
               .map(str::trim)
               .and_then(|s| s.parse::<f64>().ok())
               .filter(|n| n.is_finite())
               .unwrap_or(default);
            if let Some(lo) = min {
               v = v.max(lo);
            }
            if let Some(hi) = max {
               v = v.min(hi);
            }
            v
         },
         _ => 0.0,
      }
   }
}

pub(crate) fn is_valid_param_name(name: &str) -> bool {
   let bytes = name.as_bytes();
   if bytes.is_empty() || bytes.len() > MAX_PARAM_NAME {
      return false;
   }
   let first = bytes[0];
   if !(first.is_ascii_alphabetic() || first == b'_') {
      return false;
   }
   bytes
      .iter()
      .all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub(crate) fn parse_switch_bool(tok: &str) -> Option<bool> {
   match tok.trim().to_ascii_lowercase().as_str() {
      "on" | "true" | "1" | "yes" => Some(true),
      "off" | "false" | "0" | "no" => Some(false),
      _ => None,
   }
}

fn parse_range(tok: &str) -> Option<(f64, f64)> {
   let (lo_s, hi_s) = tok.split_once("..")?;
   if hi_s.contains("..") {
      return None;
   }
   let lo: f64 = lo_s.trim().parse().ok()?;
   let hi: f64 = hi_s.trim().parse().ok()?;
   if !lo.is_finite() || !hi.is_finite() || lo > hi {
      return None;
   }
   Some((lo, hi))
}

/// Formats a finite `f64` without noisy trailing zeroes (`1.0` -> `"1"`,
/// `0.2500` -> `"0.25"`).
pub fn format_number(val: f64) -> String {
   if !val.is_finite() {
      return "0".to_owned();
   }
   let clean = if val.abs() < 1.0e-12 { 0.0 } else { val };
   if (clean.fract()).abs() < 1.0e-9 && clean.abs() < 1.0e15 {
      return format!("{}", clean.round() as i64);
   }
   let s = format!("{clean:.6}");
   s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn take_first_token(input: &str) -> Option<(&str, &str)> {
   let s = input.trim_start();
   if s.is_empty() {
      return None;
   }
   let mut depth = 0usize;
   for (idx, ch) in s.char_indices() {
      match ch {
         '(' => depth += 1,
         ')' => depth = depth.saturating_sub(1),
         c if c.is_whitespace() && depth == 0 => {
            return Some((&s[..idx], s[idx..].trim_start()));
         },
         _ => {},
      }
   }
   Some((s, ""))
}

pub(crate) fn leading_comment_blocks(src: &str) -> Vec<&str> {
   let mut blocks = Vec::new();
   let mut rest = src.trim_start();
   while let Some(after_open) = rest.strip_prefix("/*") {
      let Some(end) = after_open.find("*/") else {
         break;
      };
      blocks.push(&after_open[..end]);
      rest = after_open[end + 2..].trim_start();
   }
   blocks
}

/// Parses a single `@param` line body (text after `@param`).
pub fn parse_param_line(rest: &str) -> Option<ParamSpec> {
   let (name, rest) = take_first_token(rest)?;
   if !is_valid_param_name(name) {
      return None;
   }
   let (kind_raw, rest) = take_first_token(rest)?;
   let kind_tok = kind_raw.to_ascii_lowercase();
   let (default_tok, rest) = take_first_token(rest)?;
   let parts = rest.split_whitespace();

   let (kind, remaining_label) = match kind_tok.as_str() {
      "number" | "num" | "float" | "int" => {
         let raw_def: f64 = default_tok.parse().ok()?;
         if !raw_def.is_finite() {
            return None;
         }
         let tail: Vec<&str> = parts.collect();
         let (min, max, label_slice) = match tail.first() {
            Some(tok) if tok.contains("..") => {
               let (lo, hi) = parse_range(tok)?;
               (Some(lo), Some(hi), &tail[1..])
            },
            _ => (None, None, &tail[..]),
         };
         let mut default = raw_def;
         if let Some(lo) = min {
            default = default.max(lo);
         }
         if let Some(hi) = max {
            default = default.min(hi);
         }
         (
            ParamKind::Number { default, min, max },
            label_slice.join(" "),
         )
      },
      "color" | "colour" => {
         let default = parse_css_color(default_tok)?;
         let label = parts.collect::<Vec<_>>().join(" ");
         (ParamKind::Color { default }, label)
      },
      "switch" | "bool" | "toggle" => {
         let default = parse_switch_bool(default_tok)?;
         let label = parts.collect::<Vec<_>>().join(" ");
         (ParamKind::Switch { default }, label)
      },
      "select" | "enum" => {
         let mut options = Vec::new();
         let mut seen = HashSet::new();
         for opt in default_tok.split('|') {
            let trimmed = opt.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
               options.push(trimmed.to_owned());
               if options.len() >= MAX_OPTIONS {
                  break;
               }
            }
         }
         if options.is_empty() {
            return None;
         }
         let label = parts.collect::<Vec<_>>().join(" ");
         (ParamKind::Select { options }, label)
      },
      _ => return None,
   };

   let label = if remaining_label.is_empty() {
      name.to_owned()
   } else {
      remaining_label
   };
   Some(ParamSpec {
      name: name.to_owned(),
      label,
      kind,
   })
}

/// Parses all `@param` declarations from leading `/* ... */` comment blocks
/// before the first non-comment rule of a `.theme.css` source string.
pub fn parse_params_header(src: &str) -> Vec<ParamSpec> {
   let mut out = Vec::new();
   let mut seen = HashSet::new();
   'outer: for block in leading_comment_blocks(src) {
      for line in block.lines() {
         let line = line.trim().trim_start_matches('*').trim();
         let Some(rest) = line.strip_prefix('@') else {
            continue;
         };
         let Some((tag, body)) = rest.split_once(char::is_whitespace) else {
            continue;
         };
         if !tag.eq_ignore_ascii_case("param") {
            continue;
         }
         if out.len() >= MAX_PARAMS {
            break 'outer;
         }
         if let Some(spec) = parse_param_line(body.trim()) {
            if seen.insert(spec.name.clone()) {
               out.push(spec);
            }
         }
      }
   }
   out
}

/// Builds the CSS variable map produced by `params` and user `overrides`.
///
/// Always provides `--param-<name> -> resolved_value` (Sunbird convention).
/// Also returns fallback `--<name> -> resolved_value` entries separately so the
/// caller only inserts them when the stylesheet did not define `--<name>`.
pub fn build_param_vars(
   params: &[ParamSpec],
   overrides: &BTreeMap<String, String>,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
   let mut prefixed = BTreeMap::new();
   let mut bare = BTreeMap::new();
   for spec in params {
      let saved = overrides.get(&spec.name).map(String::as_str);
      let resolved = spec.resolve_css_value(saved);
      prefixed.insert(format!("--param-{}", spec.name), resolved.clone());
      bare.insert(format!("--{}", spec.name), resolved);
   }
   (prefixed, bare)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn parses_all_four_sunbird_param_kinds() {
      let src = r#"
/**
 * @name Sample
 * @param speed number 1 0.25..4 Animation Speed
 * @param glow color #ff7a3c Glow Accent
 * @param trails switch on Trails
 * @param mood select calm|wild|zen Mood
 */
:root { --accent: var(--param-glow); }
"#;
      let params = parse_params_header(src);
      assert_eq!(params.len(), 4);
      assert_eq!(params[0].name, "speed");
      assert_eq!(params[0].label, "Animation Speed");
      assert_eq!(params[0].kind, ParamKind::Number {
         default: 1.0,
         min:     Some(0.25),
         max:     Some(4.0),
      });
      assert_eq!(params[1].kind, ParamKind::Color {
         default: Color::rgba(0xFF, 0x7A, 0x3C, 255),
      });
      assert_eq!(params[2].kind, ParamKind::Switch { default: true });
      assert_eq!(params[3].kind, ParamKind::Select {
         options: vec!["calm".into(), "wild".into(), "zen".into()],
      });
   }

   #[test]
   fn clamps_overrides_and_falls_back_on_invalid_values() {
      let num = parse_param_line("speed number 1 0.25..4 Speed").unwrap();
      assert_eq!(num.resolve_css_value(Some("99")), "4");
      assert_eq!(num.resolve_css_value(Some("0.01")), "0.25");
      assert_eq!(num.resolve_css_value(Some("NaN")), "1");
      assert_eq!(num.resolve_css_value(Some("2.5")), "2.5");

      let col = parse_param_line("glow color #ff7a3c Glow").unwrap();
      assert_eq!(col.resolve_css_value(Some("#112233")), "#112233");
      assert_eq!(col.resolve_css_value(Some("not-a-color")), "#ff7a3c");

      let sw = parse_param_line("trails switch on Trails").unwrap();
      assert_eq!(sw.resolve_css_value(Some("off")), "0");
      assert_eq!(sw.resolve_css_value(Some("invalid")), "1");

      let sel = parse_param_line("mood select calm|wild Mood").unwrap();
      assert_eq!(sel.resolve_css_value(Some("wild")), "wild");
      assert_eq!(sel.resolve_css_value(Some("unknown")), "calm");
   }

   #[test]
   fn enforces_max_params_and_rejects_bad_names() {
      assert!(parse_param_line("1bad number 1 Bad").is_none());
      assert!(parse_param_line("bad$name color #fff Bad").is_none());
      assert!(parse_param_line("x number 1 5..2 Inverted").is_none());
      let mut hdr = String::from("/**\n");
      for i in 0..24 {
         hdr.push_str(&format!(" * @param p{i} number {i} Param {i}\n"));
      }
      hdr.push_str(" */\n");
      assert_eq!(parse_params_header(&hdr).len(), MAX_PARAMS);
   }

   #[test]
   fn parses_functional_color_defaults_and_multiple_leading_comments() {
      let rgb = parse_param_line("tint color rgb(10, 20, 30) Panel Tint").unwrap();
      assert_eq!(rgb.label, "Panel Tint");
      assert_eq!(rgb.kind, ParamKind::Color {
         default: Color::rgba(10, 20, 30, 255),
      });

      let ok = parse_param_line("accent color oklch(0.6 0.1 240 / 0.8) Accent (Alt)").unwrap();
      assert_eq!(ok.label, "Accent (Alt)");
      assert_eq!(ok.kind, ParamKind::Color {
         default: crate::color::parse_css_color("oklch(0.6 0.1 240 / 0.8)").unwrap(),
      });

      let src = r#"
/* MIT License header before theme metadata */
/**
 * @name Licensed Theme
 * @param glow color rgba(255, 0, 128, 0.5) Glow
 */
:root { --x: #111111; }
/* @param ignored number 1 Ignored After Rule */
"#;
      let params = parse_params_header(src);
      assert_eq!(params.len(), 1);
      assert_eq!(params[0].name, "glow");
      assert_eq!(params[0].label, "Glow");
   }
}
