//! Primitive value parsers for element-rule CSS properties (lengths, edges,
//! corner radii, solid borders, layout keywords, quoted strings, fonts).

use super::{
   AlignVal,
   CornerRadii,
   EdgeLengths,
   ElementStyle,
   JustifyVal,
   LengthVal,
   MAX_CONTENT_BYTES,
   OverflowVal,
};
use crate::color::{
   Color,
   parse_css_color,
};

pub(super) fn strip_quoted_text(val: &str) -> String {
   let mut out = String::with_capacity(val.len());
   let mut chars = val.chars();
   let mut active_quote: Option<char> = None;
   while let Some(c) = chars.next() {
      match active_quote {
         Some(q) => {
            if c == '\\' {
               let _ = chars.next();
            } else if c == q {
               active_quote = None;
               out.push(' ');
            }
         },
         None => {
            if c == '"' || c == '\'' {
               active_quote = Some(c);
            } else {
               out.push(c);
            }
         },
      }
   }
   out
}

pub(super) fn has_important(val: &str) -> bool {
   let lower = val.to_ascii_lowercase();
   if let Some(pos) = lower.rfind('!') {
      let after = lower[pos + 1..].trim();
      if after == "important" {
         return true;
      }
   }
   false
}

pub(super) fn parse_length(
   tok: &str,
   allow_pct: bool,
   allow_negative: bool,
) -> Result<LengthVal, String> {
   let t = tok.trim();
   if t == "0" || t == "+0" || t == "-0" {
      return Ok(LengthVal::DevicePx(0.0));
   }
   let lower = t.to_ascii_lowercase();
   let (val, is_pct, kind) = if let Some(num) = lower.strip_suffix("dpx") {
      (num.trim(), false, 0u8)
   } else if let Some(num) = lower.strip_suffix("px") {
      (num.trim(), false, 1u8)
   } else if let Some(num) = lower.strip_suffix("rem") {
      (num.trim(), false, 2u8)
   } else if let Some(num) = lower.strip_suffix('%') {
      if !allow_pct {
         return Err(format!("percentage length '{tok}' is not allowed here"));
      }
      (num.trim(), true, 3u8)
   } else {
      return Err(format!("length '{tok}' requires a unit (px, dpx, or %)"));
   };
   let n: f32 = val
      .parse()
      .map_err(|_| format!("invalid length number '{tok}'"))?;
   if !n.is_finite() {
      return Err(format!("non-finite length '{tok}'"));
   }
   if !allow_negative && n < 0.0 {
      return Err(format!("negative length '{tok}' is not allowed here"));
   }
   if is_pct {
      return Ok(LengthVal::Fraction(n / 100.0));
   }
   Ok(match kind {
      0 => LengthVal::DevicePx(n),
      1 => LengthVal::Rem(n / 16.0),
      _ => LengthVal::Rem(n),
   })
}

pub(super) fn parse_two_lengths(
   val: &str,
   allow_pct: bool,
   allow_negative: bool,
) -> Result<(LengthVal, LengthVal), String> {
   let parts: Vec<&str> = val.split_whitespace().collect();
   match parts[..] {
      [a] => {
         let x = parse_length(a, allow_pct, allow_negative)?;
         Ok((x, x))
      },
      [a, b] => {
         Ok((
            parse_length(a, allow_pct, allow_negative)?,
            parse_length(b, allow_pct, allow_negative)?,
         ))
      },
      _ => Err(format!("expected 1 or 2 lengths, got '{val}'")),
   }
}

pub(super) fn apply_edges_shorthand(
   val: &str,
   allow_pct: bool,
   allow_negative: bool,
   out: &mut EdgeLengths,
) -> Result<(), String> {
   let parts: Vec<&str> = val.split_whitespace().collect();
   let parsed: Result<Vec<LengthVal>, String> = parts
      .iter()
      .map(|p| parse_length(p, allow_pct, allow_negative))
      .collect();
   let vals = parsed?;
   match vals[..] {
      [a] => {
         out.top = Some(a);
         out.right = Some(a);
         out.bottom = Some(a);
         out.left = Some(a);
      },
      [tb, rl] => {
         out.top = Some(tb);
         out.bottom = Some(tb);
         out.right = Some(rl);
         out.left = Some(rl);
      },
      [t, rl, b] => {
         out.top = Some(t);
         out.right = Some(rl);
         out.left = Some(rl);
         out.bottom = Some(b);
      },
      [t, r, b, l] => {
         out.top = Some(t);
         out.right = Some(r);
         out.bottom = Some(b);
         out.left = Some(l);
      },
      _ => return Err(format!("expected 1 to 4 lengths, got '{val}'")),
   }
   Ok(())
}

