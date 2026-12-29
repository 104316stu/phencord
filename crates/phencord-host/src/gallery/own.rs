//! The cards that everybody has, whatever lies in the folders.

use phencord_themes::{
   built_in::{
      BUILT_IN,
      NEW_YEAR,
   },
   css::parse_theme_header,
};

use super::{
   Entry,
   Group,
   Kind,
   title,
};

/// Discord's own look, among the [`card`](super::card)s. No file has this name,
/// all of them have an ending.
pub(super) const DEFAULT: &str = "default";

/// The way back to Discord's own look, always first, and Phencord's themes.
pub(super) fn own_entries(supports_wallpaper: bool, holidays: bool) -> Vec<Entry> {
   let group = |has_wallpaper| {
      if supports_wallpaper && has_wallpaper {
         Group::Wallpapers
      } else {
         Group::Colors
      }
   };
   let mut entries: Vec<Entry> = BUILT_IN
      .iter()
      .map(|theme| {
         Entry {
            file:  theme.file.to_owned(),
            name:  title(theme.file, &parse_theme_header(theme.css).0),
            group: group(theme.wallpaper.is_some()),
            kind:  Kind::Theme,
         }
      })
      .collect();
   // Around New Year everybody looks for this one.
   if holidays {
      entries.sort_by_key(|theme| theme.file != NEW_YEAR);
   }
   entries.insert(0, Entry {
      file:  DEFAULT.to_owned(),
      name:  "Default".to_owned(),
      // The group at the top of the page.
      group: group(true),
      kind:  Kind::Default,
   });
   entries
}
