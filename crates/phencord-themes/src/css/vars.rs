//! Bounded `var()` resolution, header parsing, and `--phencord-bg-*` backdrop
//! extraction for `.theme.css` stylesheets.

use std::collections::{
   BTreeMap,
   HashSet,
};

use phencord_common::BackdropFit;

use super::{
   ThemeBackdropOverride,
   ThemeMeta,
};
use crate::params::{
   ParamSpec,
   leading_comment_blocks,
   parse_params_header,
};

pub(super) const MAX_VAR_DEPTH: usize = 16;
pub(super) const MAX_RESOLVED_LEN: usize = 4096;
pub(super) const MAX_VAR_STEPS: usize = 4096;
pub(super) const MAX_TOTAL_VAR_STEPS: usize = 65_536;
const MAX_UNQUOTE_ITERS: usize = 8;

pub fn parse_meta_header(src: &str) -> ThemeMeta {
   let mut meta = ThemeMeta::default();
   for block in leading_comment_blocks(src) {
      for line in block.lines() {
         let line = line.trim().trim_start_matches('*').trim();
         if let Some(rest) = line.strip_prefix('@') {
            if let Some((k, v)) = rest.split_once(char::is_whitespace) {
               let val = v.trim().to_owned();
               if val.is_empty() {
                  continue;
               }
               match k.to_ascii_lowercase().as_str() {
                  "name" => meta.name = val,
                  "description" => meta.description = Some(val),
                  "author" => meta.author = Some(val),
                  "version" => meta.version = Some(val),
                  _ => {},
               }
            }
         }
      }
   }
   meta
}

/// Parses both `@meta` fields and `@param` declarations from a `.theme.css`
/// leading header comment.
pub fn parse_theme_header(src: &str) -> (ThemeMeta, Vec<ParamSpec>) {
   (parse_meta_header(src), parse_params_header(src))
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
   if s.len() <= max_bytes {
      return s;
   }
   let mut end = max_bytes;
   while end > 0 && !s.is_char_boundary(end) {
      end -= 1;
   }
   &s[..end]
}

