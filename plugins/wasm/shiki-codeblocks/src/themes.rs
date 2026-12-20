//! Built-in 10 Shiki/VSCode dark themes, theme lookup, CSS token generation,
//! and panel snapshot model.

use serde::Serialize;

/// Concrete color palette emitted as `:root` CSS tokens and panel snapshots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemePalette {
   pub id:           String,
   pub name:         String,
   pub is_custom:    bool,
   pub bg:           [u8; 3],
   pub fg:           [u8; 3],
   pub keyword:      [u8; 3],
   pub control_flow: [u8; 3],
   pub type_name:    [u8; 3],
   pub function:     [u8; 3],
   pub string:       [u8; 3],
   pub number:       [u8; 3],
   pub comment:      [u8; 3],
   pub operator:     [u8; 3],
   pub property:     [u8; 3],
   pub constant:     [u8; 3],
   pub tag:          [u8; 3],
   pub diff_add:     [u8; 3],
   pub diff_del:     [u8; 3],
}

#[derive(Clone, Copy, Debug)]
struct BuiltinTheme {
   id:           &'static str,
   name:         &'static str,
   bg:           [u8; 3],
   fg:           [u8; 3],
   keyword:      [u8; 3],
   control_flow: [u8; 3],
   type_name:    [u8; 3],
   function:     [u8; 3],
   string:       [u8; 3],
   number:       [u8; 3],
   comment:      [u8; 3],
   operator:     [u8; 3],
   property:     [u8; 3],
   constant:     [u8; 3],
   tag:          [u8; 3],
   diff_add:     [u8; 3],
   diff_del:     [u8; 3],
}

impl BuiltinTheme {
   fn to_palette(self) -> ThemePalette {
      ThemePalette {
         id:           self.id.to_owned(),
         name:         self.name.to_owned(),
         is_custom:    false,
         bg:           self.bg,
         fg:           self.fg,
         keyword:      self.keyword,
         control_flow: self.control_flow,
         type_name:    self.type_name,
         function:     self.function,
         string:       self.string,
         number:       self.number,
         comment:      self.comment,
         operator:     self.operator,
         property:     self.property,
         constant:     self.constant,
         tag:          self.tag,
         diff_add:     self.diff_add,
         diff_del:     self.diff_del,
      }
   }
}

const fn rgb(hex: u32) -> [u8; 3] {
   [
      ((hex >> 16) & 0xFF) as u8,
      ((hex >> 8) & 0xFF) as u8,
      (hex & 0xFF) as u8,
   ]
}

