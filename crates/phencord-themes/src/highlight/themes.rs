//! Ten built-in classic Shiki/VSCode dark themes plus lookup by id, display
//! name, alias, or Shiki CDN URL stem.

use super::{
   HighlightTheme,
   TokenPalette,
   TokenStyle,
};

const fn rgb(hex: u32) -> [u8; 3] {
   [
      ((hex >> 16) & 0xFF) as u8,
      ((hex >> 8) & 0xFF) as u8,
      (hex & 0xFF) as u8,
   ]
}

/// VSCode Dark+ (default theme).
pub static DARK_PLUS: HighlightTheme = HighlightTheme {
   id:     "dark-plus",
   name:   "Dark Plus",
   bg:     rgb(0x1E_1E1E),
   fg:     rgb(0xD4_D4D4),
   colors: TokenPalette {
      plain:        TokenStyle::plain(),
      keyword:      TokenStyle::fg(rgb(0x56_9CD6)),
      control_flow: TokenStyle::fg(rgb(0xC5_86C0)),
      type_name:    TokenStyle::fg(rgb(0x4E_C9B0)),
      function:     TokenStyle::fg(rgb(0xDC_DCAA)),
      string:       TokenStyle::fg(rgb(0xCE_9178)),
      number:       TokenStyle::fg(rgb(0xB5_CEA8)),
      comment:      TokenStyle::italic(rgb(0x6A_9955)),
      operator:     TokenStyle::fg(rgb(0xD4_D4D4)),
      punctuation:  TokenStyle::fg(rgb(0xD4_D4D4)),
      property:     TokenStyle::fg(rgb(0x9C_DCFE)),
      macro_token:  TokenStyle::fg(rgb(0x4E_C9B0)),
      constant:     TokenStyle::fg(rgb(0x4F_C1FF)),
      tag:          TokenStyle::fg(rgb(0x56_9CD6)),
      attribute:    TokenStyle::fg(rgb(0x9C_DCFE)),
      diff_add:     TokenStyle::fg_bg(rgb(0xB5_CEA8), rgb(0x1E_3524)),
      diff_del:     TokenStyle::fg_bg(rgb(0xF4_8771), rgb(0x3E_1F1E)),
      diff_header:  TokenStyle::bold(rgb(0x56_9CD6)),
   },
};

/// Dracula Official.
pub static DRACULA: HighlightTheme = HighlightTheme {
   id:     "dracula",
   name:   "Dracula",
   bg:     rgb(0x28_2A36),
   fg:     rgb(0xF8_F8F2),
   colors: TokenPalette {
      plain:        TokenStyle::plain(),
      keyword:      TokenStyle::fg(rgb(0xFF_79C6)),
      control_flow: TokenStyle::fg(rgb(0xFF_79C6)),
      type_name:    TokenStyle::italic(rgb(0x8B_E9FD)),
      function:     TokenStyle::fg(rgb(0x50_FA7B)),
      string:       TokenStyle::fg(rgb(0xF1_FA8C)),
      number:       TokenStyle::fg(rgb(0xBD_93F9)),
      comment:      TokenStyle::italic(rgb(0x62_72A4)),
      operator:     TokenStyle::fg(rgb(0xFF_79C6)),
      punctuation:  TokenStyle::fg(rgb(0xF8_F8F2)),
      property:     TokenStyle::fg(rgb(0x8B_E9FD)),
      macro_token:  TokenStyle::fg(rgb(0x50_FA7B)),
      constant:     TokenStyle::fg(rgb(0xBD_93F9)),
      tag:          TokenStyle::fg(rgb(0xFF_79C6)),
      attribute:    TokenStyle::italic(rgb(0x50_FA7B)),
      diff_add:     TokenStyle::fg_bg(rgb(0x50_FA7B), rgb(0x24_3B2E)),
      diff_del:     TokenStyle::fg_bg(rgb(0xFF_5555), rgb(0x42_2226)),
      diff_header:  TokenStyle::bold(rgb(0x8B_E9FD)),
   },
};

