//! Load-time path containment and header validation for `content: url(...)`
//! images on `::before` and `::after` pseudo-elements.
//!
//! Runs strictly once when a theme loads or hot-reloads; layout reads only the
//! cached absolute path and never touches disk.

#![forbid(unsafe_code)]

use std::{
   collections::HashMap,
   path::Path,
};

use phencord_backdrop::picture::{
   MAX_DECORATION_DIMENSION,
   MAX_DECORATION_FILE_BYTES,
   check_picture_header,
};
use phencord_common::PhencordPaths;

use super::{
   ElementRules,
   RuleTarget,
};

const ALLOWED_EXTENSIONS: &[&str] = &["png", "webp", "jpg", "jpeg"];

fn has_allowed_extension(path: &Path) -> bool {
   path
      .extension()
      .and_then(|e| e.to_str())
      .is_some_and(|ext| {
         ALLOWED_EXTENSIONS
            .iter()
            .any(|allowed| ext.eq_ignore_ascii_case(allowed))
      })
}

/// Validates the raw relative path from `content: url(...)` before touching
/// the filesystem.
pub fn validate_pseudo_image_rel(raw: &str) -> Result<(), String> {
   let trimmed = raw.trim();
   if trimmed.is_empty() {
      return Err("empty image path".to_owned());
   }
   if trimmed.contains('\0') {
      return Err("image path contains NUL byte".to_owned());
   }
   let lower = trimmed.to_ascii_lowercase();
   if lower.starts_with("http") {
      return Err("remote http(s) image paths are not allowed".to_owned());
   }
   if lower.starts_with("file:") {
      return Err("file: URI image paths are not allowed".to_owned());
   }
   if trimmed.starts_with("\\\\") || trimmed.starts_with('\\') || trimmed.starts_with('/') {
      return Err("absolute or UNC image paths are not allowed".to_owned());
   }
   let bytes = trimmed.as_bytes();
   if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
      return Err("drive-qualified image paths are not allowed".to_owned());
   }
   if !has_allowed_extension(Path::new(trimmed)) {
      return Err("image extension must be png, webp, jpg, or jpeg".to_owned());
   }
   Ok(())
}

/// Resolves and validates one `content: url(...)` path relative to Phencord's
/// root folder: checks prefix/extension rules, containment inside `paths.root`,
/// regular file <= 16 MiB, and valid PNG/JPEG/WebP header <= 8192 px per side.
pub fn resolve_pseudo_image_path(paths: &PhencordPaths, raw: &str) -> Result<String, String> {
   let raw = raw.trim();
   validate_pseudo_image_rel(raw)?;
   let resolved = paths
      .resolve_contained(raw)
      .ok_or_else(|| "image path escapes Phencord folder".to_owned())?;
   if !has_allowed_extension(&resolved) {
      return Err("resolved image extension must be png, webp, jpg, or jpeg".to_owned());
   }
   let abs = resolved
      .to_str()
      .ok_or_else(|| "resolved image path is not valid UTF-8".to_owned())?
      .to_owned();
   check_picture_header(
      &resolved,
      MAX_DECORATION_FILE_BYTES,
      MAX_DECORATION_DIMENSION,
   )
   .map_err(|e| format!("{e:#}"))?;
   Ok(abs)
}

/// Resolves all `content: url(...)` rules in `rules`, sharing `cache` across
/// rules and modes so each unique image is checked once and each failing file
/// logs at most one warning line.
pub(crate) fn resolve_rules_images(
   rules: &mut ElementRules,
   paths: &PhencordPaths,
   cache: &mut HashMap<String, Option<String>>,
) {
   resolve_rules_images_with(rules, paths, cache, &mut |raw, why| {
      log::warn!("theme image '{raw}': {why}");
   });
}

pub(crate) fn resolve_rules_images_with(
   rules: &mut ElementRules,
   paths: &PhencordPaths,
   cache: &mut HashMap<String, Option<String>>,
   on_error: &mut dyn FnMut(&str, &str),
) {
   let mut resolve_one = |raw: &str| -> Option<String> {
      if let Some(cached) = cache.get(raw) {
         return cached.clone();
      }
      let val = match resolve_pseudo_image_path(paths, raw) {
         Ok(abs) => Some(abs),
         Err(why) => {
            on_error(raw, &why);
            None
         },
      };
      cache.insert(raw.to_owned(), val.clone());
      val
   };

   for rule in &mut rules.rules {
      if let Some(ref raw) = rule.style.content_image {
         rule.style.content_image_path = resolve_one(raw);
      }
      if !rule.style.content_picks.is_empty() {
         rule.style.content_pick_paths = rule
            .style
            .content_picks
            .iter()
            .filter_map(|raw| resolve_one(raw))
            .collect();
      }
   }

   rules.has_before_content = rules
      .rules
      .iter()
      .any(|r| r.selector.target == RuleTarget::Before && r.style.has_renderable_content());
   rules.has_after_content = rules
      .rules
      .iter()
      .any(|r| r.selector.target == RuleTarget::After && r.style.has_renderable_content());
}
