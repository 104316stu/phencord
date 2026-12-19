//! CSS selector grammar and AST for Sunbird-compatible Discord Phoenix element
//! rules.

mod parse;

use parse::{
   parse_segment,
   tokenize_combinators,
};
use serde::{
   Deserialize,
   Serialize,
};

/// Maximum UTF-8 byte length of a single selector.
pub const MAX_SELECTOR_BYTES: usize = 1024;
/// Maximum number of compound segments in a single selector.
pub const MAX_SELECTOR_SEGMENTS: usize = 32;

/// Which part of a matched element a rule styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RuleTarget {
   Container,
   ContainerHover,
   Svg,
   Node,
   Text,
   Icon,
   Image,
   Box,
   Before,
   After,
}

impl RuleTarget {
   /// Returns `true` for pseudo-elements that paint inside a container and must
   /// be matched by element names alone (no `:nth-child`).
   pub const fn is_painted_part(self) -> bool {
      matches!(self, Self::Text | Self::Icon | Self::Image | Self::Box)
   }

   /// Returns `true` for injected `::before` / `::after` containers.
   pub const fn is_pseudo_container(self) -> bool {
      matches!(self, Self::Before | Self::After)
   }
}

/// Combinator linking two adjacent segments in a selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Combinator {
   /// Whitespace: matches any ancestor.
   Descendant,
   /// `>`: matches the immediate parent level.
   Child,
}

/// Wildcard-capable ID pattern (`#sidebar-nav`, `#chat-row-*`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdPattern {
   pub raw: String,
}

impl IdPattern {
   pub fn new(raw: String) -> Self {
      Self { raw }
   }

   pub fn is_exact(&self) -> bool {
      !self.raw.contains('*')
   }

   /// Matches `name` against this pattern where `*` matches any run of zero or
   /// more characters.
   pub fn matches(&self, name: &str) -> bool {
      if self.is_exact() {
         return self.raw == name;
      }
      glob_match(self.raw.as_bytes(), name.as_bytes())
   }
}

fn glob_match(pat: &[u8], text: &[u8]) -> bool {
   let (mut pi, mut ti) = (0usize, 0usize);
   let (mut star_p, mut star_t) = (None, 0usize);
   while ti < text.len() {
      if pi < pat.len() && pat[pi] == b'*' {
         star_p = Some(pi);
         pi += 1;
         star_t = ti;
      } else if pi < pat.len() && pat[pi] == text[ti] {
         pi += 1;
         ti += 1;
      } else if let Some(sp) = star_p {
         pi = sp + 1;
         star_t += 1;
         ti = star_t;
      } else {
         return false;
      }
   }
   while pi < pat.len() && pat[pi] == b'*' {
      pi += 1;
   }
   pi == pat.len()
}

/// Structural child-position predicate (`:first-child`, `:nth-child(...)`,
/// `:nth-last-child(...)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChildPos {
   Nth(u32),
   NthOdd,
   NthEven,
   NthLast(u32),
   NthLastOdd,
   NthLastEven,
}

impl ChildPos {
   pub fn matches(self, index_1based: Option<u32>, total_children: Option<u32>) -> bool {
      let Some(idx) = index_1based.filter(|&i| i >= 1) else {
         return false;
      };
      match self {
         Self::Nth(n) => idx == n,
         Self::NthOdd => idx % 2 == 1,
         Self::NthEven => idx % 2 == 0,
         Self::NthLast(n) => total_children.is_some_and(|tot| tot >= idx && (tot - idx + 1) == n),
         Self::NthLastOdd => {
            total_children.is_some_and(|tot| tot >= idx && (tot - idx + 1) % 2 == 1)
         },
         Self::NthLastEven => {
            total_children.is_some_and(|tot| tot >= idx && (tot - idx + 1) % 2 == 0)
         },
      }
   }
}

/// Negated predicate inside `:not(...)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Negation {
   Id(IdPattern),
   HasId,
   ChildPos(ChildPos),
}

/// Primary selector atom for a single path level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SegmentKind {
   Id(IdPattern),
   /// `*` matching any element level inside a compound path.
   Any,
   /// `div` (optional `has_id` constraint from `[id]` or `:not([id])`).
   Div {
      has_id: Option<bool>,
   },
   /// Component type name (`Avatar` or
   /// `mana_gpui::components::avatar::Avatar`).
   TypeName(String),
   Svg,
   Node,
}