const BUILTIN_THEMES: [BuiltinTheme; 10] = [
   BuiltinTheme {
      id:           "dark-plus",
      name:         "Dark Plus",
      bg:           rgb(0x1E1E1E),
      fg:           rgb(0xD4D4D4),
      keyword:      rgb(0x569CD6),
      control_flow: rgb(0xC586C0),
      type_name:    rgb(0x4EC9B0),
      function:     rgb(0xDCDCAA),
      string:       rgb(0xCE9178),
      number:       rgb(0xB5CEA8),
      comment:      rgb(0x6A9955),
      operator:     rgb(0xD4D4D4),
      property:     rgb(0x9CDCFE),
      constant:     rgb(0x4FC1FF),
      tag:          rgb(0x569CD6),
      diff_add:     rgb(0xB5CEA8),
      diff_del:     rgb(0xF48771),
   },
   BuiltinTheme {
      id:           "dracula",
      name:         "Dracula",
      bg:           rgb(0x282A36),
      fg:           rgb(0xF8F8F2),
      keyword:      rgb(0xFF79C6),
      control_flow: rgb(0xFF79C6),
      type_name:    rgb(0x8BE9FD),
      function:     rgb(0x50FA7B),
      string:       rgb(0xF1FA8C),
      number:       rgb(0xBD93F9),
      comment:      rgb(0x6272A4),
      operator:     rgb(0xFF79C6),
      property:     rgb(0x8BE9FD),
      constant:     rgb(0xBD93F9),
      tag:          rgb(0xFF79C6),
      diff_add:     rgb(0x50FA7B),
      diff_del:     rgb(0xFF5555),
   },
   BuiltinTheme {
      id:           "one-dark-pro",
      name:         "One Dark Pro",
      bg:           rgb(0x282C34),
      fg:           rgb(0xABB2BF),
      keyword:      rgb(0xC678DD),
      control_flow: rgb(0xC678DD),
      type_name:    rgb(0xE5C07B),
      function:     rgb(0x61AFEF),
      string:       rgb(0x98C379),
      number:       rgb(0xD19A66),
      comment:      rgb(0x5C6370),
      operator:     rgb(0x56B6C2),
      property:     rgb(0xE06C75),
      constant:     rgb(0xD19A66),
      tag:          rgb(0xE06C75),
      diff_add:     rgb(0x98C379),
      diff_del:     rgb(0xE06C75),
   },
   BuiltinTheme {
      id:           "nord",
      name:         "Nord",
      bg:           rgb(0x2E3440),
      fg:           rgb(0xD8DEE9),
      keyword:      rgb(0x81A1C1),
      control_flow: rgb(0x81A1C1),
      type_name:    rgb(0x8FBCBB),
      function:     rgb(0x88C0D0),
      string:       rgb(0xA3BE8C),
      number:       rgb(0xB48EAD),
      comment:      rgb(0x616E88),
      operator:     rgb(0x81A1C1),
      property:     rgb(0x88C0D0),
      constant:     rgb(0xB48EAD),
      tag:          rgb(0x81A1C1),
      diff_add:     rgb(0xA3BE8C),
      diff_del:     rgb(0xBF616A),
   },
   BuiltinTheme {
      id:           "catppuccin-mocha",
      name:         "Catppuccin Mocha",
      bg:           rgb(0x1E1E2E),
      fg:           rgb(0xCDD6F4),
      keyword:      rgb(0xCBA6F7),
      control_flow: rgb(0xCBA6F7),
      type_name:    rgb(0xF9E2AF),
      function:     rgb(0x89B4FA),
      string:       rgb(0xA6E3A1),
      number:       rgb(0xFAB387),
      comment:      rgb(0x6C7086),
      operator:     rgb(0x89DCEB),
      property:     rgb(0xB4BEFE),
      constant:     rgb(0xFAB387),
      tag:          rgb(0xCBA6F7),
      diff_add:     rgb(0xA6E3A1),
      diff_del:     rgb(0xF38BA8),
   },
   BuiltinTheme {
      id:           "github-dark",
      name:         "GitHub Dark",
      bg:           rgb(0x24292E),
      fg:           rgb(0xE1E4E8),
      keyword:      rgb(0xF97583),
      control_flow: rgb(0xF97583),
      type_name:    rgb(0xB392F0),
      function:     rgb(0xB392F0),
      string:       rgb(0x9ECBFF),
      number:       rgb(0x79B8FF),
      comment:      rgb(0x6A737D),
      operator:     rgb(0xF97583),
      property:     rgb(0x79B8FF),
      constant:     rgb(0x79B8FF),
      tag:          rgb(0x85E89D),
      diff_add:     rgb(0x85E89D),
      diff_del:     rgb(0xFDAEB7),
   },
   BuiltinTheme {
      id:           "monokai",
      name:         "Monokai",
      bg:           rgb(0x272822),
      fg:           rgb(0xF8F8F2),
      keyword:      rgb(0xF92672),
      control_flow: rgb(0xF92672),
      type_name:    rgb(0x66D9EF),
      function:     rgb(0xA6E22E),
      string:       rgb(0xE6DB74),
      number:       rgb(0xAE81FF),
      comment:      rgb(0x75715E),
      operator:     rgb(0xF92672),
      property:     rgb(0xF8F8F2),
      constant:     rgb(0xAE81FF),
      tag:          rgb(0xF92672),
      diff_add:     rgb(0xA6E22E),
      diff_del:     rgb(0xF92672),
   },
   BuiltinTheme {
      id:           "solarized-dark",
      name:         "Solarized Dark",
      bg:           rgb(0x002B36),
      fg:           rgb(0x839496),
      keyword:      rgb(0x859900),
      control_flow: rgb(0x859900),
      type_name:    rgb(0xB58900),
      function:     rgb(0x268BD2),
      string:       rgb(0x2AA198),
      number:       rgb(0xD33682),
      comment:      rgb(0x586E75),
      operator:     rgb(0x859900),
      property:     rgb(0x268BD2),
      constant:     rgb(0xCB4B16),
      tag:          rgb(0x268BD2),
      diff_add:     rgb(0x859900),
      diff_del:     rgb(0xDC322F),
   },
   BuiltinTheme {
      id:           "tokyo-night",
      name:         "Tokyo Night",
      bg:           rgb(0x1A1B26),
      fg:           rgb(0xA9B1D6),
      keyword:      rgb(0xBB9AF7),
      control_flow: rgb(0xBB9AF7),
      type_name:    rgb(0x2AC3DE),
      function:     rgb(0x7AA2F7),
      string:       rgb(0x9ECE6A),
      number:       rgb(0xFF9E64),
      comment:      rgb(0x565F89),
      operator:     rgb(0x89DDFF),
      property:     rgb(0x73DACA),
      constant:     rgb(0xFF9E64),
      tag:          rgb(0xF7768E),
      diff_add:     rgb(0x9ECE6A),
      diff_del:     rgb(0xF7768E),
   },
   BuiltinTheme {
      id:           "gruvbox-dark",
      name:         "Gruvbox Dark",
      bg:           rgb(0x282828),
      fg:           rgb(0xEBDBB2),
      keyword:      rgb(0xFB4934),
      control_flow: rgb(0xFB4934),
      type_name:    rgb(0xFABD2F),
      function:     rgb(0xB8BB26),
      string:       rgb(0xB8BB26),
      number:       rgb(0xD3869B),
      comment:      rgb(0x928374),
      operator:     rgb(0xFE8019),
      property:     rgb(0x83A598),
      constant:     rgb(0xD3869B),
      tag:          rgb(0xFB4934),
      diff_add:     rgb(0xB8BB26),
      diff_del:     rgb(0xFB4934),
   },
];

