//! Pure-safe Discord markdown preview renderer with bounded inputs/outputs and
//! UTC timestamps.

#![forbid(unsafe_code)]

use serde::Serialize;

pub const MAX_PREVIEW_INPUT_BYTES: usize = 4_000;
pub const MAX_PREVIEW_OUTPUT_BYTES: usize = 4_000;

/// Rendered preview text plus lightweight formatting diagnostics for UI panels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderedPreview {
   pub preview:        String,
   pub raw_length:     usize,
   pub char_count:     usize,
   pub word_count:     usize,
   pub line_count:     usize,
   pub has_formatting: bool,
   pub code_blocks:    usize,
   pub spoilers:       usize,
   pub mentions:       usize,
   pub timestamps:     usize,
   pub truncated:      bool,
}

/// Truncates `s` to at most `max_bytes` strictly on a UTF-8 char boundary.
pub fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
   if s.len() <= max_bytes {
      return s;
   }
   let mut end = max_bytes;
   while end > 0 && !s.is_char_boundary(end) {
      end -= 1;
   }
   &s[..end]
}

fn push_bounded(out: &mut String, text: &str, max_bytes: usize, truncated: &mut bool) {
   if text.is_empty() {
      return;
   }
   if out.len() >= max_bytes {
      *truncated = true;
      return;
   }
   let avail = max_bytes - out.len();
   if text.len() <= avail {
      out.push_str(text);
   } else {
      out.push_str(truncate_utf8(text, avail));
      *truncated = true;
   }
}

fn is_digits(s: &str) -> bool {
   !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_word_byte(b: u8) -> bool {
   b.is_ascii_alphanumeric() || b == b'_'
}

/// Converts Unix days since 1970-01-01 to `(year, month, day)` using Howard
/// Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
   let z = z + 719_468;
   let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
   let doe = (z - era * 146_097) as u64;
   let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
   let y = (yoe as i64) + era * 400;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let d = doy - (153 * mp + 2) / 5 + 1;
   let m = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = if m <= 2 { y + 1 } else { y };
   (year, m as u32, d as u32)
}

fn format_discord_timestamp(secs: i64, style: Option<&str>) -> String {
   let days = secs.div_euclid(86_400);
   let sod = secs.rem_euclid(86_400);
   let (year, month, day) = civil_from_days(days);
   let hour = sod / 3_600;
   let min = (sod % 3_600) / 60;
   let sec = sod % 60;
   match style {
      Some("t") => format!("{hour:02}:{min:02} UTC"),
      Some("T") => format!("{hour:02}:{min:02}:{sec:02} UTC"),
      Some("d") => format!("{year:04}-{month:02}-{day:02}"),
      Some("D") => format!("{year:04}-{month:02}-{day:02} (long date)"),
      Some("F") => format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02} UTC (full)"),
      Some("R") => format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02} UTC (relative)"),
      _ => format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02} UTC"),
   }
}

#[derive(Default)]
struct RenderStats {
   has_formatting: bool,
   code_blocks:    usize,
   spoilers:       usize,
   mentions:       usize,
   timestamps:     usize,
   truncated:      bool,
}

fn parse_angle_token(rest: &str, stats: &mut RenderStats) -> Option<(usize, String)> {
   let close = rest.find('>')?;
   let inner = &rest[1..close];
   let consumed = close + 1;

   if let Some(id) = inner
      .strip_prefix("@!")
      .or_else(|| inner.strip_prefix('@'))
      .filter(|s| is_digits(s) && s.len() <= 22)
   {
      stats.mentions += 1;
      stats.has_formatting = true;
      return Some((consumed, format!("@{id}")));
   }
   if let Some(id) = inner
      .strip_prefix("@&")
      .filter(|s| is_digits(s) && s.len() <= 22)
   {
      stats.mentions += 1;
      stats.has_formatting = true;
      return Some((consumed, format!("@role-{id}")));
   }
   if let Some(id) = inner
      .strip_prefix('#')
      .filter(|s| is_digits(s) && s.len() <= 22)
   {
      stats.mentions += 1;
      stats.has_formatting = true;
      return Some((consumed, format!("#{id}")));
   }
   if let Some(ts_body) = inner.strip_prefix("t:") {
      let (secs_str, style) = match ts_body.split_once(':') {
         Some((s, st)) if matches!(st, "t" | "T" | "d" | "D" | "f" | "F" | "R") => (s, Some(st)),
         Some(_) => return None,
         None => (ts_body, None),
      };
      let secs = secs_str.parse::<i64>().ok()?;
      if !(-62_135_596_800..=253_402_300_799).contains(&secs) {
         return None;
      }
      stats.timestamps += 1;
      stats.has_formatting = true;
      return Some((consumed, format_discord_timestamp(secs, style)));
   }
   if let Some(emoji_body) = inner.strip_prefix("a:").or_else(|| inner.strip_prefix(':')) {
      let (name, id) = emoji_body.split_once(':')?;
      if !name.is_empty()
         && name.len() <= 32
         && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
         && is_digits(id)
         && id.len() <= 22
      {
         stats.has_formatting = true;
         return Some((consumed, format!(":{name}:")));
      }
   }
   None
}

