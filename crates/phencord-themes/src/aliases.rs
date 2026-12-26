//! Palette alias expansion mapping Sunbird, Vencord, and BetterDiscord CSS
//! custom properties onto Discord Phoenix `SemanticColors` token families,
//! aware of dark vs light mode lightness direction and WCAG contrast.

use std::collections::BTreeMap;

use crate::{
   color::{
      Color,
      parse_css_color,
   },
   css::ThemeMode,
};

/// Non-color control variables that must never be passed as Mana color tokens.
pub(crate) fn is_control_var(name: &str) -> bool {
   name == "--radius-scale" || name.starts_with("--phencord-") || name.starts_with("--param-")
}

/// High-level palette shorthand variables that expand into Mana semantic
/// families instead of targeting a literal Mana token of the same name.
fn is_shorthand_only(name: &str) -> bool {
   matches!(
      name,
      "--bg-1"
         | "--bg-2"
         | "--bg-3"
         | "--bg-4"
         | "--bg-tertiary"
         | "--bg-secondary"
         | "--bg-primary"
         | "--bg-elevated"
         | "--accent"
         | "--accent-color"
         | "--accent-1"
         | "--accent-2"
         | "--ui-border-color"
         | "--text-1"
         | "--text-2"
         | "--text-3"
         | "--text-4"
   )
}

fn pick_color(vars: &BTreeMap<String, String>, keys: &[&str]) -> Option<Color> {
   keys.iter().find_map(|k| parse_css_color(vars.get(*k)?))
}

fn set_many(tokens: &mut BTreeMap<String, Color>, names: &[&str], color: Color) {
   for &name in names {
      tokens.insert(name.to_owned(), color);
   }
}

fn expand_surfaces(
   vars: &BTreeMap<String, String>,
   mode: ThemeMode,
   tokens: &mut BTreeMap<String, Color>,
) {
   // Step direction when deriving missing elevation levels: dark themes step
   // lighter upward, light themes step slightly darker for contrast.
   let dir = match mode {
      ThemeMode::Dark => 1.0_f32,
      ThemeMode::Light => -1.0_f32,
   };

   let tertiary = pick_color(vars, &[
      "--bg-tertiary",
      "--background-tertiary",
      "--bg-base-tertiary",
      "--background-secondary-alt",
      "--bg-1",
   ]);
   let secondary = pick_color(vars, &[
      "--bg-secondary",
      "--background-secondary",
      "--bg-base-secondary",
      "--bg-2",
   ]);
   let primary = pick_color(vars, &[
      "--bg-primary",
      "--background-primary",
      "--bg-base-primary",
      "--bg-overlay-2",
      "--bg-3",
   ]);
   let elevated = pick_color(vars, &[
      "--bg-elevated",
      "--background-floating",
      "--bg-surface-overlay",
      "--bg-4",
   ]);

   if let Some(c) = tertiary {
      set_many(
         tokens,
         &[
            "background-base-lowest",
            "bg-base-tertiary",
            "background-tertiary",
            "background-secondary-alt",
            "background-surface-lowest",
         ],
         c,
      );
   }

   if let Some(c) = secondary {
      set_many(
         tokens,
         &[
            "background-base-lower",
            "bg-base-secondary",
            "background-secondary",
            "background-surface-lower",
            "card-background-default",
            "modal-footer-background",
         ],
         c,
      );
   }

   if let Some(c) = primary {
      set_many(
         tokens,
         &[
            "background-base-low",
            "bg-base-primary",
            "background-primary",
            "chat-background-default",
            "background-surface-high",
            "modal-background",
            "input-background",
            "channeltextarea-background",
         ],
         c,
      );
      if elevated.is_none() {
         let derived = c.shift_lightness(0.04 * dir);
         set_many(
            tokens,
            &["background-surface-higher", "background-surface-highest"],
            derived,
         );
      }
      if pick_color(vars, &["--background-modifier-hover"]).is_none() {
         let hover = c.shift_lightness(0.05 * dir);
         tokens.insert("background-mod-subtle".to_owned(), hover.with_alpha(c.a));
      }
      if pick_color(vars, &[
         "--background-modifier-active",
         "--background-modifier-selected",
      ])
      .is_none()
      {
         let active = c.shift_lightness(0.09 * dir);
         tokens.insert("background-mod-normal".to_owned(), active.with_alpha(c.a));
      }
   }

   if let Some(c) = elevated {
      set_many(
         tokens,
         &[
            "background-surface-higher",
            "background-surface-highest",
            "background-floating",
            "bg-surface-overlay",
         ],
         c,
      );
   }

   if let Some(c) = pick_color(vars, &[
      "--channeltextarea-background",
      "--input-background",
   ]) {
      set_many(
         tokens,
         &[
            "background-surface-high",
            "channeltextarea-background",
            "input-background",
         ],
         c,
      );
   }
   if let Some(c) = pick_color(vars, &["--background-modifier-hover"]) {
      set_many(
         tokens,
         &["background-mod-subtle", "background-modifier-hover"],
         c,
      );
   }
   if let Some(c) = pick_color(vars, &[
      "--background-modifier-active",
      "--background-modifier-selected",
   ]) {
      set_many(
         tokens,
         &["background-mod-normal", "background-modifier-selected"],
         c,
      );
   }
}

