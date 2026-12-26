//! The colors of code. Discord picks them for its own theme, and the box behind
//! them lets the chat through, so on a light color in the dark theme they are
//! white on white.

use std::collections::BTreeMap;

use crate::color::{
   Color,
   readable_on,
   wants_dark_text,
};

const RED: f64 = 356.0;
const ORANGE: f64 = 28.0;
const GREEN: f64 = 135.0;
const TEAL: f64 = 178.0;
const BLUE: f64 = 208.0;
const INDIGO: f64 = 236.0;

const HUES: [(&str, f64); 19] = [
   ("text-code-addition", GREEN),
   ("text-code-attribute", BLUE),
   ("text-code-builtin", ORANGE),
   ("text-code-bullet", ORANGE),
   ("text-code-decorator", ORANGE),
   ("text-code-deletion", RED),
   ("text-code-error", RED),
   ("text-code-escape", ORANGE),
   ("text-code-keyword", RED),
   ("text-code-link", BLUE),
   ("text-code-namespace", TEAL),
   ("text-code-number", BLUE),
   ("text-code-property", BLUE),
   ("text-code-regexp", GREEN),
   ("text-code-section", INDIGO),
   ("text-code-string", GREEN),
   ("text-code-tag", TEAL),
   ("text-code-title", INDIGO),
   ("text-code-type", TEAL),
];

/// Every color Discord has for code, readable on the surfaces of `palette`.
pub(crate) fn code_colors(palette: &BTreeMap<String, Color>) -> Vec<(&'static str, Color)> {
   let bgs = [
      "background-base-low",
      "background-base-lower",
      "background-surface-higher",
      "background-mod-normal",
   ]
   .map(|name| palette[name]);
   let is_light = wants_dark_text(bgs[0]);
   let light = if is_light { 36.0 } else { 72.0 };
   let plain = palette["text-default"];
   let mut colors = vec![
      ("text-code", plain),
      ("text-code-comment", palette["text-muted"]),
      ("text-code-operator", plain),
      ("text-code-variable", plain),
   ];
   colors
      .extend(HUES.map(|(name, hue)| (name, readable_on(&bgs, is_light, hue, 70.0, light, 4.5))));
   colors
}
