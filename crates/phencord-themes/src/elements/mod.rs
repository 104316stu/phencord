//! Sunbird-compatible element rules compiler, limits enforcement, and runtime
//! matcher.

mod images;
mod matcher;
mod props;
mod rule_index;
mod selector;
#[cfg(test)] mod tests;

use std::{
   collections::{
      BTreeMap,
      HashMap,
   },
   fmt,
};

pub use images::{
   resolve_pseudo_image_path,
   validate_pseudo_image_rel,
};
pub use matcher::{
   MatchedDivStyles,
   PathNode,
   selector_matches,
};
use matcher::{
   match_div_rules,
   match_glyph_color,
   match_icon_color,
   match_layout_leaf_style,
   match_part_style,
   match_text_color,
};
use phencord_common::PhencordPaths;
use props::apply_declaration;
pub use props::{
   AlignVal,
   CornerRadii,
   EdgeLengths,
   ElementStyle,
   FlexDir,
   FlexWrapVal,
   JustifyVal,
   LengthVal,
   MAX_CONTENT_BYTES,
   ObjectFitVal,
   OverflowVal,
   PositionVal,
   PseudoEffect,
};
use rule_index::RuleIndex;
pub use selector::{
   ChildPos,
   Combinator,
   IdPattern,
   MAX_SELECTOR_BYTES,
   MAX_SELECTOR_SEGMENTS,
   Negation,
   RuleTarget,
   Segment,
   SegmentKind,
   Selector,
   TokenScope,
   classify_token_selector,
   parse_selector,
   split_selector_list,
};
use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   color::Color,
   read::{
      BlockItem,
      Decl,
      Statement,
   },
};

/// Maximum compiled rules per mode (including derived `color` rules).
pub const MAX_RULES_PER_MODE: usize = 4096;
/// Maximum accepted declarations across all rules in one mode.
pub const MAX_PROPS_PER_MODE: usize = 65536;
/// Maximum reported problems per mode.
pub const MAX_PROBLEMS_PER_MODE: usize = 100;

/// Parse/validation problem reported in the exact spec format
/// `element rules: <file>: line <n>: <why>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElementProblem {
   pub file:    String,
   pub line:    usize,
   pub message: String,
}

impl fmt::Display for ElementProblem {
   fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      write!(
         f,
         "element rules: {}: line {}: {}",
         self.file, self.line, self.message
      )
   }
}

/// One compiled element rule in file order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ElementRule {
   pub selector:               Selector,
   pub style:                  ElementStyle,
   pub file:                   String,
   pub line:                   usize,
   /// `true` when this `RuleTarget::Text` rule was derived from a non-hover
   /// container's `color` declaration (suppressed if `:hover` sets `color`).
   #[serde(default)]
   pub derived_from_container: bool,
}

/// Raw uncompiled element rule block collected from CSS before variable
/// expansion.
#[derive(Clone, Debug)]
pub(crate) struct RawRuleBlock {
   pub(crate) file:     String,
   pub(crate) selector: String,
   pub(crate) line:     usize,
   pub(crate) decls:    Vec<Decl>,
}

/// Compiled element rules for one theme mode (`Dark` or `Light`), indexed for
/// fast runtime matching.
#[derive(Clone, Debug, Default)]
pub struct ElementRules {
   pub rules:          Vec<ElementRule>,
   pub problems:       Vec<ElementProblem>,
   container_index:    RuleIndex,
   hover_index:        RuleIndex,
   before_index:       RuleIndex,
   after_index:        RuleIndex,
   has_before_content: bool,
   has_after_content:  bool,
   text_index:         RuleIndex,
   svg_index:          RuleIndex,
   node_index:         RuleIndex,
   icon_index:         RuleIndex,
   image_index:        RuleIndex,
   box_index:          RuleIndex,
}

impl ElementRules {
   /// Resolves and validates all `content: url(...)` paths in this rule set
   /// once against `paths`, populating `content_image_path` and updating
   /// `has_before_content` / `has_after_content`.
   pub fn resolve_content_images(&mut self, paths: &PhencordPaths) {
      let mut cache = HashMap::new();
      images::resolve_rules_images(self, paths, &mut cache);
   }

   pub(crate) fn resolve_content_images_with_cache(
      &mut self,
      paths: &PhencordPaths,
      cache: &mut HashMap<String, Option<String>>,
   ) {
      images::resolve_rules_images(self, paths, cache);
   }

   /// Returns `true` when there are zero compiled rules in this mode.
   pub fn is_empty(&self) -> bool {
      self.rules.is_empty()
   }