/// One Dark Pro.
pub static ONE_DARK_PRO: HighlightTheme = HighlightTheme {
   id:     "one-dark-pro",
   name:   "One Dark Pro",
   bg:     rgb(0x28_2C34),
   fg:     rgb(0xAB_B2BF),
   colors: TokenPalette {
      plain:        TokenStyle::plain(),
      keyword:      TokenStyle::fg(rgb(0xC6_78DD)),
      control_flow: TokenStyle::fg(rgb(0xC6_78DD)),
      type_name:    TokenStyle::fg(rgb(0xE5_C07B)),
      function:     TokenStyle::fg(rgb(0x61_AFEF)),
      string:       TokenStyle::fg(rgb(0x98_C379)),
      number:       TokenStyle::fg(rgb(0xD1_9A66)),
      comment:      TokenStyle::italic(rgb(0x5C_6370)),
      operator:     TokenStyle::fg(rgb(0x56_B6C2)),
      punctuation:  TokenStyle::fg(rgb(0xAB_B2BF)),
      property:     TokenStyle::fg(rgb(0xE0_6C75)),
      macro_token:  TokenStyle::fg(rgb(0x61_AFEF)),
      constant:     TokenStyle::fg(rgb(0xD1_9A66)),
      tag:          TokenStyle::fg(rgb(0xE0_6C75)),
      attribute:    TokenStyle::fg(rgb(0xD1_9A66)),
      diff_add:     TokenStyle::fg_bg(rgb(0x98_C379), rgb(0x22_3528)),
      diff_del:     TokenStyle::fg_bg(rgb(0xE0_6C75), rgb(0x3B_2326)),
      diff_header:  TokenStyle::bold(rgb(0x61_AFEF)),
   },
};

/// Nord.
pub static NORD: HighlightTheme = HighlightTheme {
   id:     "nord",
   name:   "Nord",
   bg:     rgb(0x2E_3440),
   fg:     rgb(0xD8_DEE9),
   colors: TokenPalette {
      plain:        TokenStyle::plain(),
      keyword:      TokenStyle::fg(rgb(0x81_A1C1)),
      control_flow: TokenStyle::fg(rgb(0x81_A1C1)),
      type_name:    TokenStyle::fg(rgb(0x8F_BCBB)),
      function:     TokenStyle::fg(rgb(0x88_C0D0)),
      string:       TokenStyle::fg(rgb(0xA3_BE8C)),
      number:       TokenStyle::fg(rgb(0xB4_8EAD)),
      comment:      TokenStyle::italic(rgb(0x61_6E88)),
      operator:     TokenStyle::fg(rgb(0x81_A1C1)),
      punctuation:  TokenStyle::fg(rgb(0xEC_EFF4)),
      property:     TokenStyle::fg(rgb(0x88_C0D0)),
      macro_token:  TokenStyle::fg(rgb(0x5E_81AC)),
      constant:     TokenStyle::fg(rgb(0xB4_8EAD)),
      tag:          TokenStyle::fg(rgb(0x81_A1C1)),
      attribute:    TokenStyle::fg(rgb(0x8F_BCBB)),
      diff_add:     TokenStyle::fg_bg(rgb(0xA3_BE8C), rgb(0x2A_3B31)),
      diff_del:     TokenStyle::fg_bg(rgb(0xBF_616A), rgb(0x3E_272C)),
      diff_header:  TokenStyle::bold(rgb(0x88_C0D0)),
   },
};