fn expand_text(vars: &BTreeMap<String, String>, tokens: &mut BTreeMap<String, Color>) {
   if let Some(c) = pick_color(vars, &["--text-1", "--header-primary"]) {
      set_many(
         tokens,
         &[
            "text-strong",
            "header-primary",
            "interactive-text-active",
            "icon-strong",
         ],
         c,
      );
   }
   if let Some(c) = pick_color(vars, &[
      "--text-2",
      "--text-normal",
      "--text-primary",
      "--header-secondary",
   ]) {
      set_many(
         tokens,
         &[
            "text-default",
            "text-primary",
            "text-normal",
            "header-secondary",
            "interactive-text-default",
            "channels-default",
         ],
         c,
      );
   }
   if let Some(c) = pick_color(vars, &["--text-3", "--text-muted"]) {
      set_many(tokens, &["text-muted", "text-subtle", "icon-muted"], c);
   }
   if let Some(c) = pick_color(vars, &["--text-4", "--interactive-muted"]) {
      set_many(tokens, &["interactive-muted"], c);
   }
   if let Some(c) = pick_color(vars, &["--interactive-normal"]) {
      set_many(
         tokens,
         &[
            "icon-default",
            "interactive-normal",
            "interactive-text-default",
         ],
         c,
      );
   }
   if let Some(c) = pick_color(vars, &["--interactive-hover", "--interactive-active"]) {
      set_many(
         tokens,
         &[
            "icon-strong",
            "interactive-active",
            "interactive-text-hover",
            "interactive-text-active",
         ],
         c,
      );
   }
}

/// What Discord fills with its own blue to say that it is on, chosen or done.
const CHOSEN: &[&str] = &[
   "switch-background-selected-default",
   "radio-background-selected-default",
   "checkbox-background-selected-default",
   "slider-indicator-background",
   "progressbar-indicator-background",
   "input-border-active",
   "reaction-border-reacted-default",
   "reaction-text-reacted-default",
   "togglebutton-border-selected",
   "chat-input-send-button-active-background",
   "switch-thumb-icon-active",
];
const CHOSEN_UNDER_THE_MOUSE: &[&str] = &[
   "switch-background-selected-hover",
   "switch-background-active",
   "radio-background-selected-hover",
   "radio-background-active",
   "checkbox-background-selected-hover",
   "checkbox-background-active",
];
/// The same blue, but one can see through it.
const TINTED: &[&str] = &[
   "reaction-background-reacted-default",
   "reaction-background-reacted-hover",
   "togglebutton-background-selected",
   "togglebutton-background-selected-hover",
];
/// Words and signs on all of these. Discord has them in white, which nobody can
/// read on a light accent.
const ON_ACCENT: &[&str] = &[
   "control-primary-text-default",
   "control-primary-text-hover",
   "control-primary-text-active",
   "control-primary-icon-default",
   "control-primary-icon-hover",
   "control-primary-icon-active",
   "switch-thumb-background-selected-default",
   "checkbox-icon-active",
   "radio-thumb-background-active",
   "chat-input-send-button-icon-active-tint",
];