   /// Returns `true` when at least one rule targets any Phase 1 or Phase 2
   /// surface.
   pub fn has_any_rules(&self) -> bool {
      !self.rules.is_empty()
   }

   /// Returns `true` when at least one `::before` / `::after` rule uses
   /// `-phencord-effect: snow` with a renderable image.
   pub fn has_snow_effect(&self) -> bool {
      self.rules.iter().any(|r| {
         matches!(r.selector.target, RuleTarget::Before | RuleTarget::After)
            && r.style.effect == Some(PseudoEffect::Snow)
            && (r.style.content_image_path.is_some() || !r.style.content_pick_paths.is_empty())
      })
   }

   /// Returns `true` when at least one container, hover, or
   /// `::before`/`::after` rule with `content` needs the `Div` layout hook.
   ///
   /// Returns `false` for `::text`-only themes (which only need
   /// `paint_glyph`); callers driving text colors through `div_layout` +
   /// `text_model` should check `needs_div_hook() || needs_text_hook()`.
   pub fn needs_div_hook(&self) -> bool {
      !self.container_index.is_empty()
         || !self.hover_index.is_empty()
         || self.has_before_content
         || self.has_after_content
   }

   /// Returns `true` when at least one `::text` or container `color` rule needs
   /// the text model hook.
   pub fn needs_text_hook(&self) -> bool {
      !self.text_index.is_empty()
   }

   /// Returns `true` when at least one `::text` or derived container `color`
   /// rule needs the `paint_glyph` hook.
   pub fn needs_paint_glyph_hook(&self) -> bool {
      !self.text_index.is_empty()
   }

   /// Returns `true` when at least one `::icon` or derived non-positional
   /// `svg { color }` rule needs the `paint_svg` hook.
   pub fn needs_paint_svg_hook(&self) -> bool {
      !self.icon_index.is_empty()
   }

   /// Returns `true` when at least one `svg` layout rule needs the `Svg` layout
   /// hook.
   pub fn needs_svg_layout_hook(&self) -> bool {
      !self.svg_index.is_empty()
   }

   /// Returns `true` when at least one `::image` rule needs the `paint_image`
   /// hook.
   pub fn needs_paint_image_hook(&self) -> bool {
      !self.image_index.is_empty()
   }

   /// Returns `true` when at least one `::box` rule needs the `paint_quad`
   /// hook.
   pub fn needs_paint_quad_hook(&self) -> bool {
      !self.box_index.is_empty()
   }

   /// Returns `true` when at least one `node` layout rule needs the layout
   /// engine request hook.
   pub fn needs_node_hook(&self) -> bool {
      !self.node_index.is_empty()
   }

   /// Returns `true` if any `svg` or `node` rule was parsed in this mode.
   pub fn has_svg_or_node_rules(&self) -> bool {
      !self.svg_index.is_empty() || !self.node_index.is_empty()
   }

   /// Returns `true` if any `::icon`, `::image`, or `::box` rule was parsed.
   pub fn has_painted_part_rules(&self) -> bool {
      !self.icon_index.is_empty() || !self.image_index.is_empty() || !self.box_index.is_empty()
   }