fn parse_masked_link(rest: &str, stats: &mut RenderStats) -> Option<(usize, String)> {
   let mid = rest.find("](")?;
   let label = &rest[1..mid];
   let after_mid = &rest[mid + 2..];
   let close = after_mid.find(')')?;
   let url = after_mid[..close].trim();
   if label.is_empty() || label.contains('\n') || url.is_empty() || url.contains('\n') {
      return None;
   }
   if !(url.starts_with("https://") || url.starts_with("http://")) {
      return None;
   }
   stats.has_formatting = true;
   let mut rendered_label = String::new();
   render_inline(label, &mut rendered_label, stats, 2);
   Some((mid + 2 + close + 1, format!("{rendered_label} ({url})")))
}

struct DelimSpec<'a> {
   delim:       &'a str,
   prefix:      &'a str,
   suffix:      &'a str,
   parse_inner: bool,
}

fn render_delimited(
   rest: &str,
   spec: DelimSpec<'_>,
   out: &mut String,
   stats: &mut RenderStats,
   depth: u8,
) -> Option<usize> {
   let inner_start = spec.delim.len();
   let tail = rest.get(inner_start..)?;
   let end_rel = tail.find(spec.delim)?;
   if end_rel == 0 {
      return None;
   }
   let inner = &tail[..end_rel];
   if spec.delim == "_" {
      let prev_ok = inner
         .as_bytes()
         .first()
         .is_some_and(|b| !b.is_ascii_whitespace());
      let after = tail.as_bytes().get(end_rel + spec.delim.len()).copied();
      if !prev_ok || after.is_some_and(is_word_byte) {
         return None;
      }
   }
   stats.has_formatting = true;
   push_bounded(
      out,
      spec.prefix,
      MAX_PREVIEW_OUTPUT_BYTES,
      &mut stats.truncated,
   );
   if spec.parse_inner && depth > 0 {
      render_inline(inner, out, stats, depth - 1);
   } else {
      push_bounded(out, inner, MAX_PREVIEW_OUTPUT_BYTES, &mut stats.truncated);
   }
   push_bounded(
      out,
      spec.suffix,
      MAX_PREVIEW_OUTPUT_BYTES,
      &mut stats.truncated,
   );
   Some(inner_start + end_rel + spec.delim.len())
}

fn render_inline(line: &str, out: &mut String, stats: &mut RenderStats, depth: u8) {
   let mut idx = 0usize;
   while idx < line.len() {
      if out.len() >= MAX_PREVIEW_OUTPUT_BYTES {
         stats.truncated = true;
         break;
      }
      let Some(rest) = line.get(idx..) else {
         break;
      };
      if rest.starts_with('`') {
         let spec = DelimSpec {
            delim:       "`",
            prefix:      "«",
            suffix:      "»",
            parse_inner: false,
         };
         if let Some(used) = render_delimited(rest, spec, out, stats, 0) {
            idx += used;
            continue;
         }
      } else if rest.starts_with("||") {
         let spec = DelimSpec {
            delim:       "||",
            prefix:      "[spoiler: ",
            suffix:      "]",
            parse_inner: true,
         };
         if let Some(used) = render_delimited(rest, spec, out, stats, depth) {
            stats.spoilers += 1;
            idx += used;
            continue;
         }
      } else if rest.starts_with("***") {
         let spec = DelimSpec {
            delim:       "***",
            prefix:      "",
            suffix:      "",
            parse_inner: true,
         };
         if let Some(used) = render_delimited(rest, spec, out, stats, depth) {
            idx += used;
            continue;
         }
      } else if rest.starts_with("**") {
         let spec = DelimSpec {
            delim:       "**",
            prefix:      "",
            suffix:      "",
            parse_inner: true,
         };
         if let Some(used) = render_delimited(rest, spec, out, stats, depth) {
            idx += used;
            continue;
         }
      } else if rest.starts_with("__") {
         let spec = DelimSpec {
            delim:       "__",
            prefix:      "",
            suffix:      "",
            parse_inner: true,
         };
         if let Some(used) = render_delimited(rest, spec, out, stats, depth) {
            idx += used;
            continue;
         }
      } else if rest.starts_with("~~") {
         let spec = DelimSpec {
            delim:       "~~",
            prefix:      "~",
            suffix:      "~",
            parse_inner: true,
         };
         if let Some(used) = render_delimited(rest, spec, out, stats, depth) {
            idx += used;
            continue;
         }
      } else if rest.starts_with('*') {
         let spec = DelimSpec {
            delim:       "*",
            prefix:      "",
            suffix:      "",
            parse_inner: true,
         };
         if let Some(used) = render_delimited(rest, spec, out, stats, depth) {
            idx += used;
            continue;
         }
      } else if rest.starts_with('_') {
         let prev_is_word = idx > 0
            && line
               .as_bytes()
               .get(idx - 1)
               .copied()
               .is_some_and(is_word_byte);
         if !prev_is_word {
            let spec = DelimSpec {
               delim:       "_",
               prefix:      "",
               suffix:      "",
               parse_inner: true,
            };
            if let Some(used) = render_delimited(rest, spec, out, stats, depth) {
               idx += used;
               continue;
            }
         }
      } else if rest.starts_with('<') {
         if let Some((used, rendered)) = parse_angle_token(rest, stats) {
            push_bounded(
               out,
               &rendered,
               MAX_PREVIEW_OUTPUT_BYTES,
               &mut stats.truncated,
            );
            idx += used;
            continue;
         }
      } else if rest.starts_with('[') {
         if let Some((used, rendered)) = parse_masked_link(rest, stats) {
            push_bounded(
               out,
               &rendered,
               MAX_PREVIEW_OUTPUT_BYTES,
               &mut stats.truncated,
            );
            idx += used;
            continue;
         }
      }

      let Some(ch) = rest.chars().next() else {
         break;
      };
      if out.len() + ch.len_utf8() > MAX_PREVIEW_OUTPUT_BYTES {
         stats.truncated = true;
         break;
      }
      out.push(ch);
      idx += ch.len_utf8();
   }
}

