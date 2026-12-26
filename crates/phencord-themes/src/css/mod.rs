//! Dual-mode `.theme.css` + QuickCSS stylesheet compiler.

mod font_face;
mod vars;

use std::collections::BTreeMap;

use phencord_common::BackdropFit;
use serde::{
   Deserialize,
   Serialize,
};
pub(crate) use vars::resolve_vars_in_value;
#[cfg(test)] use vars::{
   MAX_RESOLVED_LEN,
   unquote,
};
use vars::{
   parse_backdrop_overrides,
   resolve_all_vars,
};
pub use vars::{
   parse_meta_header,
   parse_theme_header,
};

use crate::{
   aliases::expand_semantic_colors,
   color::Color,
   elements::{
      ElementProblem,
      ElementRules,
      MAX_PROBLEMS_PER_MODE,
      RawRuleBlock,
      TokenScope,
      classify_token_selector,
      compile_element_rules,
      parse_prefers_color_scheme_media,
      split_rule_items,
      split_selector_list,
   },
   fonts::FontFaceRule,
   params::{
      ParamSpec,
      build_param_vars,
   },
   read::{
      BlockItem,
      Decl,
      Statement,
      parse_stylesheet,
   },
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
   #[default]
   Dark,
   Light,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeMeta {
   pub name:        String,
   pub description: Option<String>,
   pub author:      Option<String>,
   pub version:     Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ThemeBackdropOverride {
   pub image:   Option<String>,
   pub opacity: Option<f32>,
   pub dim:     Option<f32>,
   pub blur:    Option<f32>,
   pub fit:     Option<BackdropFit>,
   pub snow:    Option<bool>,
}

/// Single-mode parsed view of a `.theme.css` file (tokens, vars, backdrop, and
/// compiled element rules).
#[derive(Clone, Debug, Default)]
pub struct ParsedTheme {
   pub meta:            ThemeMeta,
   pub params:          Vec<ParamSpec>,
   pub raw_vars:        BTreeMap<String, String>,
   /// Resolved Phoenix `SemanticColors` token name -> RGBA color.
   pub semantic_colors: BTreeMap<String, Color>,
   pub backdrop:        ThemeBackdropOverride,
   pub elements:        ElementRules,
}

impl ParsedTheme {
   /// Returns true if any background token has alpha < 255 or a backdrop image
   /// is requested.
   pub fn wants_translucent_backdrop(&self) -> bool {
      if self
         .backdrop
         .image
         .as_deref()
         .is_some_and(|s| !s.is_empty())
      {
         return true;
      }
      self
         .semantic_colors
         .iter()
         .any(|(k, c)| k.starts_with("background-") && c.a < 255)
   }
}

/// Compiled tokens, backdrop overrides, and element rules for one mode
/// (`Dark` or `Light`).
#[derive(Clone, Debug, Default)]
pub struct ModeSheet {
   pub raw_vars:        BTreeMap<String, String>,
   pub semantic_colors: BTreeMap<String, Color>,
   pub backdrop:        ThemeBackdropOverride,
   pub elements:        ElementRules,
   pub font_faces:      Vec<FontFaceRule>,
}

/// Dual-mode compiled theme (Dark + Light modes, `@param` schema, and backdrop
/// overrides), merged with optional QuickCSS.
#[derive(Clone, Debug, Default)]
pub struct ThemeSheet {
   pub meta:     ThemeMeta,
   pub params:   Vec<ParamSpec>,
   /// Backwards-compatible copy of the dark mode backdrop overrides.
   pub backdrop: ThemeBackdropOverride,
   pub dark:     ModeSheet,
   pub light:    ModeSheet,
}

impl ThemeSheet {
   pub fn for_mode(&self, mode: ThemeMode) -> &ModeSheet {
      match mode {
         ThemeMode::Dark => &self.dark,
         ThemeMode::Light => &self.light,
      }
   }

   /// Returns the compiled backdrop overrides for `mode`.
   pub fn backdrop_for(&self, mode: ThemeMode) -> &ThemeBackdropOverride {
      &self.for_mode(mode).backdrop
   }

   /// Returns collected `@font-face` declarations for `mode` in source order.
   pub fn font_faces_for(&self, mode: ThemeMode) -> &[FontFaceRule] {
      &self.for_mode(mode).font_faces
   }

   /// Builds a single-mode `ParsedTheme` snapshot from this sheet.
   pub fn into_parsed(self, mode: ThemeMode) -> ParsedTheme {
      let chosen = match mode {
         ThemeMode::Dark => self.dark,
         ThemeMode::Light => self.light,
      };
      ParsedTheme {
         meta:            self.meta,
         params:          self.params,
         raw_vars:        chosen.raw_vars,
         semantic_colors: chosen.semantic_colors,
         backdrop:        chosen.backdrop,
         elements:        chosen.elements,
      }
   }
}

#[derive(Clone, Copy)]
struct ModeMask {
   dark:  bool,
   light: bool,
}

impl ModeMask {
   const BOTH: Self = Self {
      dark:  true,
      light: true,
   };
   const DARK: Self = Self {
      dark:  true,
      light: false,
   };
   const LIGHT: Self = Self {
      dark:  false,
      light: true,
   };

   fn intersect(self, other: Self) -> Self {
      Self {
         dark:  self.dark && other.dark,
         light: self.light && other.light,
      }
   }
}

fn strip_trailing_important(raw: &str) -> &str {
   let trimmed = raw.trim();
   let Some(bang) = trimmed.rfind('!') else {
      return trimmed;
   };
   let after = trimmed[bang + 1..].trim();
   if after.eq_ignore_ascii_case("important") {
      trimmed[..bang].trim_end()
   } else {
      trimmed
   }
}

#[derive(Default)]
struct SheetCollector {
   dark_vars:                 BTreeMap<String, String>,
   light_vars:                BTreeMap<String, String>,
   dark_blocks:               Vec<RawRuleBlock>,
   light_blocks:              Vec<RawRuleBlock>,
   dark_font_faces:           Vec<FontFaceRule>,
   light_font_faces:          Vec<FontFaceRule>,
   dark_font_limit_reported:  bool,
   light_font_limit_reported: bool,
   dark_problems:             Vec<ElementProblem>,
   light_problems:            Vec<ElementProblem>,
}

impl SheetCollector {
   fn push_problem(&mut self, mask: ModeMask, file: &str, line: usize, message: impl Into<String>) {
      let msg = message.into();
      if mask.dark && self.dark_problems.len() < MAX_PROBLEMS_PER_MODE {
         self.dark_problems.push(ElementProblem {
            file: file.to_owned(),
            line,
            message: msg.clone(),
         });
      }
      if mask.light && self.light_problems.len() < MAX_PROBLEMS_PER_MODE {
         self.light_problems.push(ElementProblem {
            file: file.to_owned(),
            line,
            message: msg,
         });
      }
   }

   fn record_var(&mut self, mask: ModeMask, decl: &Decl) {
      if !decl.name.starts_with("--") {
         return;
      }
      let val = strip_trailing_important(&decl.value).to_owned();
      if val.is_empty() {
         return;
      }
      if mask.dark {
         self.dark_vars.insert(decl.name.clone(), val.clone());
      }
      if mask.light {
         self.light_vars.insert(decl.name.clone(), val);
      }
   }

   fn collect_statements(&mut self, stmts: &[Statement], mask: ModeMask, file: &str) {
      for stmt in stmts {
         self.collect_statement(stmt, mask, file);
      }
   }

   fn collect_statement(&mut self, stmt: &Statement, mask: ModeMask, file: &str) {
      if !mask.dark && !mask.light {
         return;
      }
      match stmt {
         Statement::AtRule {
            name,
            prelude,
            line,
            block,
         } => self.collect_at_rule(name, prelude, *line, block.as_deref(), mask, file),
         Statement::Rule {
            selector,
            line,
            items,
         } => self.collect_rule(selector, *line, items, mask, file),
      }
   }

   fn collect_at_rule(
      &mut self,
      name: &str,
      prelude: &str,
      line: usize,
      block: Option<&[BlockItem]>,
      mask: ModeMask,
      file: &str,
   ) {
      match name.to_ascii_lowercase().as_str() {
         "media" => {
            match parse_prefers_color_scheme_media(prelude) {
               Ok(is_dark) => {
                  let sub_mask = mask.intersect(if is_dark {
                     ModeMask::DARK
                  } else {
                     ModeMask::LIGHT
                  });
                  if let Some(items) = block {
                     for item in items {
                        match item {
                           BlockItem::Stmt(s) => self.collect_statement(s, sub_mask, file),
                           BlockItem::Decl(d) => self.record_var(sub_mask, d),
                        }
                     }
                  }
               },
               Err(why) => self.push_problem(mask, file, line, why),
            }
         },
         // Left to background shaders without logging a parse error.
         "shader" => {},
         "font-face" => font_face::collect_font_face(self, prelude, line, block, mask, file),
         "import" => {
            self.push_problem(
               mask,
               file,
               line,
               "@import is not supported (themes are single-file)",
            );
         },
         _ => {
            self.push_problem(mask, file, line, format!("unsupported at-rule '@{name}'"));
         },
      }
   }

   fn collect_rule(
      &mut self,
      selector: &str,
      line: usize,
      items: &[BlockItem],
      mask: ModeMask,
      file: &str,
   ) {
      let parts = split_selector_list(selector);
      let mut token_scopes = Vec::new();
      let mut elem_parts = Vec::new();
      for p in &parts {
         if let Some(ts) = classify_token_selector(p) {
            token_scopes.push(ts);
         } else if !p.is_empty() {
            elem_parts.push(*p);
         }
      }

      if !token_scopes.is_empty() {
         let scope_mask = scopes_to_mask(&token_scopes);
         let eff = mask.intersect(scope_mask);
         for item in items {
            match item {
               BlockItem::Decl(d) => self.record_var(eff, d),
               BlockItem::Stmt(s) if elem_parts.is_empty() => self.collect_statement(s, eff, file),
               BlockItem::Stmt(_) => {},
            }
         }
         if elem_parts.is_empty() {
            return;
         }
      }

      let raw_selector = if token_scopes.is_empty() {
         selector.to_owned()
      } else {
         elem_parts.join(", ")
      };
      let mut probs = Vec::new();
      let decls = split_rule_items(items, file, &mut probs);
      for p in probs {
         self.push_problem(mask, &p.file, p.line, p.message);
      }
      let block = RawRuleBlock {
         file: file.to_owned(),
         selector: raw_selector,
         line,
         decls,
      };
      if mask.dark {
         self.dark_blocks.push(block.clone());
      }
      if mask.light {
         self.light_blocks.push(block);
      }
   }
}

fn scopes_to_mask(scopes: &[TokenScope]) -> ModeMask {
   let mut dark = false;
   let mut light = false;
   for &sc in scopes {
      match sc {
         TokenScope::Root => {
            dark = true;
            light = true;
         },
         TokenScope::Dark => dark = true,
         TokenScope::Light => light = true,
      }
   }
   ModeMask { dark, light }
}

/// Parses a `.theme.css` file together with optional `quickcss.css` and saved
/// `@param` overrides into a dual-mode [`ThemeSheet`].
///
/// QuickCSS is read after the theme as if it were the theme's last lines: its
/// variables reach the theme's rules, the theme's variables reach QuickCSS's
/// rules, and QuickCSS element rules apply last in file order.
pub fn parse_theme_sheet(
   theme_src: &str,
   theme_file: &str,
   quickcss_src: Option<&str>,
   param_overrides: &BTreeMap<String, String>,
) -> ThemeSheet {
   let (meta, params) = parse_theme_header(theme_src);
   let (param_prefixed, param_bare) = build_param_vars(&params, param_overrides);

   let mut collector = SheetCollector::default();
   if !theme_src.trim().is_empty() {
      let stmts = parse_stylesheet(theme_src);
      collector.collect_statements(&stmts, ModeMask::BOTH, theme_file);
   }
   if let Some(qcss) = quickcss_src.filter(|s| !s.trim().is_empty()) {
      let stmts = parse_stylesheet(qcss);
      collector.collect_statements(&stmts, ModeMask::BOTH, "quickcss.css");
   }

   let build_mode = |mode: ThemeMode,
                     mode_vars: &BTreeMap<String, String>,
                     blocks: &[RawRuleBlock],
                     font_faces: Vec<FontFaceRule>,
                     early_problems: &[ElementProblem]|
    -> ModeSheet {
      let mut merged = BTreeMap::new();
      for (k, v) in &param_bare {
         merged.insert(k.clone(), v.clone());
      }
      for (k, v) in mode_vars {
         merged.insert(k.clone(), v.clone());
      }
      // `--param-<name>` always reflects the active `@param` value.
      for (k, v) in &param_prefixed {
         merged.insert(k.clone(), v.clone());
      }
      let resolved_vars = resolve_all_vars(&merged);
      // Bare `@param` fallbacks resolve `var(--<name>)` in rules, but must not
      // tint global semantic tokens unless declared in the stylesheet itself.
      let semantic_colors = if param_bare.is_empty() {
         expand_semantic_colors(&resolved_vars, mode)
      } else {
         let semantic_vars: BTreeMap<String, String> = resolved_vars
            .iter()
            .filter(|(k, _)| !param_bare.contains_key(*k) || mode_vars.contains_key(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
         expand_semantic_colors(&semantic_vars, mode)
      };
      let elements = compile_element_rules(blocks, early_problems, &resolved_vars);
      let backdrop = parse_backdrop_overrides(&resolved_vars);
      ModeSheet {
         raw_vars: resolved_vars,
         semantic_colors,
         backdrop,
         elements,
         font_faces,
      }
   };

   let dark = build_mode(
      ThemeMode::Dark,
      &collector.dark_vars,
      &collector.dark_blocks,
      collector.dark_font_faces,
      &collector.dark_problems,
   );
   let light = build_mode(
      ThemeMode::Light,
      &collector.light_vars,
      &collector.light_blocks,
      collector.light_font_faces,
      &collector.light_problems,
   );
   let backdrop = dark.backdrop.clone();
   ThemeSheet {
      meta,
      params,
      backdrop,
      dark,
      light,
   }
}

/// Parses a `.theme.css` file for the requested `mode` (`Dark` / `Light`).
pub fn parse_theme_css(src: &str, mode: ThemeMode) -> ParsedTheme {
   parse_theme_sheet(src, "theme.css", None, &BTreeMap::new()).into_parsed(mode)
}

#[cfg(test)]
mod tests {
   use std::time::Instant;

   use super::*;

   #[test]
   fn parses_vencord_style_theme_with_vars_and_backdrop() {
      let css = r#"
        /**
         * @name Midnight Glass
         * @author test
         * @version 1.2.0
         */
        :root {
            --accent: #7c5cff;
            --phencord-bg-image: "backgrounds/city.jpg";
            --phencord-bg-blur: 14px;
            --background-primary: rgba(18, 20, 28, 0.70);
            --brand-500: var(--accent);
        }
        "#;
      let parsed = parse_theme_css(css, ThemeMode::Dark);
      assert_eq!(parsed.meta.name, "Midnight Glass");
      assert_eq!(
         parsed.backdrop.image.as_deref(),
         Some("backgrounds/city.jpg")
      );
      assert_eq!(parsed.backdrop.blur, Some(14.0));
      assert!(parsed.wants_translucent_backdrop());
      assert_eq!(
         parsed.semantic_colors.get("background-base-low"),
         Some(&Color::rgba(18, 20, 28, 179))
      );
      assert_eq!(
         parsed.semantic_colors.get("background-brand"),
         Some(&Color::rgba(0x7C, 0x5C, 0xFF, 255))
      );
   }

   #[test]
   fn css_billion_laughs_dag_is_fast_and_bounded() {
      let mut css = String::from(":root {\n--a0: AAAAAAAAAAAAAAAA;\n");
      for i in 1..=30 {
         let prev = i - 1;
         css.push_str(&format!(
            "--a{i}: var(--a{prev}) var(--a{prev}) var(--a{prev}) var(--a{prev});\n"
         ));
      }
      css.push_str("--z30: BBBBBBBBBBBBBBBB;\n");
      for i in (0..30).rev() {
         let next = i + 1;
         css.push_str(&format!(
            "--z{i:02}: var(--z{next:02}) var(--z{next:02}) var(--z{next:02}) var(--z{next:02});\n"
         ));
      }
      css.push_str("}\n");

      let t0 = Instant::now();
      let parsed = parse_theme_css(&css, ThemeMode::Dark);
      let elapsed = t0.elapsed();
      assert!(
         elapsed.as_millis() < 2000,
         "Billion Laughs expansion took too long: {elapsed:?}"
      );
      for (k, v) in &parsed.raw_vars {
         assert!(
            v.len() <= MAX_RESOLVED_LEN,
            "var {k} exceeded MAX_RESOLVED_LEN: {} bytes",
            v.len()
         );
      }
   }

   #[test]
   fn rejects_non_finite_backdrop_floats_and_preserves_quoted_comments() {
      let css = r#"
        :root {
            /* real comment */
            --phencord-bg-image: "backgrounds/not/*a*/comment.png";
            --phencord-bg-blur: NaN;
            --phencord-bg-dim: inf;
            --phencord-bg-opacity: -infinity;
        }
        "#;
      let parsed = parse_theme_css(css, ThemeMode::Dark);
      assert_eq!(
         parsed.backdrop.image.as_deref(),
         Some("backgrounds/not/*a*/comment.png")
      );
      assert_eq!(parsed.backdrop.blur, None);
      assert_eq!(parsed.backdrop.dim, None);
      assert_eq!(parsed.backdrop.opacity, None);
   }

   #[test]
   fn unquote_handles_deeply_nested_url_without_recursion() {
      let nested = format!("{}file.png{}", "url(".repeat(1000), ")".repeat(1000));
      let out = unquote(&nested);
      assert!(!out.is_empty());
   }

   #[test]
   fn handles_mixed_selectors_source_order_and_important_stripping() {
      let theme = r#"
.theme-dark {
   --bg-3: #111111 !IMPORTANT;
   --brand-500: #334455 ! important;
   --phencord-bg-blur: 10px;
}
.theme-light {
   --bg-3: #eeeeee !Important;
   --phencord-bg-blur: 24px;
}
:root, #sidebar-nav {
   --panel: #222222;
   background: var(--panel);
}
.theme-light, #pill {
   --pill-bg: #dddddd;
   opacity: 0.8;
}
"#;
      let quickcss = r#"
:root {
   --bg-3: #abcdef;
}
"#;
      let sheet = parse_theme_sheet(theme, "order.theme.css", Some(quickcss), &BTreeMap::new());
      assert!(
         sheet.dark.elements.problems.is_empty(),
         "{:?}",
         sheet.dark.elements.problems
      );
      assert!(
         sheet.light.elements.problems.is_empty(),
         "{:?}",
         sheet.light.elements.problems
      );
      // QuickCSS `:root` overrides earlier `.theme-dark` and `.theme-light`.
      assert_eq!(
         sheet.dark.semantic_colors.get("chat-background-default"),
         Some(&Color::rgba(0xAB, 0xCD, 0xEF, 255))
      );
      assert_eq!(
         sheet.light.semantic_colors.get("chat-background-default"),
         Some(&Color::rgba(0xAB, 0xCD, 0xEF, 255))
      );
      // Case-insensitive `! important` stripped.
      assert_eq!(
         sheet.dark.raw_vars.get("--brand-500").map(String::as_str),
         Some("#334455")
      );
      // Mixed selector list recorded vars under scope AND compiled element
      // rule.
      assert_eq!(
         sheet.dark.raw_vars.get("--panel").map(String::as_str),
         Some("#222222")
      );
      assert!(!sheet.dark.raw_vars.contains_key("--pill-bg"));
      assert_eq!(
         sheet.light.raw_vars.get("--pill-bg").map(String::as_str),
         Some("#dddddd")
      );
      let nav_bg = sheet
         .dark
         .elements
         .match_div(&[crate::elements::PathNode {
            id:          Some("sidebar-nav"),
            is_div:      true,
            child_index: Some(1),
            child_count: Some(1),
         }])
         .base
         .and_then(|s| s.background);
      assert_eq!(nav_bg, Some(Color::rgba(0x22, 0x22, 0x22, 255)));
      // Per-mode backdrop overrides.
      assert_eq!(sheet.backdrop.blur, Some(10.0));
      assert_eq!(sheet.backdrop_for(ThemeMode::Dark).blur, Some(10.0));
      assert_eq!(sheet.backdrop_for(ThemeMode::Light).blur, Some(24.0));
      assert_eq!(
         sheet.into_parsed(ThemeMode::Light).backdrop.blur,
         Some(24.0)
      );
   }

   #[test]
   fn bare_param_does_not_tint_semantic_colors_unless_declared() {
      let undeclared = r#"
/**
 * @param accent color #ff0000 Accent
 */
#btn { background: var(--accent); }
"#;
      let sheet = parse_theme_sheet(undeclared, "p.theme.css", None, &BTreeMap::new());
      assert!(!sheet.dark.semantic_colors.contains_key("brand-500"));
      assert!(!sheet.dark.semantic_colors.contains_key("background-brand"));
      let bg = sheet
         .dark
         .elements
         .match_div(&[crate::elements::PathNode {
            id:          Some("btn"),
            is_div:      true,
            child_index: Some(1),
            child_count: Some(1),
         }])
         .base
         .and_then(|s| s.background);
      assert_eq!(bg, Some(Color::rgba(0xFF, 0x00, 0x00, 255)));

      let declared = r#"
/**
 * @param accent color #ff0000 Accent
 */
:root { --accent: #00ff00; }
"#;
      let sheet2 = parse_theme_sheet(declared, "p2.theme.css", None, &BTreeMap::new());
      assert_eq!(
         sheet2.dark.semantic_colors.get("brand-500"),
         Some(&Color::rgba(0x00, 0xFF, 0x00, 255))
      );
   }

   #[test]
   fn var_resolution_is_case_insensitive_and_does_not_poison_memo_on_cycles() {
      let css = r#"
:root {
   --base: #123456;
   --upper: VAR(--base);
   --a: var(--b);
   --b: var(--a, #ff0000);
   --c: var(--b);
   --d: var(--missing, Var(--base));
}
"#;
      let parsed = parse_theme_css(css, ThemeMode::Dark);
      assert_eq!(
         parsed.raw_vars.get("--upper").map(String::as_str),
         Some("#123456")
      );
      assert_eq!(
         parsed.raw_vars.get("--d").map(String::as_str),
         Some("#123456")
      );
      // Traversing `--a` hits `--a` cycle and returns fallback `#ff0000`,
      // without poisoning memo for `--b` (which has no fallback on `--a`).
      assert_eq!(
         parsed.raw_vars.get("--a").map(String::as_str),
         Some("#ff0000")
      );
      assert_eq!(parsed.raw_vars.get("--b").map(String::as_str), Some(""));
      assert_eq!(parsed.raw_vars.get("--c").map(String::as_str), Some(""));
   }

   #[test]
   fn preserves_direct_mana_token_over_bg3_shorthand() {
      let css = r#"
:root {
   --bg-3: #101010;
   --background-base-low: #abcdef;
}
"#;
      let parsed = parse_theme_css(css, ThemeMode::Dark);
      assert_eq!(
         parsed.semantic_colors.get("background-base-low"),
         Some(&Color::rgba(0xAB, 0xCD, 0xEF, 255))
      );
      assert_eq!(
         parsed.semantic_colors.get("chat-background-default"),
         Some(&Color::rgba(0x10, 0x10, 0x10, 255))
      );
   }

   #[test]
   fn collects_font_faces_across_modes_quickcss_and_reports_invalid_cases() {
      use crate::fonts::FontFaceSrc;

      let theme = r#"
@font-face {
   font-family: "Figtree";
   src: url("./fonts/Figtree.ttf") format("truetype");
   font-weight: 700;
}
@media (prefers-color-scheme: dark) {
   @font-face {
      font-family: "gg sans";
      src: local("Figtree");
   }
}
@media (prefers-color-scheme: light) {
   @font-face {
      font-family: "gg sans";
      src: local("Inter");
   }
}
@font-face {
   font-family: "Remote";
   src: url("https://example.com/font.ttf");
}
@font-face {
   font-family: "Traversal";
   src: url("../secret.ttf");
}
@font-face {
   src: local("MissingFamily");
}
@font-face {
   font-family: "MissingSrc";
}
"#;
      let quickcss = r#"
@font-face {
   font-family: "DM Mono";
   src: url("fonts/DMMono.otf");
}
"#;
      let sheet = parse_theme_sheet(theme, "fonts.theme.css", Some(quickcss), &BTreeMap::new());
      assert_eq!(sheet.font_faces_for(ThemeMode::Dark).len(), 3);
      assert_eq!(sheet.font_faces_for(ThemeMode::Light).len(), 3);

      assert_eq!(sheet.dark.font_faces[0].family, "Figtree");
      assert_eq!(
         sheet.dark.font_faces[0].src,
         FontFaceSrc::File("fonts/Figtree.ttf".to_owned())
      );
      assert_eq!(sheet.dark.font_faces[0].line, 2);
      assert_eq!(
         sheet.dark.font_faces[1].src,
         FontFaceSrc::Local("Figtree".to_owned())
      );
      assert_eq!(
         sheet.light.font_faces[1].src,
         FontFaceSrc::Local("Inter".to_owned())
      );
      // QuickCSS `@font-face` comes last in source order.
      assert_eq!(sheet.dark.font_faces[2].family, "DM Mono");
      assert_eq!(sheet.light.font_faces[2].family, "DM Mono");

      // 1 unsupported descriptor warning + 4 rejected faces (remote, traversal,
      // missing family, missing src).
      assert_eq!(
         sheet.dark.elements.problems.len(),
         5,
         "{:?}",
         sheet.dark.elements.problems
      );
      let msgs: Vec<&str> = sheet
         .dark
         .elements
         .problems
         .iter()
         .map(|p| p.message.as_str())
         .collect();
      assert!(msgs.iter().any(|m| m.contains("font-weight")));
      assert!(msgs.iter().any(|m| m.contains("http/https")));
      assert!(msgs.iter().any(|m| m.contains("..")));
      assert!(msgs.iter().any(|m| m.contains("missing font-family")));
      assert!(msgs.iter().any(|m| m.contains("missing src")));
   }

   #[test]
   fn enforces_max_font_faces_per_mode() {
      use crate::fonts::MAX_FONT_FACES;

      let mut css = String::new();
      for i in 0..(MAX_FONT_FACES + 3) {
         css.push_str(&format!(
            "@font-face {{ font-family: \"F{i}\"; src: local(\"F{i}\"); }}\n"
         ));
      }
      let sheet = parse_theme_sheet(&css, "many.theme.css", None, &BTreeMap::new());
      assert_eq!(sheet.dark.font_faces.len(), MAX_FONT_FACES);
      assert_eq!(sheet.light.font_faces.len(), MAX_FONT_FACES);
      assert_eq!(sheet.dark.elements.problems.len(), 1);
      assert!(sheet.dark.elements.problems[0].message.contains("16"));
   }

   #[test]
   fn parses_meta_header_across_multiple_leading_comments() {
      let css = r#"
/* MIT License
 * Copyright (c) Example
 */
/**
 * @name Licensed Theme
 * @author Alice
 * @version 1.2.3
 * @description Leading license comment must not hide metadata
 * @param accent color #112233 Accent
 */
:root { --accent: var(--param-accent); }
/* @name AfterRule */
"#;
      let sheet = parse_theme_sheet(css, "licensed.theme.css", None, &BTreeMap::new());
      assert_eq!(sheet.meta.name, "Licensed Theme");
      assert_eq!(sheet.meta.author.as_deref(), Some("Alice"));
      assert_eq!(sheet.meta.version.as_deref(), Some("1.2.3"));
      assert_eq!(
         sheet.meta.description.as_deref(),
         Some("Leading license comment must not hide metadata")
      );
      assert_eq!(sheet.params.len(), 1);
      assert_eq!(sheet.params[0].name, "accent");
   }

   #[test]
   fn leaf_cycle_billion_laughs_dag_terminates_fast() {
      let mut css = String::from(":root {\n--c: var(--c);\n");
      let mut prev = "--c".to_owned();
      for i in 0..15 {
         let cur = format!("--a{i}");
         let refs = vec![format!("var({prev})"); 10].join(" ");
         css.push_str(&format!("{cur}: {refs};\n"));
         prev = cur;
      }
      css.push_str("}\n");

      let t0 = Instant::now();
      let parsed = parse_theme_css(&css, ThemeMode::Dark);
      let elapsed = t0.elapsed();
      assert!(
         elapsed.as_millis() < 1000,
         "leaf-cycle DAG took too long: {elapsed:?}"
      );
      for (k, v) in &parsed.raw_vars {
         assert!(
            v.len() <= MAX_RESOLVED_LEN,
            "var {k} exceeded MAX_RESOLVED_LEN"
         );
      }
   }

   #[test]
   fn var_resolution_respects_quotes_and_ident_boundaries() {
      let css = r#"
:root {
   --x: #123456;
   --quoted: "var(--x)";
   --single: 'var(--x)';
   --escaped: "it\'s \"var(--x)\"";
   --ident: foo-var(--x);
   --under: my_var(--x);
   --fallback-paren: var(--missing, "a)b");
   --fallback-then-real: var(--missing, "a)b") var(--x);
   --fallback-quoted-var: var(--missing, "var(--x)");
   --mixed: "var(--x)" var(--x) foo-var(--x);
}
"#;
      let parsed = parse_theme_css(css, ThemeMode::Dark);
      let get = |k: &str| parsed.raw_vars.get(k).map(String::as_str);
      assert_eq!(get("--quoted"), Some("\"var(--x)\""));
      assert_eq!(get("--single"), Some("'var(--x)'"));
      assert_eq!(get("--escaped"), Some("\"it\\'s \\\"var(--x)\\\"\""));
      assert_eq!(get("--ident"), Some("foo-var(--x)"));
      assert_eq!(get("--under"), Some("my_var(--x)"));
      assert_eq!(get("--fallback-paren"), Some("\"a)b\""));
      assert_eq!(get("--fallback-then-real"), Some("\"a)b\" #123456"));
      assert_eq!(get("--fallback-quoted-var"), Some("\"var(--x)\""));
      assert_eq!(get("--mixed"), Some("\"var(--x)\" #123456 foo-var(--x)"));
   }

   #[test]
   fn rejects_font_face_with_non_empty_prelude() {
      let css = r#"
@font-face bogus {
   font-family: "X";
   src: local("Y");
}
"#;
      let sheet = parse_theme_sheet(css, "prelude.theme.css", None, &BTreeMap::new());
      assert!(sheet.dark.font_faces.is_empty());
      assert!(sheet.light.font_faces.is_empty());
      assert_eq!(sheet.dark.elements.problems.len(), 1);
      assert!(
         sheet.dark.elements.problems[0].message.contains("prelude")
            && sheet.dark.elements.problems[0].message.contains("bogus"),
         "{:?}",
         sheet.dark.elements.problems
      );
   }

   #[test]
   fn mutual_cycle_dag_with_many_vars_is_bounded_and_leaks_no_raw_var_calls() {
      let mut css = String::from(":root {\n   --c1: var(--c2);\n   --c2: var(--c1);\n");
      let mut prev = "--c1".to_owned();
      for level in 0..5usize {
         let name = format!("--a{level}");
         css.push_str(&format!("   {name}:"));
         for _ in 0..8 {
            css.push_str(&format!(" var({prev})"));
         }
         css.push_str(";\n");
         prev = name;
      }
      for i in 0..500usize {
         css.push_str(&format!("   --x{i:04}: var({prev});\n"));
      }
      css.push_str("}\n#sidebar-nav { color: var(--x0499); }\n");

      let started = std::time::Instant::now();
      let sheet = parse_theme_sheet(&css, "mutual-cycle.theme.css", None, &BTreeMap::new());
      let elapsed = started.elapsed();
      assert!(
         elapsed < std::time::Duration::from_secs(5),
         "mutual-cycle DAG resolution took too long: {elapsed:?}"
      );
      for (k, v) in &sheet.dark.raw_vars {
         assert!(
            !v.contains("var("),
            "budget exhaustion leaked unexpanded var() into {k}: {v:?}"
         );
      }
   }
}