   /// Matches container, `:hover`, `::before`, and `::after` rules for a `Div`
   /// at `path`.
   pub fn match_div(&self, path: &[PathNode<'_>]) -> MatchedDivStyles {
      match_div_rules(
         &self.rules,
         &self.container_index,
         &self.hover_index,
         &self.before_index,
         &self.after_index,
         path,
      )
   }

   /// Matches `::text` and inherited container `color` rules for text laid out
   /// inside `path`.
   pub fn match_text_color(&self, path: &[PathNode<'_>]) -> Option<Color> {
      match_text_color(&self.rules, &self.text_index, path)
   }

   /// Matches `::text` and derived container `color` rules for glyph painting,
   /// suppressing derived container rules when a matching `:hover` rule on that
   /// container prefix sets `color`.
   pub fn match_glyph_color(&self, path: &[PathNode<'_>]) -> Option<Color> {
      match_glyph_color(&self.rules, &self.text_index, &self.hover_index, path)
   }

   /// Matches explicit `::icon` and derived non-positional `svg { color }`
   /// rules for `paint_svg`.
   pub fn match_icon_color(&self, path: &[PathNode<'_>]) -> Option<Color> {
      match_icon_color(&self.rules, &self.icon_index, path)
   }

   /// Matches `::image` rules for `paint_image` merged in file order.
   pub fn match_image_style(&self, path: &[PathNode<'_>]) -> Option<ElementStyle> {
      match_part_style(&self.rules, &self.image_index, RuleTarget::Image, path)
   }

   /// Matches `::box` rules for `paint_quad` merged in file order.
   pub fn match_box_style(&self, path: &[PathNode<'_>]) -> Option<ElementStyle> {
      match_part_style(&self.rules, &self.box_index, RuleTarget::Box, path)
   }

   /// Matches `svg` layout rules for a path ending with the target `Svg` leaf.
   pub fn match_svg_layout(&self, path: &[PathNode<'_>]) -> Option<ElementStyle> {
      match_layout_leaf_style(&self.rules, &self.svg_index, RuleTarget::Svg, path)
   }

   /// Matches `node` layout rules for a path ending with the target `node`
   /// leaf.
   pub fn match_node_layout(&self, path: &[PathNode<'_>]) -> Option<ElementStyle> {
      match_layout_leaf_style(&self.rules, &self.node_index, RuleTarget::Node, path)
   }

   fn push_problem(&mut self, file: &str, line: usize, message: impl Into<String>) {
      if self.problems.len() < MAX_PROBLEMS_PER_MODE {
         self.problems.push(ElementProblem {
            file: file.to_owned(),
            line,
            message: message.into(),
         });
      }
   }

   fn push_rule(&mut self, rule: ElementRule) -> bool {
      if self.rules.len() >= MAX_RULES_PER_MODE {
         return false;
      }
      let idx = self.rules.len();
      match rule.selector.target {
         RuleTarget::Container => self.container_index.insert(idx, &rule.selector),
         RuleTarget::ContainerHover => self.hover_index.insert(idx, &rule.selector),
         RuleTarget::Before => {
            if rule.style.has_renderable_content() {
               self.has_before_content = true;
            }
            self.before_index.insert(idx, &rule.selector);
         },
         RuleTarget::After => {
            if rule.style.has_renderable_content() {
               self.has_after_content = true;
            }
            self.after_index.insert(idx, &rule.selector);
         },
         RuleTarget::Text => self.text_index.insert(idx, &rule.selector),
         RuleTarget::Svg => self.svg_index.insert_layout_leaf(idx, &rule.selector),
         RuleTarget::Node => self.node_index.insert_layout_leaf(idx, &rule.selector),
         RuleTarget::Icon => self.icon_index.insert_icon(idx, &rule.selector),
         RuleTarget::Image => self.image_index.insert(idx, &rule.selector),
         RuleTarget::Box => self.box_index.insert(idx, &rule.selector),
      }
      self.rules.push(rule);
      true
   }
}

/// Compiles collected raw element rule blocks and early at-rule problems for a
/// single mode against `resolved_vars`.
pub(crate) fn compile_element_rules(
   raw_blocks: &[RawRuleBlock],
   early_problems: &[ElementProblem],
   resolved_vars: &BTreeMap<String, String>,
) -> ElementRules {
   let mut out = ElementRules::default();
   for p in early_problems {
      out.push_problem(&p.file, p.line, p.message.clone());
   }

   let mut total_props = 0usize;
   let mut props_limit_reported = false;
   let mut rules_limit_reported = false;

   for block in raw_blocks {
      let parts = split_selector_list(&block.selector);
      let mut parsed_selectors = Vec::with_capacity(parts.len());
      let mut selector_failed = false;

      for part in parts {
         if part.is_empty() {
            out.push_problem(&block.file, block.line, "empty selector in selector list");
            selector_failed = true;
            continue;
         }
         match parse_selector(part) {
            Ok(sel) => parsed_selectors.push(sel),
            Err(why) => {
               out.push_problem(&block.file, block.line, why);
               selector_failed = true;
            },
         }
      }

      if selector_failed || parsed_selectors.is_empty() {
         continue;
      }

      for sel in parsed_selectors {
         let mut style = ElementStyle::default();
         for decl in &block.decls {
            if decl.name.starts_with("--") {
               continue;
            }
            if total_props >= MAX_PROPS_PER_MODE {
               if !props_limit_reported {
                  props_limit_reported = true;
                  out.push_problem(
                     &block.file,
                     decl.line,
                     format!("exceeded {MAX_PROPS_PER_MODE} property limit"),
                  );
               }
               break;
            }
            match apply_declaration(
               sel.target,
               &decl.name,
               &decl.value,
               resolved_vars,
               &mut style,
            ) {
               Ok(()) => total_props += 1,
               Err(why) => out.push_problem(&block.file, decl.line, why),
            }
         }

         if style.effect.is_some() && style.content_image.is_none() {
            out.push_problem(
               &block.file,
               block.line,
               "-phencord-effect requires content: url(...) in the same rule",
            );
            style.effect = None;
         }
         if !style.content_picks.is_empty() && style.content_image.is_none() {
            out.push_problem(
               &block.file,
               block.line,
               "-phencord-pick requires content: url(...) in the same rule",
            );
            style.content_picks.clear();
            style.content_pick_paths.clear();
         }

         if style.is_empty() {
            continue;
         }

         let derive_text_color = if sel.target == RuleTarget::Container && !sel.has_child_position()
         {
            style.color
         } else {
            None
         };
         let derive_icon_color = if sel.target == RuleTarget::Svg && !sel.has_child_position() {
            style.color
         } else {
            None
         };

         if !out.push_rule(ElementRule {
            selector: sel.clone(),
            style,
            file: block.file.clone(),
            line: block.line,
            derived_from_container: false,
         }) {
            if !rules_limit_reported {
               rules_limit_reported = true;
               out.push_problem(
                  &block.file,
                  block.line,
                  format!("exceeded {MAX_RULES_PER_MODE} rule limit"),
               );
            }
            break;
         }

         // Per spec, `color` on a non-hover container also propagates to text
         // painted inside it (counting as one derived rule toward the 4096
         // cap).
         if let Some(col) = derive_text_color {
            let derived_sel = Selector {
               segments: sel.segments.clone(),
               target:   RuleTarget::Text,
            };
            let derived_style = ElementStyle {
               color: Some(col),
               ..Default::default()
            };
            if !out.push_rule(ElementRule {
               selector:               derived_sel,
               style:                  derived_style,
               file:                   block.file.clone(),
               line:                   block.line,
               derived_from_container: true,
            }) && !rules_limit_reported
            {
               rules_limit_reported = true;
               out.push_problem(
                  &block.file,
                  block.line,
                  format!("exceeded {MAX_RULES_PER_MODE} rule limit"),
               );
               break;
            }
         }

         if let Some(col) = derive_icon_color {
            let derived_sel = Selector {
               segments: sel.segments,
               target:   RuleTarget::Icon,
            };
            let derived_style = ElementStyle {
               color: Some(col),
               ..Default::default()
            };
            if !out.push_rule(ElementRule {
               selector:               derived_sel,
               style:                  derived_style,
               file:                   block.file.clone(),
               line:                   block.line,
               derived_from_container: false,
            }) {
               if !rules_limit_reported {
                  rules_limit_reported = true;
                  out.push_problem(
                     &block.file,
                     block.line,
                     format!("exceeded {MAX_RULES_PER_MODE} rule limit"),
                  );
               }
               break;
            }
         }
      }
   }

   out
}

/// Validates a `@media` prelude, returning `Some(dark_bool)` for
/// `(prefers-color-scheme: dark|light)` or `Err(reason)` for unsupported media
/// queries.
pub(crate) fn parse_prefers_color_scheme_media(prelude: &str) -> Result<bool, String> {
   let trimmed = prelude.trim();
   let inner = trimmed
      .strip_prefix('(')
      .and_then(|s| s.strip_suffix(')'))
      .ok_or_else(|| {
         format!("unsupported @media '{trimmed}' (only prefers-color-scheme is supported)")
      })?;
   if inner.contains('(') || inner.contains(')') {
      return Err(format!(
         "unsupported compound @media '{trimmed}' (only prefers-color-scheme is supported)"
      ));
   }
   let Some((feature, value)) = inner.split_once(':') else {
      return Err(format!("unsupported @media '{trimmed}'"));
   };
   if !feature.trim().eq_ignore_ascii_case("prefers-color-scheme") {
      return Err(format!(
         "unsupported @media feature '{}' (only prefers-color-scheme is supported)",
         feature.trim()
      ));
   }
   match value.trim().to_ascii_lowercase().as_str() {
      "dark" => Ok(true),
      "light" => Ok(false),
      other => Err(format!("invalid prefers-color-scheme value '{other}'")),
   }
}

/// Helper for collecting plain declarations inside an element rule block
/// (ignoring nested rules inside an element rule with a warning).
pub(crate) fn split_rule_items(
   items: &[BlockItem],
   file: &str,
   problems: &mut Vec<ElementProblem>,
) -> Vec<Decl> {
   let mut decls = Vec::new();
   for item in items {
      match item {
         BlockItem::Decl(d) => decls.push(d.clone()),
         BlockItem::Stmt(Statement::Rule { line, .. } | Statement::AtRule { line, .. }) => {
            if problems.len() < MAX_PROBLEMS_PER_MODE {
               problems.push(ElementProblem {
                  file:    file.to_owned(),
                  line:    *line,
                  message: "nested rules inside element rules are not supported".to_owned(),
               });
            }
         },
      }
   }
   decls
}