pub(crate) fn builtin_dark_plus() -> ThemePalette {
   BUILTIN_THEMES[0].to_palette()
}

/// Returns all 10 built-in Shiki theme identifiers.
pub fn builtin_theme_ids() -> [&'static str; 10] {
   [
      "dark-plus",
      "dracula",
      "one-dark-pro",
      "nord",
      "catppuccin-mocha",
      "github-dark",
      "monokai",
      "solarized-dark",
      "tokyo-night",
      "gruvbox-dark",
   ]
}

pub(crate) fn normalize_key(raw: &str) -> String {
   let mut out = String::with_capacity(raw.len().min(64));
   let mut prev_dash = true;
   for ch in raw.chars().take(64) {
      if ch.is_ascii_alphanumeric() || ch == '+' {
         out.push(ch.to_ascii_lowercase());
         prev_dash = false;
      } else if (ch == '-' || ch == '_' || ch.is_ascii_whitespace()) && !prev_dash {
         out.push('-');
         prev_dash = true;
      }
   }
   if out.ends_with('-') {
      out.pop();
   }
   out
}

fn extract_stem(raw: &str) -> &str {
   let trimmed = raw.trim();
   let no_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
   let seg = no_query.rsplit('/').next().unwrap_or(no_query);
   if seg.len() > 5 && seg.as_bytes()[seg.len() - 5..].eq_ignore_ascii_case(b".json") {
      seg[..seg.len() - 5].trim()
   } else {
      seg.trim()
   }
}