/// Catppuccin Mocha.
pub static CATPPUCCIN_MOCHA: HighlightTheme = HighlightTheme {
   id:     "catppuccin-mocha",
   name:   "Catppuccin Mocha",
   bg:     rgb(0x1E_1E2E),
   fg:     rgb(0xCD_D6F4),
   colors: TokenPalette {
      plain:        TokenStyle::plain(),
      keyword:      TokenStyle::fg(rgb(0xCB_A6F7)),
      control_flow: TokenStyle::fg(rgb(0xCB_A6F7)),
      type_name:    TokenStyle::fg(rgb(0xF9_E2AF)),
      function:     TokenStyle::fg(rgb(0x89_B4FA)),
      string:       TokenStyle::fg(rgb(0xA6_E3A1)),
      number:       TokenStyle::fg(rgb(0xFA_B387)),
      comment:      TokenStyle::italic(rgb(0x6C_7086)),
      operator:     TokenStyle::fg(rgb(0x89_DCEB)),
      punctuation:  TokenStyle::fg(rgb(0x93_99B2)),
      property:     TokenStyle::fg(rgb(0xB4_BEFE)),
      macro_token:  TokenStyle::fg(rgb(0xF5_C2E7)),
      constant:     TokenStyle::fg(rgb(0xFA_B387)),
      tag:          TokenStyle::fg(rgb(0xCB_A6F7)),
      attribute:    TokenStyle::fg(rgb(0xF9_E2AF)),
      diff_add:     TokenStyle::fg_bg(rgb(0xA6_E3A1), rgb(0x1F_3426)),
      diff_del:     TokenStyle::fg_bg(rgb(0xF3_8BA8), rgb(0x3C_2029)),
      diff_header:  TokenStyle::bold(rgb(0x89_B4FA)),
   },
};

/// GitHub Dark.
pub static GITHUB_DARK: HighlightTheme = HighlightTheme {
   id:     "github-dark",
   name:   "GitHub Dark",
   bg:     rgb(0x24_292E),
   fg:     rgb(0xE1_E4E8),
   colors: TokenPalette {
      plain:        TokenStyle::plain(),
      keyword:      TokenStyle::fg(rgb(0xF9_7583)),
      control_flow: TokenStyle::fg(rgb(0xF9_7583)),
      type_name:    TokenStyle::fg(rgb(0xB3_92F0)),
      function:     TokenStyle::fg(rgb(0xB3_92F0)),
      string:       TokenStyle::fg(rgb(0x9E_CBFF)),
      number:       TokenStyle::fg(rgb(0x79_B8FF)),
      comment:      TokenStyle::italic(rgb(0x6A_737D)),
      operator:     TokenStyle::fg(rgb(0xF9_7583)),
      punctuation:  TokenStyle::fg(rgb(0xE1_E4E8)),
      property:     TokenStyle::fg(rgb(0x79_B8FF)),
      macro_token:  TokenStyle::fg(rgb(0xB3_92F0)),
      constant:     TokenStyle::fg(rgb(0x79_B8FF)),
      tag:          TokenStyle::fg(rgb(0x85_E89D)),
      attribute:    TokenStyle::fg(rgb(0xB3_92F0)),
      diff_add:     TokenStyle::fg_bg(rgb(0x85_E89D), rgb(0x1B_3726)),
      diff_del:     TokenStyle::fg_bg(rgb(0xFD_AEB7), rgb(0x42_2026)),
      diff_header:  TokenStyle::bold(rgb(0x79_B8FF)),
   },
};

/// Monokai.
pub static MONOKAI: HighlightTheme = HighlightTheme {
   id:     "monokai",
   name:   "Monokai",
   bg:     rgb(0x27_2822),
   fg:     rgb(0xF8_F8F2),
   colors: TokenPalette {
      plain:        TokenStyle::plain(),
      keyword:      TokenStyle::fg(rgb(0xF9_2672)),
      control_flow: TokenStyle::fg(rgb(0xF9_2672)),
      type_name:    TokenStyle::italic(rgb(0x66_D9EF)),
      function:     TokenStyle::fg(rgb(0xA6_E22E)),
      string:       TokenStyle::fg(rgb(0xE6_DB74)),
      number:       TokenStyle::fg(rgb(0xAE_81FF)),
      comment:      TokenStyle::italic(rgb(0x75_715E)),
      operator:     TokenStyle::fg(rgb(0xF9_2672)),
      punctuation:  TokenStyle::fg(rgb(0xF8_F8F2)),
      property:     TokenStyle::fg(rgb(0xF8_F8F2)),
      macro_token:  TokenStyle::fg(rgb(0xA6_E22E)),
      constant:     TokenStyle::fg(rgb(0xAE_81FF)),
      tag:          TokenStyle::fg(rgb(0xF9_2672)),
      attribute:    TokenStyle::fg(rgb(0xA6_E22E)),
      diff_add:     TokenStyle::fg_bg(rgb(0xA6_E22E), rgb(0x2A_351E)),
      diff_del:     TokenStyle::fg_bg(rgb(0xF9_2672), rgb(0x40_1B29)),
      diff_header:  TokenStyle::bold(rgb(0x66_D9EF)),
   },
};