/// Renders a Discord composer draft into a clean plain-text formatting preview.
pub fn render_message_preview(raw: &str) -> Option<RenderedPreview> {
   if raw.trim().is_empty() {
      return None;
   }
   let mut stats = RenderStats::default();
   let bounded_raw = truncate_utf8(raw, MAX_PREVIEW_INPUT_BYTES);
   if bounded_raw.len() < raw.len() {
      stats.truncated = true;
   }

   let mut out = String::with_capacity(bounded_raw.len().min(MAX_PREVIEW_OUTPUT_BYTES));
   let mut in_code_fence = false;
   let mut first_line = true;

   for line in bounded_raw.lines() {
      if !first_line {
         push_bounded(
            &mut out,
            "\n",
            MAX_PREVIEW_OUTPUT_BYTES,
            &mut stats.truncated,
         );
      }
      first_line = false;

      let trimmed_start = line.trim_start();
      if let Some(after_fence) = trimmed_start.strip_prefix("```") {
         if !in_code_fence {
            in_code_fence = true;
            stats.code_blocks += 1;
            stats.has_formatting = true;
            let lang = after_fence.trim();
            let header = if lang.is_empty() {
               "[code]".to_owned()
            } else {
               format!("[code: {}]", truncate_utf8(lang, 24))
            };
            push_bounded(
               &mut out,
               &header,
               MAX_PREVIEW_OUTPUT_BYTES,
               &mut stats.truncated,
            );
         } else {
            in_code_fence = false;
            push_bounded(
               &mut out,
               "[/code]",
               MAX_PREVIEW_OUTPUT_BYTES,
               &mut stats.truncated,
            );
         }
         continue;
      }

      if in_code_fence {
         push_bounded(
            &mut out,
            "  ",
            MAX_PREVIEW_OUTPUT_BYTES,
            &mut stats.truncated,
         );
         push_bounded(
            &mut out,
            line,
            MAX_PREVIEW_OUTPUT_BYTES,
            &mut stats.truncated,
         );
         continue;
      }

      if let Some(heading) = line
         .strip_prefix("### ")
         .or_else(|| line.strip_prefix("## "))
         .or_else(|| line.strip_prefix("# "))
      {
         stats.has_formatting = true;
         push_bounded(
            &mut out,
            "▸ ",
            MAX_PREVIEW_OUTPUT_BYTES,
            &mut stats.truncated,
         );
         render_inline(heading, &mut out, &mut stats, 3);
      } else if let Some(quote) = line.strip_prefix("> ") {
         stats.has_formatting = true;
         push_bounded(
            &mut out,
            "│ ",
            MAX_PREVIEW_OUTPUT_BYTES,
            &mut stats.truncated,
         );
         render_inline(quote, &mut out, &mut stats, 3);
      } else {
         render_inline(line, &mut out, &mut stats, 3);
      }
   }

   Some(RenderedPreview {
      preview:        out,
      raw_length:     raw.len(),
      char_count:     raw.chars().count(),
      word_count:     raw.split_whitespace().count(),
      line_count:     raw.lines().count().max(1),
      has_formatting: stats.has_formatting,
      code_blocks:    stats.code_blocks,
      spoilers:       stats.spoilers,
      mentions:       stats.mentions,
      timestamps:     stats.timestamps,
      truncated:      stats.truncated,
   })
}