/// Resolves a built-in theme by id, display name, alias, or CDN URL stem;
/// falls back to `dark-plus`.
pub fn resolve_builtin_theme(name_or_url: &str) -> ThemePalette {
   let key = normalize_key(extract_stem(name_or_url));
   let idx = match key.as_str() {
      "dracula" | "dracula-soft" => 1,
      "one-dark-pro" | "one-dark" | "onedark" | "onedarkpro" | "atom-one-dark" => 2,
      "nord" => 3,
      "catppuccin-mocha" | "catppuccin" | "mocha" => 4,
      "github-dark"
      | "github"
      | "gh-dark"
      | "github-dark-default"
      | "github-dark-dimmed"
      | "github-dark-high-contrast" => 5,
      "monokai" => 6,
      "solarized-dark" | "solarized" => 7,
      "tokyo-night" | "tokyonight" | "tokyo-night-storm" | "tokyo-night-moon" => 8,
      "gruvbox-dark"
      | "gruvbox"
      | "gruvbox-dark-medium"
      | "gruvbox-dark-hard"
      | "gruvbox-dark-soft" => 9,
      _ => 0,
   };
   BUILTIN_THEMES[idx].to_palette()
}

pub fn hex_rgb(rgb: [u8; 3]) -> String {
   format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

pub fn clamp_bg_opacity(raw: f64) -> f64 {
   if raw.is_finite() {
      raw.clamp(0.0, 100.0)
   } else {
      100.0
   }
}

pub(crate) fn normalize_try_discord_highlighter(raw: &str) -> &'static str {
   match raw {
      "NEVER" => "NEVER",
      "SECONDARY" => "SECONDARY",
      "PRIMARY" => "PRIMARY",
      "ALWAYS" => "ALWAYS",
      _ => "SECONDARY",
   }
}

pub(crate) fn normalize_use_dev_icon(raw: &str) -> &'static str {
   match raw {
      "DISABLED" => "DISABLED",
      "GREYSCALE" => "GREYSCALE",
      "COLOR" => "COLOR",
      _ => "GREYSCALE",
   }
}

pub fn build_css(
   palette: &ThemePalette,
   bg_opacity: f64,
   try_discord_highlighter: &str,
   use_dev_icon: &str,
) -> String {
   let opacity = clamp_bg_opacity(bg_opacity);
   let alpha = opacity / 100.0;
   let [br, bg, bb] = palette.bg;
   let try_discord = normalize_try_discord_highlighter(try_discord_highlighter);
   let dev_icon = normalize_use_dev_icon(use_dev_icon);
   format!(
      ":root {{\n\
         --shiki-bg: {};\n\
         --shiki-bg-rgba: rgba({br}, {bg}, {bb}, {alpha:.2});\n\
         --shiki-fg: {};\n\
         --shiki-bg-opacity: {opacity:.0}%;\n\
         --shiki-keyword: {};\n\
         --shiki-control-flow: {};\n\
         --shiki-type: {};\n\
         --shiki-function: {};\n\
         --shiki-string: {};\n\
         --shiki-number: {};\n\
         --shiki-comment: {};\n\
         --shiki-operator: {};\n\
         --shiki-property: {};\n\
         --shiki-constant: {};\n\
         --shiki-tag: {};\n\
         --shiki-diff-add: {};\n\
         --shiki-diff-del: {};\n\
         --shiki-try-discord: {};\n\
         --shiki-dev-icon: {};\n\
         }}\n",
      hex_rgb(palette.bg),
      hex_rgb(palette.fg),
      hex_rgb(palette.keyword),
      hex_rgb(palette.control_flow),
      hex_rgb(palette.type_name),
      hex_rgb(palette.function),
      hex_rgb(palette.string),
      hex_rgb(palette.number),
      hex_rgb(palette.comment),
      hex_rgb(palette.operator),
      hex_rgb(palette.property),
      hex_rgb(palette.constant),
      hex_rgb(palette.tag),
      hex_rgb(palette.diff_add),
      hex_rgb(palette.diff_del),
      try_discord,
      dev_icon,
   )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShikiPanelSnapshot<'a> {
   pub active:                  bool,
   pub theme_id:                &'a str,
   pub theme_name:              &'a str,
   pub source:                  &'static str,
   pub custom_theme_url:        &'a str,
   pub bg_hex:                  String,
   pub fg_hex:                  String,
   pub bg_opacity:              f64,
   pub try_discord_highlighter: &'a str,
   pub use_dev_icon:            &'a str,
}