/// Solarized Dark.
pub static SOLARIZED_DARK: HighlightTheme = HighlightTheme {
   id:     "solarized-dark",
   name:   "Solarized Dark",
   bg:     rgb(0x00_2B36),
   fg:     rgb(0x83_9496),
   colors: TokenPalette {
      plain:        TokenStyle::plain(),
      keyword:      TokenStyle::fg(rgb(0x85_9900)),
      control_flow: TokenStyle::fg(rgb(0x85_9900)),
      type_name:    TokenStyle::fg(rgb(0xB5_8900)),
      function:     TokenStyle::fg(rgb(0x26_8BD2)),
      string:       TokenStyle::fg(rgb(0x2A_A198)),
      number:       TokenStyle::fg(rgb(0xD3_3682)),
      comment:      TokenStyle::italic(rgb(0x58_6E75)),
      operator:     TokenStyle::fg(rgb(0x85_9900)),
      punctuation:  TokenStyle::fg(rgb(0x93_A1A1)),
      property:     TokenStyle::fg(rgb(0x26_8BD2)),
      macro_token:  TokenStyle::fg(rgb(0xCB_4B16)),
      constant:     TokenStyle::fg(rgb(0xCB_4B16)),
      tag:          TokenStyle::fg(rgb(0x26_8BD2)),
      attribute:    TokenStyle::fg(rgb(0x93_A1A1)),
      diff_add:     TokenStyle::fg_bg(rgb(0x85_9900), rgb(0x07_3B30)),
      diff_del:     TokenStyle::fg_bg(rgb(0xDC_322F), rgb(0x3B_1F23)),
      diff_header:  TokenStyle::bold(rgb(0x26_8BD2)),
   },
};

/// Tokyo Night.
pub static TOKYO_NIGHT: HighlightTheme = HighlightTheme {
   id:     "tokyo-night",
   name:   "Tokyo Night",
   bg:     rgb(0x1A_1B26),
   fg:     rgb(0xA9_B1D6),
   colors: TokenPalette {
      plain:        TokenStyle::plain(),
      keyword:      TokenStyle::fg(rgb(0xBB_9AF7)),
      control_flow: TokenStyle::fg(rgb(0xBB_9AF7)),
      type_name:    TokenStyle::fg(rgb(0x2A_C3DE)),
      function:     TokenStyle::fg(rgb(0x7A_A2F7)),
      string:       TokenStyle::fg(rgb(0x9E_CE6A)),
      number:       TokenStyle::fg(rgb(0xFF_9E64)),
      comment:      TokenStyle::italic(rgb(0x56_5F89)),
      operator:     TokenStyle::fg(rgb(0x89_DDFF)),
      punctuation:  TokenStyle::fg(rgb(0x9A_BDF5)),
      property:     TokenStyle::fg(rgb(0x73_DACA)),
      macro_token:  TokenStyle::fg(rgb(0x2A_C3DE)),
      constant:     TokenStyle::fg(rgb(0xFF_9E64)),
      tag:          TokenStyle::fg(rgb(0xF7_768E)),
      attribute:    TokenStyle::fg(rgb(0xBB_9AF7)),
      diff_add:     TokenStyle::fg_bg(rgb(0x9E_CE6A), rgb(0x1F_3025)),
      diff_del:     TokenStyle::fg_bg(rgb(0xF7_768E), rgb(0x3B_202A)),
      diff_header:  TokenStyle::bold(rgb(0x7A_A2F7)),
   },
};