fn expand_accents_and_borders(
   vars: &BTreeMap<String, String>,
   mode: ThemeMode,
   tokens: &mut BTreeMap<String, Color>,
) {
   let dir = match mode {
      ThemeMode::Dark => 1.0_f32,
      ThemeMode::Light => -1.0_f32,
   };

   if let Some(accent) = pick_color(vars, &[
      "--accent-color",
      "--accent",
      "--accent-1",
      "--brand-500",
      "--brand-experiment",
      "--background-accent",
   ]) {
      set_many(
         tokens,
         &[
            "background-brand",
            "background-accent",
            "brand-500",
            "text-brand",
            "text-link",
            "border-brand",
            "control-primary-background-default",
            "control-brand-foreground",
         ],
         accent,
      );
      set_many(tokens, CHOSEN, accent);
      set_many(tokens, TINTED, accent.with_alpha(0x3D));
      let hover =
         pick_color(vars, &["--accent-2"]).unwrap_or_else(|| accent.shift_lightness(0.06 * dir));
      set_many(
         tokens,
         &[
            "control-primary-background-hover",
            "control-primary-background-active",
            "background-brand-hover",
         ],
         hover,
      );
      set_many(tokens, CHOSEN_UNDER_THE_MOUSE, hover);
      set_many(tokens, ON_ACCENT, accent.contrasting_foreground());
   } else if let Some(accent2) = pick_color(vars, &["--accent-2"]) {
      set_many(
         tokens,
         &[
            "control-primary-background-hover",
            "control-primary-background-active",
            "background-brand-hover",
         ],
         accent2,
      );
   }

   if let Some(border) = pick_color(vars, &["--ui-border-color", "--background-modifier-accent"]) {
      set_many(
         tokens,
         &[
            "border-subtle",
            "border-muted",
            "border-normal",
            "border-strong",
            "background-modifier-accent",
         ],
         border,
      );
   }
}

/// Expands all resolved CSS custom properties for `mode` into Discord Phoenix
/// `SemanticColors` tokens. Explicit direct Mana token names always take
/// precedence over shorthand palette aliases.
pub fn expand_semantic_colors(
   resolved_vars: &BTreeMap<String, String>,
   mode: ThemeMode,
) -> BTreeMap<String, Color> {
   let mut tokens = BTreeMap::new();
   expand_surfaces(resolved_vars, mode, &mut tokens);
   expand_text(resolved_vars, &mut tokens);
   expand_accents_and_borders(resolved_vars, mode, &mut tokens);

   // Direct Mana token names win over expanded aliases so explicit overrides
   // (e.g. `--background-base-low` alongside `--bg-3`) are never clobbered.
   for (k, v) in resolved_vars {
      if is_control_var(k) || is_shorthand_only(k) {
         continue;
      }
      let Some(color) = parse_css_color(v) else {
         continue;
      };
      let stripped = k.strip_prefix("--").unwrap_or(k);
      if !stripped.is_empty() {
         tokens.insert(stripped.to_owned(), color);
      }
   }
   tokens
}

