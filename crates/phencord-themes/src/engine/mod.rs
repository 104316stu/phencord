mod semantic;
#[cfg(test)] mod tests;

use std::{
   collections::{
      BTreeMap,
      HashMap,
   },
   fs::{
      self,
      File,
   },
   io::Read as _,
   path::Path,
   sync::{
      Arc,
      OnceLock,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicU8,
         AtomicUsize,
         Ordering,
      },
   },
};

use anyhow::Result;
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
pub use semantic::BACKDROP_MARKS;
use semantic::SemanticGetMutFn;
use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   color::Color,
   css::{
      ParsedTheme,
      ThemeBackdropOverride,
      ThemeMode,
      ThemeSheet,
      parse_theme_css,
      parse_theme_sheet,
   },
   elements::{
      ElementProblem,
      ElementRules,
   },
   fonts::FontFaceRule,
};

/// Maximum `.theme.css` / `quickcss.css` file size (2 MiB).
const MAX_CSS_BYTES: u64 = 2 * 1024 * 1024;
const MODE_DARK: u8 = 0;
const MODE_LIGHT: u8 = 1;

fn read_css_bounded(path: &Path) -> Result<String> {
   let pre_meta = fs::metadata(path)?;
   if !pre_meta.is_file() {
      anyhow::bail!("CSS path is not a regular file: {}", path.display());
   }
   let file = File::open(path)?;
   let meta = file.metadata()?;
   if !meta.is_file() {
      anyhow::bail!("CSS path is not a regular file: {}", path.display());
   }
   if meta.len() > MAX_CSS_BYTES {
      anyhow::bail!(
         "CSS file {} exceeds 2 MiB limit ({} bytes)",
         path.display(),
         meta.len()
      );
   }
   let mut buf = Vec::with_capacity((meta.len() as usize).min(256 * 1024));
   file.take(MAX_CSS_BYTES + 1).read_to_end(&mut buf)?;
   if buf.len() as u64 > MAX_CSS_BYTES {
      anyhow::bail!("CSS file {} exceeds 2 MiB limit", path.display());
   }
   String::from_utf8(buf)
      .map_err(|e| anyhow::anyhow!("CSS file {} is not valid UTF-8: {e}", path.display()))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ThemeStateSnapshot {
   pub active_theme:     Option<String>,
   pub theme_name:       Option<String>,
   pub token_count:      usize,
   pub rule_count:       usize,
   pub active_mode:      ThemeMode,
   pub backdrop_drawn:   bool,
   pub get_mut_verified: bool,
}

/// Global runtime state of the Phencord theming engine.
pub struct ThemeEngine {
   active_file:          RwLock<Option<String>>,
   sheet:                RwLock<Option<Arc<ThemeSheet>>>,
   active_mode:          AtomicU8,
   /// Per-plugin live CSS rules injected by enabled native plugins.
   plugin_css:           RwLock<BTreeMap<String, String>>,
   /// Pre-parsed semantic color tokens derived once per `set_plugin_css` call
   /// (never re-parsed per frame).
   plugin_css_tokens:    RwLock<BTreeMap<String, BTreeMap<String, Color>>>,
   /// Per-plugin explicit `SemanticColors` token overrides injected by enabled
   /// native plugins.
   plugin_tokens:        RwLock<BTreeMap<String, BTreeMap<String, Color>>>,
   backdrop_drawn:       AtomicBool,
   get_mut_fn:           OnceLock<SemanticGetMutFn>,
   get_mut_verified:     AtomicBool,
   semantic_table_bytes: AtomicUsize,
}

static ENGINE: OnceLock<ThemeEngine> = OnceLock::new();

impl ThemeEngine {
   pub fn global() -> &'static Self {
      ENGINE.get_or_init(Self::new_empty)
   }

   fn new_empty() -> Self {
      Self {
         active_file:          RwLock::new(None),
         sheet:                RwLock::new(None),
         active_mode:          AtomicU8::new(MODE_DARK),
         plugin_css:           RwLock::new(BTreeMap::new()),
         plugin_css_tokens:    RwLock::new(BTreeMap::new()),
         plugin_tokens:        RwLock::new(BTreeMap::new()),
         backdrop_drawn:       AtomicBool::new(false),
         get_mut_fn:           OnceLock::new(),
         get_mut_verified:     AtomicBool::new(false),
         semantic_table_bytes: AtomicUsize::new(0),
      }
   }

   /// Sets Discord's detected live appearance mode (`Dark` or `Light`).
   /// Returns `true` when the mode actually changed.
   pub fn set_active_mode(&self, mode: ThemeMode) -> bool {
      let next = match mode {
         ThemeMode::Dark => MODE_DARK,
         ThemeMode::Light => MODE_LIGHT,
      };
      self.active_mode.swap(next, Ordering::AcqRel) != next
   }

   /// Returns Discord's currently active appearance mode (`Dark` or `Light`).
   pub fn active_mode(&self) -> ThemeMode {
      match self.active_mode.load(Ordering::Acquire) {
         MODE_LIGHT => ThemeMode::Light,
         _ => ThemeMode::Dark,
      }
   }

   /// Registers or replaces live CSS contributed by an enabled native plugin.
   /// Parses any embedded CSS custom properties once upfront so frame hot-paths
   /// stay O(1).
   pub fn set_plugin_css(&self, plugin_id: &str, css: &str) {
      if css.trim().is_empty() {
         self.remove_plugin_css(plugin_id);
         return;
      }
      let parsed = parse_theme_css(css, ThemeMode::Dark);
      if let Ok(mut map) = self.plugin_css.write() {
         map.insert(plugin_id.to_owned(), css.to_owned());
      }
      if let Ok(mut tok) = self.plugin_css_tokens.write() {
         if parsed.semantic_colors.is_empty() {
            tok.remove(plugin_id);
         } else {
            tok.insert(plugin_id.to_owned(), parsed.semantic_colors);
         }
      }
   }

   /// Removes any live CSS previously contributed by `plugin_id`.
   pub fn remove_plugin_css(&self, plugin_id: &str) {
      if let Ok(mut map) = self.plugin_css.write() {
         map.remove(plugin_id);
      }
      if let Ok(mut tok) = self.plugin_css_tokens.write() {
         tok.remove(plugin_id);
      }
   }

   /// Registers or replaces explicit `SemanticColors` overrides contributed by
   /// an enabled native plugin.
   pub fn set_plugin_tokens(&self, plugin_id: &str, tokens: BTreeMap<String, Color>) {
      if let Ok(mut map) = self.plugin_tokens.write() {
         if tokens.is_empty() {
            map.remove(plugin_id);
         } else {
            map.insert(plugin_id.to_owned(), tokens);
         }
      }
   }

   /// Removes any explicit `SemanticColors` overrides previously contributed by
   /// `plugin_id`.
   pub fn remove_plugin_tokens(&self, plugin_id: &str) {
      if let Ok(mut map) = self.plugin_tokens.write() {
         map.remove(plugin_id);
      }
   }

   /// Clears all dynamic plugin CSS and semantic color overrides (used on
   /// disable/reset/tests).
   pub fn clear_plugin_overrides(&self) {
      if let Ok(mut map) = self.plugin_css.write() {
         map.clear();
      }
      if let Ok(mut map) = self.plugin_css_tokens.write() {
         map.clear();
      }
      if let Ok(mut map) = self.plugin_tokens.write() {
         map.clear();
      }
   }

   /// Returns the number of active plugins currently contributing CSS or
   /// semantic tokens.
   pub fn plugin_override_count(&self) -> usize {
      let mut ids = std::collections::BTreeSet::new();
      if let Ok(map) = self.plugin_css.read() {
         ids.extend(map.keys().cloned());
      }
      if let Ok(map) = self.plugin_tokens.read() {
         ids.extend(map.keys().cloned());
      }
      ids.len()
   }

   /// Updates whether the native backdrop renderer has successfully drawn a
   /// frame.
   pub fn set_backdrop_drawn(&self, drawn: bool) {
      self.backdrop_drawn.store(drawn, Ordering::Release);
   }

   pub fn is_backdrop_drawn(&self) -> bool {
      self.backdrop_drawn.load(Ordering::Acquire)
   }

   /// Reloads the active `.theme.css` file (and optional `quickcss.css`) from
   /// disk according to `cfg`, compiling both Dark and Light modes and applying
   /// saved `@param` overrides.
   pub fn reload_from_config(
      &self,
      paths: &PhencordPaths,
      cfg: &PhencordConfig,
   ) -> Result<Option<ParsedTheme>> {
      let mut theme_css = String::new();
      let mut active_name = cfg.active_theme.clone();

      if let Some(ref filename) = cfg.active_theme {
         if let Some(full_path) = paths.resolve_contained(&format!("themes/{filename}")) {
            if full_path.exists() {
               theme_css = read_css_bounded(&full_path)?;
            } else {
               log::warn!(
                  "active theme {} does not exist on disk",
                  full_path.display()
               );
               active_name = None;
            }
         } else {
            anyhow::bail!("invalid theme filename: {filename}");
         }
      }

      let quickcss = if cfg.custom_css_enabled {
         let quickcss_path = paths.root.join("quickcss.css");
         if quickcss_path.exists() {
            match read_css_bounded(&quickcss_path) {
               Ok(extra) => Some(extra),
               Err(e) => {
                  log::warn!("skipping quickcss.css: {e}");
                  None
               },
            }
         } else {
            None
         }
      } else {
         None
      };

      if theme_css.trim().is_empty() && quickcss.as_deref().is_none_or(|s| s.trim().is_empty()) {
         if let Ok(mut f) = self.active_file.write() {
            *f = None;
         }
         if let Ok(mut s) = self.sheet.write() {
            *s = None;
         }
         return Ok(None);
      }

      let theme_file = active_name.as_deref().unwrap_or("quickcss.css");
      let empty_params = BTreeMap::new();
      let overrides = active_name
         .as_deref()
         .and_then(|f| cfg.theme_params.get(f))
         .unwrap_or(&empty_params);
      let mut sheet = parse_theme_sheet(&theme_css, theme_file, quickcss.as_deref(), overrides);
      let mut image_cache: HashMap<String, Option<String>> = HashMap::new();
      sheet
         .dark
         .elements
         .resolve_content_images_with_cache(paths, &mut image_cache);
      sheet
         .light
         .elements
         .resolve_content_images_with_cache(paths, &mut image_cache);

      for prob in &sheet.dark.elements.problems {
         log::warn!("{prob}");
      }
      for prob in &sheet.light.elements.problems {
         if !sheet.dark.elements.problems.contains(prob) {
            log::warn!("{prob}");
         }
      }

      let display_name = if !sheet.meta.name.is_empty() {
         sheet.meta.name.as_str()
      } else {
         active_name.as_deref().unwrap_or("QuickCSS")
      };
      log::info!(
         "loaded theme '{}' (dark={} tokens/{} rules, light={} tokens/{} rules, params={})",
         display_name,
         sheet.dark.semantic_colors.len(),
         sheet.dark.elements.rules.len(),
         sheet.light.semantic_colors.len(),
         sheet.light.elements.rules.len(),
         sheet.params.len(),
      );

      let mode = self.active_mode();
      let parsed = sheet.clone().into_parsed(mode);

      if let Ok(mut f) = self.active_file.write() {
         *f = active_name;
      }
      if let Ok(mut s) = self.sheet.write() {
         *s = Some(Arc::new(sheet));
      }
      Ok(Some(parsed))
   }

   /// Returns the currently loaded dual-mode [`ThemeSheet`], if any.
   pub fn active_sheet(&self) -> Option<Arc<ThemeSheet>> {
      self.sheet.read().ok().and_then(|g| g.clone())
   }

   /// Returns the active theme's backdrop overrides for the current appearance
   /// mode (`Dark` or `Light`), if a theme is loaded.
   pub fn active_backdrop(&self) -> Option<ThemeBackdropOverride> {
      let mode = self.active_mode();
      self
         .active_sheet()
         .map(|sheet| sheet.backdrop_for(mode).clone())
   }

   /// Returns the compiled [`ElementRules`] for the active Discord appearance
   /// mode (`Dark` or `Light`), or `None` when no element rules exist.
   pub fn active_element_rules(&self) -> Option<Arc<ElementRules>> {
      let mode = self.active_mode();
      let sheet = self.active_sheet()?;
      let rules = &sheet.for_mode(mode).elements;
      if rules.is_empty() {
         None
      } else {
         Some(Arc::new(rules.clone()))
      }
   }

   /// Returns `true` when the active theme or QuickCSS defines at least one
   /// compiled element rule (Phase 1 or Phase 2) in either Dark or Light mode.
   pub fn has_active_element_rules(&self) -> bool {
      self
         .sheet
         .read()
         .ok()
         .and_then(|g| {
            g.as_ref()
               .map(|s| s.dark.elements.has_any_rules() || s.light.elements.has_any_rules())
         })
         .unwrap_or(false)
   }

   /// Returns collected `@font-face` declarations for the active appearance
   /// mode (`Dark` or `Light`).
   pub fn active_font_faces(&self) -> Vec<FontFaceRule> {
      let mode = self.active_mode();
      self
         .active_sheet()
         .map(|s| s.font_faces_for(mode).to_vec())
         .unwrap_or_default()
   }

   /// Returns `true` when the active theme or QuickCSS defines at least one
   /// validated `@font-face` declaration in either Dark or Light mode.
   pub fn has_active_font_faces(&self) -> bool {
      self
         .sheet
         .read()
         .ok()
         .and_then(|g| {
            g.as_ref()
               .map(|s| !s.dark.font_faces.is_empty() || !s.light.font_faces.is_empty())
         })
         .unwrap_or(false)
   }

   /// Returns the deduplicated parse problems from the active theme sheet.
   pub fn theme_problems(&self) -> Vec<ElementProblem> {
      let Some(sheet) = self.active_sheet() else {
         return Vec::new();
      };
      let mut out = sheet.dark.elements.problems.clone();
      for p in &sheet.light.elements.problems {
         if !out.contains(p) {
            out.push(p.clone());
         }
      }
      out
   }

   /// Computes effective RGBA palette for the active mode, merging active
   /// `.theme.css` / QuickCSS with live enabled plugin CSS and semantic
   /// overrides.
   pub fn effective_palette(&self) -> BTreeMap<String, Color> {
      self.effective_palette_for_mode(self.active_mode())
   }

   /// Computes effective RGBA palette for an explicit `ThemeMode`.
   ///
   /// Surfaces come out solid whatever alpha the theme gives them: a theme
   /// written for the web client counts on a page behind them, here it would
   /// be the chat behind a menu. How much of the wallpaper the main screen
   /// lets through is decided while it is painted ([`BACKDROP_MARKS`]). Hover
   /// and selection tints lie on a surface and keep their alpha.
   pub fn effective_palette_for_mode(&self, mode: ThemeMode) -> BTreeMap<String, Color> {
      let mut merged = BTreeMap::new();

      if let Ok(guard) = self.sheet.read() {
         if let Some(ref sheet) = *guard {
            for (token, &color) in &sheet.for_mode(mode).semantic_colors {
               merged.insert(token.clone(), color);
            }
         }
      }

      if let Ok(pcss) = self.plugin_css_tokens.read() {
         for tokens in pcss.values() {
            for (token, &color) in tokens {
               merged.insert(token.clone(), color);
            }
         }
      }

      if let Ok(ptok) = self.plugin_tokens.read() {
         for tokens in ptok.values() {
            for (token, &color) in tokens {
               merged.insert(token.clone(), color);
            }
         }
      }

      let mut out = BTreeMap::new();
      for (token, color) in merged {
         let mut effective = color;
         let is_surface = token.starts_with("background-")
            || token.starts_with("bg-")
            || token.starts_with("card-background-")
            || token.starts_with("modal-")
            || token.starts_with("surface-")
            || matches!(
               token.as_str(),
               "chat-background-default" | "channeltextarea-background" | "input-background"
            );
         let is_tint = token.starts_with("background-mod");
         if is_surface && !is_tint {
            effective = effective.with_alpha(255);
         }
         out.insert(token, effective);
      }
      out
   }

   /// Returns `true` if a custom `.theme.css`, QuickCSS, or any enabled plugin
   /// actually has resolved `SemanticColors` tokens to patch in either mode.
   pub fn has_active_tokens(&self) -> bool {
      let theme_has = self
         .sheet
         .read()
         .ok()
         .and_then(|g| {
            g.as_ref()
               .map(|s| !s.dark.semantic_colors.is_empty() || !s.light.semantic_colors.is_empty())
         })
         .unwrap_or(false);
      if theme_has {
         return true;
      }
      let ptok_has = self
         .plugin_tokens
         .read()
         .ok()
         .is_some_and(|m| m.values().any(|t| !t.is_empty()));
      if ptok_has {
         return true;
      }
      self
         .plugin_css_tokens
         .read()
         .ok()
         .is_some_and(|m| m.values().any(|t| !t.is_empty()))
   }

   pub fn snapshot(&self) -> ThemeStateSnapshot {
      let mode = self.active_mode();
      let active_theme = self.active_file.read().ok().and_then(|g| g.clone());
      let (theme_name, token_count, rule_count) = self
         .sheet
         .read()
         .ok()
         .and_then(|g| {
            g.as_ref().map(|s| {
               let ms = s.for_mode(mode);
               (
                  Some(s.meta.name.clone()),
                  ms.semantic_colors.len(),
                  ms.elements.rules.len(),
               )
            })
         })
         .unwrap_or((None, 0, 0));

      ThemeStateSnapshot {
         active_theme,
         theme_name,
         token_count,
         rule_count,
         active_mode: mode,
         backdrop_drawn: self.is_backdrop_drawn(),
         get_mut_verified: self.get_mut_verified.load(Ordering::Acquire),
      }
   }
}