/// Gruvbox Dark.
pub static GRUVBOX_DARK: HighlightTheme = HighlightTheme {
   id:     "gruvbox-dark",
   name:   "Gruvbox Dark",
   bg:     rgb(0x28_2828),
   fg:     rgb(0xEB_DBB2),
   colors: TokenPalette {
      plain:        TokenStyle::plain(),
      keyword:      TokenStyle::fg(rgb(0xFB_4934)),
      control_flow: TokenStyle::fg(rgb(0xFB_4934)),
      type_name:    TokenStyle::fg(rgb(0xFA_BD2F)),
      function:     TokenStyle::fg(rgb(0xB8_BB26)),
      string:       TokenStyle::fg(rgb(0xB8_BB26)),
      number:       TokenStyle::fg(rgb(0xD3_869B)),
      comment:      TokenStyle::italic(rgb(0x92_8374)),
      operator:     TokenStyle::fg(rgb(0xFE_8019)),
      punctuation:  TokenStyle::fg(rgb(0xEB_DBB2)),
      property:     TokenStyle::fg(rgb(0x83_A598)),
      macro_token:  TokenStyle::fg(rgb(0x8E_C07C)),
      constant:     TokenStyle::fg(rgb(0xD3_869B)),
      tag:          TokenStyle::fg(rgb(0xFB_4934)),
      attribute:    TokenStyle::fg(rgb(0xFA_BD2F)),
      diff_add:     TokenStyle::fg_bg(rgb(0xB8_BB26), rgb(0x2C_351E)),
      diff_del:     TokenStyle::fg_bg(rgb(0xFB_4934), rgb(0x42_211D)),
      diff_header:  TokenStyle::bold(rgb(0x83_A598)),
   },
};

static BUILTIN_THEMES: [&HighlightTheme; 10] = [
   &DARK_PLUS,
   &DRACULA,
   &ONE_DARK_PRO,
   &NORD,
   &CATPPUCCIN_MOCHA,
   &GITHUB_DARK,
   &MONOKAI,
   &SOLARIZED_DARK,
   &TOKYO_NIGHT,
   &GRUVBOX_DARK,
];

/// Returns all 10 built-in Shiki/VSCode themes.
pub fn available_themes() -> &'static [&'static HighlightTheme] {
   &BUILTIN_THEMES
}

/// Resolves a built-in theme by id, display name, alias, or Shiki CDN URL stem.
///
/// Falls back to [`DARK_PLUS`] when no built-in theme matches.
pub fn theme_by_name(name: &str) -> &'static HighlightTheme {
   let stem = extract_theme_stem(name);
   let key = normalize_theme_key(stem);
   match key.as_str() {
      "dark-plus" | "dark+" | "darkplus" | "vscode-dark-plus" | "vscode-dark" | "default" => {
         &DARK_PLUS
      },
      "dracula" | "dracula-soft" => &DRACULA,
      "one-dark-pro" | "one-dark" | "onedark" | "onedarkpro" | "atom-one-dark" => &ONE_DARK_PRO,
      "nord" => &NORD,
      "catppuccin-mocha" | "catppuccin" | "mocha" => &CATPPUCCIN_MOCHA,
      "github-dark"
      | "github"
      | "gh-dark"
      | "github-dark-default"
      | "github-dark-dimmed"
      | "github-dark-high-contrast" => &GITHUB_DARK,
      "monokai" => &MONOKAI,
      "solarized-dark" | "solarized" => &SOLARIZED_DARK,
      "tokyo-night" | "tokyonight" | "tokyo-night-storm" | "tokyo-night-moon" => &TOKYO_NIGHT,
      "gruvbox-dark"
      | "gruvbox"
      | "gruvbox-dark-medium"
      | "gruvbox-dark-hard"
      | "gruvbox-dark-soft" => &GRUVBOX_DARK,
      _ => &DARK_PLUS,
   }
}

/// Extracts the filename stem from a URL or path (`.../dark-plus.json?v=1` ->
/// `dark-plus`).
fn extract_theme_stem(raw: &str) -> &str {
   let trimmed = raw.trim();
   let no_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
   let segment = no_query.rsplit('/').next().unwrap_or(no_query);
   let stem = if segment.len() > 5
      && segment.as_bytes()[segment.len() - 5..].eq_ignore_ascii_case(b".json")
   {
      &segment[..segment.len() - 5]
   } else {
      segment
   };
   stem.trim()
}

/// Lowercases and normalizes whitespace / underscores into single hyphens.
pub(crate) fn normalize_theme_key(raw: &str) -> String {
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