/// Maps a single CSS custom property name onto Discord Phoenix `SemanticColors`
/// token names (kept for callers mapping individual variable names).
pub fn map_var_to_phoenix_tokens(var_name: &str) -> Vec<String> {
   if is_control_var(var_name) {
      return Vec::new();
   }
   let stripped = var_name.strip_prefix("--").unwrap_or(var_name);
   let mapped: &[&str] = match stripped {
      "background-primary" | "bg-base-primary" | "bg-overlay-2" | "bg-primary" | "bg-3" => {
         &[
            "background-base-low",
            "bg-base-primary",
            "background-primary",
            "chat-background-default",
         ]
      },
      "background-secondary" | "bg-base-secondary" | "bg-secondary" | "bg-2" => {
         &[
            "background-base-lower",
            "bg-base-secondary",
            "background-secondary",
            "card-background-default",
         ]
      },
      "background-secondary-alt"
      | "background-tertiary"
      | "bg-base-tertiary"
      | "bg-tertiary"
      | "bg-1" => {
         &[
            "background-base-lowest",
            "bg-base-tertiary",
            "background-tertiary",
         ]
      },
      "background-floating" | "bg-surface-overlay" | "bg-elevated" | "bg-4" => {
         &[
            "background-surface-higher",
            "background-surface-highest",
            "background-floating",
         ]
      },
      "channeltextarea-background" | "input-background" => {
         &[
            "background-surface-high",
            "channeltextarea-background",
            "input-background",
         ]
      },
      "background-modifier-hover" => &["background-mod-subtle", "background-modifier-hover"],
      "background-modifier-active" | "background-modifier-selected" => {
         &["background-mod-normal", "background-modifier-selected"]
      },
      "text-normal" | "text-primary" | "text-2" => &["text-default", "text-primary", "text-normal"],
      "text-muted" | "text-3" => &["text-muted", "text-subtle"],
      "text-4" | "interactive-muted" => &["interactive-muted"],
      "header-primary" | "text-1" => &["text-strong", "header-primary"],
      "header-secondary" => &["text-default", "header-secondary"],
      "brand-500" | "brand-experiment" | "background-accent" | "accent" | "accent-color"
      | "accent-1" => {
         &[
            "background-brand",
            "background-accent",
            "brand-500",
            "text-brand",
            "text-link",
         ]
      },
      "accent-2" => &["control-primary-background-hover", "background-brand-hover"],
      "ui-border-color" | "background-modifier-accent" => {
         &["border-subtle", "border-normal", "border-strong"]
      },
      "interactive-normal" => &["icon-default", "interactive-normal"],
      "interactive-hover" | "interactive-active" => &["icon-strong", "interactive-active"],
      _ => return vec![stripped.to_owned()],
   };
   mapped.iter().map(|s| (*s).to_owned()).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   fn colors(vars: &[(&str, &str)], mode: ThemeMode) -> BTreeMap<String, Color> {
      let vars = vars
         .iter()
         .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
         .collect();
      expand_semantic_colors(&vars, mode)
   }

   #[test]
   fn whatever_is_chosen_has_the_accent_and_can_be_read() {
      for (hex, mode) in [("#f2b84b", ThemeMode::Dark), ("#bd352a", ThemeMode::Light)] {
         let accent = parse_css_color(hex).expect("color");
         let tokens = colors(&[("--accent", hex)], mode);
         for name in CHOSEN {
            assert_eq!(tokens[*name], accent, "{name}");
         }
         for name in TINTED {
            assert_eq!(tokens[*name], accent.with_alpha(0x3D), "{name}");
         }
         for on in ON_ACCENT {
            for under in ["control-primary-background-default"]
               .iter()
               .chain(CHOSEN_UNDER_THE_MOUSE)
            {
               let contrast = tokens[*on].contrast_ratio(tokens[*under]);
               assert!(contrast >= 4.0, "{hex}: {on} on {under} is {contrast}");
            }
         }
      }
   }

   #[test]
   fn a_theme_can_name_these_colors_itself() {
      let tokens = colors(
         &[
            ("--accent", "#f2b84b"),
            ("--switch-background-selected-default", "#00ff00"),
         ],
         ThemeMode::Dark,
      );
      assert_eq!(
         tokens["switch-background-selected-default"],
         Color::rgba(0, 255, 0, 255)
      );
      assert_eq!(
         tokens["radio-background-selected-default"],
         tokens["text-brand"]
      );
   }

   #[test]
   fn without_an_accent_they_stay_as_they_are_in_discord() {
      let tokens = colors(&[("--background-primary", "#101010")], ThemeMode::Dark);
      for name in CHOSEN
         .iter()
         .chain(CHOSEN_UNDER_THE_MOUSE)
         .chain(TINTED)
         .chain(ON_ACCENT)
      {
         assert!(!tokens.contains_key(*name), "{name}");
      }
   }
}