pub(super) fn apply_radii_shorthand(val: &str, out: &mut CornerRadii) -> Result<(), String> {
   let parts: Vec<&str> = val.split_whitespace().collect();
   let parsed: Result<Vec<LengthVal>, String> = parts
      .iter()
      .map(|p| parse_length(p, false, false))
      .collect();
   let vals = parsed?;
   match vals[..] {
      [a] => {
         out.top_left = Some(a);
         out.top_right = Some(a);
         out.bottom_right = Some(a);
         out.bottom_left = Some(a);
      },
      [tl_br, tr_bl] => {
         out.top_left = Some(tl_br);
         out.bottom_right = Some(tl_br);
         out.top_right = Some(tr_bl);
         out.bottom_left = Some(tr_bl);
      },
      [tl, tr_bl, br] => {
         out.top_left = Some(tl);
         out.top_right = Some(tr_bl);
         out.bottom_left = Some(tr_bl);
         out.bottom_right = Some(br);
      },
      [tl, tr, br, bl] => {
         out.top_left = Some(tl);
         out.top_right = Some(tr);
         out.bottom_right = Some(br);
         out.bottom_left = Some(bl);
      },
      _ => return Err(format!("border-radius expects 1 to 4 lengths, got '{val}'")),
   }
   Ok(())
}

pub(super) fn apply_border_shorthand(val: &str, style: &mut ElementStyle) -> Result<(), String> {
   if val.eq_ignore_ascii_case("none") || val == "0" {
      let z = LengthVal::DevicePx(0.0);
      style.border_widths = EdgeLengths {
         top:    Some(z),
         right:  Some(z),
         bottom: Some(z),
         left:   Some(z),
      };
      style.border_color = Some(Color::rgba(0, 0, 0, 0));
      return Ok(());
   }
   let tokens = split_value_tokens(val);
   if tokens.len() != 3 {
      return Err(format!(
         "border expects '<width> solid <color>', got '{val}'"
      ));
   }
   let mut width = None;
   let mut saw_solid = false;
   let mut color = None;
   for tok in tokens {
      if tok.eq_ignore_ascii_case("solid") && !saw_solid {
         saw_solid = true;
      } else if width.is_none() && parse_length(&tok, false, false).is_ok() {
         width = Some(parse_length(&tok, false, false)?);
      } else if color.is_none() && parse_css_color(&tok).is_some() {
         color = parse_css_color(&tok);
      } else {
         return Err(format!(
            "invalid border token '{tok}' (only solid borders supported)"
         ));
      }
   }
   let (Some(w), true, Some(c)) = (width, saw_solid, color) else {
      return Err(format!(
         "border expects '<width> solid <color>', got '{val}'"
      ));
   };
   style.border_widths = EdgeLengths {
      top:    Some(w),
      right:  Some(w),
      bottom: Some(w),
      left:   Some(w),
   };
   style.border_color = Some(c);
   Ok(())
}

/// Splits whitespace-separated tokens while keeping functional calls like
/// `rgb(83, 96, 121)` together as one token.
fn split_value_tokens(val: &str) -> Vec<String> {
   let mut out = Vec::new();
   let mut cur = String::new();
   let mut depth = 0usize;
   for ch in val.chars() {
      match ch {
         '(' => {
            depth += 1;
            cur.push(ch);
         },
         ')' => {
            depth = depth.saturating_sub(1);
            cur.push(ch);
         },
         c if c.is_whitespace() && depth == 0 => {
            if !cur.is_empty() {
               out.push(std::mem::take(&mut cur));
            }
         },
         _ => cur.push(ch),
      }
   }
   if !cur.is_empty() {
      out.push(cur);
   }
   out
}

pub(super) fn parse_align(val: &str, prop: &str) -> Result<AlignVal, String> {
   match val.to_ascii_lowercase().as_str() {
      "start" => Ok(AlignVal::Start),
      "end" => Ok(AlignVal::End),
      "flex-start" => Ok(AlignVal::FlexStart),
      "flex-end" => Ok(AlignVal::FlexEnd),
      "center" => Ok(AlignVal::Center),
      "baseline" => Ok(AlignVal::Baseline),
      "stretch" => Ok(AlignVal::Stretch),
      _ => Err(format!("invalid {prop} '{val}'")),
   }
}

pub(super) fn parse_justify(val: &str) -> Result<JustifyVal, String> {
   match val.to_ascii_lowercase().as_str() {
      "start" => Ok(JustifyVal::Start),
      "end" => Ok(JustifyVal::End),
      "flex-start" => Ok(JustifyVal::FlexStart),
      "flex-end" => Ok(JustifyVal::FlexEnd),
      "center" => Ok(JustifyVal::Center),
      "stretch" => Ok(JustifyVal::Stretch),
      "space-between" => Ok(JustifyVal::SpaceBetween),
      "space-evenly" => Ok(JustifyVal::SpaceEvenly),
      "space-around" => Ok(JustifyVal::SpaceAround),
      _ => Err(format!("invalid justify-content '{val}'")),
   }
}