fn is_ident_char(b: u8) -> bool {
   b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn find_var_call(haystack: &str, from: usize) -> Option<usize> {
   let bytes = haystack.as_bytes();
   let mut quote: Option<u8> = None;
   let mut escaped = false;
   let mut i = from;
   while i < bytes.len() {
      let b = bytes[i];
      if let Some(q) = quote {
         if escaped {
            escaped = false;
         } else if b == b'\\' {
            escaped = true;
         } else if b == q {
            quote = None;
         }
         i += 1;
         continue;
      }
      if b == b'"' || b == b'\'' {
         quote = Some(b);
         i += 1;
         continue;
      }
      if bytes.len() - i >= 4
         && bytes[i..i + 4].eq_ignore_ascii_case(b"var(")
         && (i == 0 || !is_ident_char(bytes[i - 1]))
      {
         return Some(i);
      }
      i += 1;
   }
   None
}

fn find_closing_paren(rest: &str) -> Option<usize> {
   let mut depth_parens = 1i32;
   let mut quote: Option<u8> = None;
   let mut escaped = false;
   for (idx, b) in rest.bytes().enumerate() {
      if let Some(q) = quote {
         if escaped {
            escaped = false;
         } else if b == b'\\' {
            escaped = true;
         } else if b == q {
            quote = None;
         }
         continue;
      }
      match b {
         b'"' | b'\'' => quote = Some(b),
         b'(' => depth_parens += 1,
         b')' => {
            depth_parens -= 1;
            if depth_parens == 0 {
               return Some(idx);
            }
         },
         _ => {},
      }
   }
   None
}

#[allow(clippy::too_many_arguments)]
fn resolve_var_value(
   val: &str,
   vars: &BTreeMap<String, String>,
   visiting: &mut HashSet<String>,
   memo: &mut BTreeMap<String, String>,
   depth: usize,
   current_var: Option<&str>,
   steps: &mut usize,
   max_steps: usize,
) -> (String, bool) {
   if *steps >= max_steps {
      return (String::new(), true);
   }
   if depth >= MAX_VAR_DEPTH {
      return (
         truncate_utf8(val.trim(), MAX_RESOLVED_LEN).to_owned(),
         false,
      );
   }
   *steps += 1;
   let mut current = truncate_utf8(val.trim(), MAX_RESOLVED_LEN).to_owned();
   let mut search_from = 0usize;
   let mut hit_cycle = false;
   for _ in 0..32 {
      if search_from >= current.len() {
         break;
      }
      if *steps >= max_steps {
         return (String::new(), true);
      }
      let Some(start) = find_var_call(&current, search_from) else {
         break;
      };
      let rest = &current[start + 4..];
      let Some(end_rel) = find_closing_paren(rest) else {
         break;
      };
      let inner = &rest[..end_rel];
      let (var_name, fallback) = match inner.split_once(',') {
         Some((n, fb)) => (n.trim(), Some(fb.trim())),
         None => (inner.trim(), None),
      };
      let replacement = if let Some(cached) = memo.get(var_name) {
         cached.clone()
      } else if !visiting.contains(var_name) {
         if let Some(found) = vars.get(var_name) {
            visiting.insert(var_name.to_owned());
            let (resolved, sub_cycle) = resolve_var_value(
               found,
               vars,
               visiting,
               memo,
               depth + 1,
               Some(var_name),
               steps,
               max_steps,
            );
            visiting.remove(var_name);
            if *steps >= max_steps {
               return (String::new(), true);
            }
            if sub_cycle {
               hit_cycle = true;
            } else {
               memo.insert(var_name.to_owned(), resolved.clone());
            }
            resolved
         } else if let Some(fb) = fallback {
            let (resolved, fb_cycle) = resolve_var_value(
               fb,
               vars,
               visiting,
               memo,
               depth + 1,
               current_var,
               steps,
               max_steps,
            );
            if *steps >= max_steps {
               return (String::new(), true);
            }
            hit_cycle |= fb_cycle;
            resolved
         } else {
            String::new()
         }
      } else {
         // Direct self-cycles depend only on the current variable, so callers
         // can still safely memoize them; cycles to an ancestor must not be
         // memoized.
         if current_var != Some(var_name) {
            hit_cycle = true;
         }
         fallback
            .map(|fb| truncate_utf8(fb, MAX_RESOLVED_LEN).to_owned())
            .unwrap_or_default()
      };

      let span_end = start + 4 + end_rel + 1;
      let new_len = current.len() - (span_end - start) + replacement.len();
      if new_len > MAX_RESOLVED_LEN {
         let avail = MAX_RESOLVED_LEN.saturating_sub(start);
         let clipped = truncate_utf8(&replacement, avail);
         current.replace_range(start..span_end, clipped);
         let trimmed_len = truncate_utf8(&current, MAX_RESOLVED_LEN).len();
         current.truncate(trimmed_len);
         break;
      }
      current.replace_range(start..span_end, &replacement);
      search_from = start + replacement.len();
   }
   (
      truncate_utf8(current.trim(), MAX_RESOLVED_LEN).to_owned(),
      hit_cycle,
   )
}

/// Resolves `var(--name, fallback)` expressions inside a single CSS property
/// value against already-resolved `vars`.
pub(crate) fn resolve_vars_in_value(val: &str, vars: &BTreeMap<String, String>) -> String {
   if find_var_call(val, 0).is_none() {
      return truncate_utf8(val.trim(), MAX_RESOLVED_LEN).to_owned();
   }
   let mut visiting = HashSet::new();
   let mut memo = BTreeMap::new();
   let mut steps = 0usize;
   resolve_var_value(
      val,
      vars,
      &mut visiting,
      &mut memo,
      0,
      None,
      &mut steps,
      MAX_VAR_STEPS,
   )
   .0
}

pub(super) fn resolve_all_vars(merged: &BTreeMap<String, String>) -> BTreeMap<String, String> {
   let mut memo: BTreeMap<String, String> = BTreeMap::new();
   let mut resolved_vars = BTreeMap::new();
   let mut total_steps = 0usize;
   for (k, v) in merged {
      if let Some(cached) = memo.get(k) {
         resolved_vars.insert(k.clone(), cached.clone());
         continue;
      }
      if total_steps >= MAX_TOTAL_VAR_STEPS {
         resolved_vars.insert(k.clone(), String::new());
         continue;
      }
      let mut visiting = HashSet::new();
      visiting.insert(k.clone());
      let (resolved, hit_cycle) = resolve_var_value(
         v,
         merged,
         &mut visiting,
         &mut memo,
         0,
         Some(k.as_str()),
         &mut total_steps,
         MAX_TOTAL_VAR_STEPS,
      );
      if !hit_cycle {
         memo.insert(k.clone(), resolved.clone());
      }
      resolved_vars.insert(k.clone(), resolved);
   }
   resolved_vars
}

pub(super) fn unquote(s: &str) -> String {
   let mut t = s.trim();
   for _ in 0..MAX_UNQUOTE_ITERS {
      if let Some(inner) = t.strip_prefix("url(").and_then(|x| x.strip_suffix(')')) {
         t = inner.trim();
      } else if let Some(inner) = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
         t = inner.trim();
      } else if let Some(inner) = t.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
         t = inner.trim();
      } else {
         break;
      }
   }
   t.trim_matches('"').trim_matches('\'').trim().to_owned()
}

pub(super) fn parse_backdrop_overrides(
   resolved_vars: &BTreeMap<String, String>,
) -> ThemeBackdropOverride {
   let mut backdrop = ThemeBackdropOverride::default();
   if let Some(img) = resolved_vars.get("--phencord-bg-image") {
      let u = unquote(img);
      if !u.is_empty() {
         backdrop.image = Some(u);
      }
   }
   if let Some(op) = resolved_vars.get("--phencord-bg-opacity") {
      backdrop.opacity = op
         .parse::<f32>()
         .ok()
         .filter(|v| v.is_finite())
         .map(|v| v.clamp(0.0, 1.0));
   }
   if let Some(dim) = resolved_vars.get("--phencord-bg-dim") {
      backdrop.dim = dim
         .parse::<f32>()
         .ok()
         .filter(|v| v.is_finite())
         .map(|v| v.clamp(0.0, 1.0));
   }
   if let Some(blur) = resolved_vars.get("--phencord-bg-blur") {
      backdrop.blur = blur
         .trim_end_matches("px")
         .trim()
         .parse::<f32>()
         .ok()
         .filter(|v| v.is_finite())
         .map(|v| v.clamp(0.0, 64.0));
   }
   if let Some(fit) = resolved_vars.get("--phencord-bg-fit") {
      backdrop.fit = match unquote(fit).to_ascii_lowercase().as_str() {
         "contain" => Some(BackdropFit::Contain),
         "stretch" => Some(BackdropFit::Stretch),
         "cover" => Some(BackdropFit::Cover),
         _ => None,
      };
   }
   if let Some(snow) = resolved_vars.get("--phencord-bg-snow") {
      backdrop.snow = match unquote(snow).as_str() {
         "1" => Some(true),
         "0" => Some(false),
         _ => None,
      };
   }
   backdrop
}