/// One level of a parsed element selector.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
   pub kind:       SegmentKind,
   pub positions:  Vec<ChildPos>,
   pub negations:  Vec<Negation>,
   /// Combinator connecting the previous segment to this one (`None` for the
   /// first segment).
   pub combinator: Option<Combinator>,
}

/// Fully validated element selector.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selector {
   pub segments: Vec<Segment>,
   pub target:   RuleTarget,
}

impl Selector {
   /// Returns `true` when any segment constrains child position (`:nth-child` /
   /// `:first-child` / `:last-child` / `:nth-last-child`).
   pub fn has_child_position(&self) -> bool {
      self.segments.iter().any(|s| {
         !s.positions.is_empty()
            || s
               .negations
               .iter()
               .any(|n| matches!(n, Negation::ChildPos(_)))
      })
   }
}

/// Classifies a selector that belongs to the token/mode variable reader rather
/// than element rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenScope {
   Root,
   Dark,
   Light,
}

/// Checks whether a single selector atom is a token/mode-scope selector
/// (`:root`, `html`, `body`, `*`, `#app-mount`, `.visual-refresh`,
/// `.theme-dark`, `.theme-light`, and Discord visual-refresh combinations).
pub fn classify_token_selector(sel: &str) -> Option<TokenScope> {
   let normalized = sel
      .split_ascii_whitespace()
      .collect::<Vec<_>>()
      .join(" ")
      .to_ascii_lowercase();
   match normalized.as_str() {
      ":root" | "html" | "body" | "*" | "#app-mount" | ".visual-refresh" => Some(TokenScope::Root),
      ".theme-dark"
      | ".theme-darker"
      | ".theme-midnight"
      | ":root.theme-dark"
      | ".visual-refresh.theme-dark"
      | ".visual-refresh .theme-dark"
      | ".visual-refresh.theme-darker"
      | ".visual-refresh .theme-darker"
      | ".visual-refresh.theme-midnight"
      | ".visual-refresh .theme-midnight" => Some(TokenScope::Dark),
      ".theme-light"
      | ":root.theme-light"
      | ".visual-refresh.theme-light"
      | ".visual-refresh .theme-light" => Some(TokenScope::Light),
      _ => None,
   }
}

/// Splits a comma-separated selector list respecting `(...)` and `[...]`.
pub fn split_selector_list(input: &str) -> Vec<&str> {
   let mut out = Vec::new();
   let mut paren = 0usize;
   let mut bracket = 0usize;
   let mut start = 0usize;
   for (idx, b) in input.bytes().enumerate() {
      match b {
         b'(' => paren += 1,
         b')' => paren = paren.saturating_sub(1),
         b'[' => bracket += 1,
         b']' => bracket = bracket.saturating_sub(1),
         b',' if paren == 0 && bracket == 0 => {
            out.push(input[start..idx].trim());
            start = idx + 1;
         },
         _ => {},
      }
   }
   out.push(input[start..].trim());
   out
}

/// Parses a single element selector (already split on top-level `,`).
pub fn parse_selector(raw: &str) -> Result<Selector, String> {
   let trimmed = raw.trim();
   if trimmed.is_empty() {
      return Err("empty selector".to_owned());
   }
   if trimmed.len() > MAX_SELECTOR_BYTES {
      return Err(format!(
         "selector exceeds {MAX_SELECTOR_BYTES} byte limit ({} bytes)",
         trimmed.len()
      ));
   }
   if classify_token_selector(trimmed).is_some() {
      return Err(format!(
         "'{trimmed}' is a token-scope selector, not an element rule"
      ));
   }

   let tokens = tokenize_combinators(trimmed)?;
   if tokens.is_empty() {
      return Err("empty selector".to_owned());
   }
   if tokens.len() > MAX_SELECTOR_SEGMENTS {
      return Err(format!(
         "selector exceeds {MAX_SELECTOR_SEGMENTS} segment limit ({} segments)",
         tokens.len()
      ));
   }

   let last_idx = tokens.len() - 1;
   let mut segments = Vec::with_capacity(tokens.len());
   let mut target = RuleTarget::Container;

   for (idx, (comb, part)) in tokens.into_iter().enumerate() {
      let is_last = idx == last_idx;
      let (seg, tail_target) = parse_segment(part, comb, is_last)?;
      if is_last {
         target = tail_target;
      }
      segments.push(seg);
   }

   let sel = Selector { segments, target };
   if target.is_painted_part() && sel.has_child_position() {
      return Err(
         "painted pseudo-elements (::text, ::icon, ::image, ::box) cannot use child-position pseudo-classes"
            .to_owned(),
      );
   }
   Ok(sel)
}