pub(super) fn parse_overflow(val: &str) -> Result<OverflowVal, String> {
   match val.to_ascii_lowercase().as_str() {
      "visible" => Ok(OverflowVal::Visible),
      "clip" => Ok(OverflowVal::Clip),
      "hidden" => Ok(OverflowVal::Hidden),
      _ => {
         Err(format!(
            "overflow must be visible, clip, or hidden; got '{val}'"
         ))
      },
   }
}

pub(super) fn parse_bounded_f32(val: &str, lo: f32, hi: f32, prop: &str) -> Result<f32, String> {
   if val.ends_with('%') {
      return Err(format!(
         "{prop} expects a plain number in {lo}..={hi}, not '%'"
      ));
   }
   let n: f32 = val
      .parse()
      .map_err(|_| format!("invalid number '{val}' for {prop}"))?;
   if !n.is_finite() || n < lo || n > hi {
      return Err(format!("{prop} must be between {lo} and {hi}, got '{val}'"));
   }
   Ok(n)
}

pub(super) fn parse_content_string(val: &str) -> Result<String, String> {
   let bytes = val.as_bytes();
   if bytes.len() < 2 {
      return Err(format!("content must be a quoted string, got '{val}'"));
   }
   let quote = bytes[0];
   if (quote != b'"' && quote != b'\'') || bytes[bytes.len() - 1] != quote {
      return Err(format!("content must be a quoted string, got '{val}'"));
   }
   let inner = &val[1..val.len() - 1];
   let mut out = String::with_capacity(inner.len());
   let mut chars = inner.chars().peekable();
   while let Some(c) = chars.next() {
      if c == '\\' {
         match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(first) if first.is_ascii_hexdigit() => {
               let mut code = first.to_digit(16).unwrap_or(0);
               for _ in 0..5 {
                  if let Some(&next) = chars.peek() {
                     if let Some(d) = next.to_digit(16) {
                        code = (code << 4) | d;
                        chars.next();
                        continue;
                     }
                  }
                  break;
               }
               if let Some(&ws) = chars.peek() {
                  if matches!(ws, ' ' | '\t' | '\n' | '\r' | '\x0C') {
                     chars.next();
                     if ws == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                     }
                  }
               }
               let ch = if code == 0 || (0xD800..=0xDFFF).contains(&code) {
                  '\u{FFFD}'
               } else {
                  char::from_u32(code).unwrap_or('\u{FFFD}')
               };
               out.push(ch);
            },
            Some(esc) => out.push(esc),
            None => return Err("dangling escape in content string".to_owned()),
         }
      } else if c == quote as char {
         return Err(format!("unescaped quote inside content string '{val}'"));
      } else {
         out.push(c);
      }
   }
   if out.len() > MAX_CONTENT_BYTES {
      return Err(format!(
         "content exceeds {MAX_CONTENT_BYTES} byte limit ({} bytes)",
         out.len()
      ));
   }
   Ok(out)
}

pub(super) fn parse_font_family(val: &str) -> Result<String, String> {
   let mut quote: Option<char> = None;
   let mut escaped = false;
   let mut start = 0usize;
   for (idx, ch) in val.char_indices() {
      if escaped {
         escaped = false;
         continue;
      }
      match quote {
         Some(q) => {
            if ch == '\\' {
               escaped = true;
            } else if ch == q {
               quote = None;
            }
         },
         None => {
            if ch == '"' || ch == '\'' {
               quote = Some(ch);
            } else if ch == ',' {
               if let Some(name) = unquote_font_family(&val[start..idx]) {
                  return Ok(name);
               }
               start = idx + 1;
            }
         },
      }
   }
   unquote_font_family(&val[start..]).ok_or_else(|| "empty font-family".to_owned())
}

fn unquote_font_family(raw: &str) -> Option<String> {
   let trimmed = raw.trim();
   let unquoted = trimmed
      .strip_prefix('"')
      .and_then(|s| s.strip_suffix('"'))
      .or_else(|| {
         trimmed
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
      })
      .unwrap_or(trimmed)
      .trim();
   (!unquoted.is_empty()).then(|| unquoted.to_owned())
}

pub(super) fn parse_font_weight(val: &str) -> Result<f32, String> {
   match val.to_ascii_lowercase().as_str() {
      "normal" => Ok(400.0),
      "bold" => Ok(700.0),
      _ => parse_bounded_f32(val, 100.0, 900.0, "font-weight"),
   }
}
