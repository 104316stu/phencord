//! Effective settings for `ShikiCodeblocks`, matching the 10 built-in host
//! highlighter palettes and custom VSCode/TextMate JSON override.

use phencord_sdk::Settings;

/// Typed settings schema for `shikiCodeblocks.desktop`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ShikiCodeblocksSettings {
   #[setting(
      key = "theme",
      label = "Theme",
      description = "Syntax highlighting theme",
      default = "dark-plus",
      options = [
         ("Dark Plus", "dark-plus"),
         ("Dracula", "dracula"),
         ("One Dark Pro", "one-dark-pro"),
         ("Nord", "nord"),
         ("Catppuccin Mocha", "catppuccin-mocha"),
         ("Github Dark", "github-dark"),
         ("Monokai", "monokai"),
         ("Solarized Dark", "solarized-dark"),
         ("Tokyo Night", "tokyo-night"),
         ("Gruvbox Dark", "gruvbox-dark"),
      ],
      requires_restart = false
   )]
   pub theme:        String,
   #[setting(
      key = "customTheme",
      label = "Custom Theme",
      description = "A link to a custom vscode theme JSON (raw.githubusercontent.com, unpkg.com, cdn.jsdelivr.net)",
      default = "",
      placeholder = "https://.../theme.json",
      requires_restart = false
   )]
   pub custom_theme: String,
}

impl Default for ShikiCodeblocksSettings {
   fn default() -> Self {
      Self {
         theme:        "dark-plus".to_owned(),
         custom_theme: String::new(),
      }
   }
}
