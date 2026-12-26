//! The themes that come with Phencord. They live inside of the library, their
//! files get into the user's folders when somebody picks one.

use std::iter;

/// A theme of Phencord's own.
#[derive(Clone, Copy, Debug)]
pub struct BuiltInTheme {
   /// Name of its file in `themes/`.
   pub file:        &'static str,
   pub css:         &'static str,
   pub wallpaper:   Option<BuiltInWallpaper>,
   /// Theme decoration images from `themes/decorations/<theme>/`, unpacked to
   /// `backgrounds/<theme>/`.
   pub decorations: &'static [BuiltInAsset],
}

/// One bundled picture of a built-in theme, `path` is counted from Phencord's
/// folder.
#[derive(Clone, Copy, Debug)]
pub struct BuiltInAsset {
   pub path:  &'static str,
   pub bytes: &'static [u8],
}

pub type BuiltInWallpaper = BuiltInAsset;

impl BuiltInTheme {
   /// Every file of the theme with its place in Phencord's folder.
   pub fn files(&self) -> impl Iterator<Item = (String, &'static [u8])> + '_ {
      let pictures = self.wallpaper.iter().chain(self.decorations);
      iter::once((format!("themes/{}", self.file), self.css.as_bytes()))
         .chain(pictures.map(|picture| (picture.path.to_owned(), picture.bytes)))
   }
}

macro_rules! theme {
   ($name:literal) => {
      BuiltInTheme {
         file:        concat!($name, ".theme.css"),
         css:         include_str!(concat!("../../../themes/", $name, ".theme.css")),
         wallpaper:   None,
         decorations: &[],
      }
   };
   ($name:literal, $wallpaper:literal $(, decorations: [$($dec:literal),* $(,)?])?) => {
      BuiltInTheme {
         wallpaper:   Some(BuiltInWallpaper {
            path:  concat!("backgrounds/", $wallpaper),
            bytes: include_bytes!(concat!("../../../themes/backgrounds/", $wallpaper)),
         }),
         decorations: &[
            $($(
               BuiltInAsset {
                  path:  concat!("backgrounds/", $name, "/", $dec),
                  bytes: include_bytes!(concat!(
                     "../../../themes/decorations/",
                     $name,
                     "/",
                     $dec
                  )),
               },
            )*)?
         ],
         ..theme!($name)
      }
   };
}

/// In the order of the Themes page, the ones with a wallpaper come first.
pub static BUILT_IN: [BuiltInTheme; 12] = [
   theme!("cord-garden", "cord-garden.webp"),
   theme!("blue-hour", "blue-hour.webp"),
   theme!("northern-lights", "northern-lights.webp"),
   theme!("last-light", "last-light.webp"),
   theme!("rainy-evening", "rainy-evening.webp"),
   theme!("above-the-clouds", "above-the-clouds.webp"),
   theme!("new-year", "new-year.webp", decorations: [
      "light.webp",
      "garland.webp",
      "garland-light.webp",
      "hat.webp",
      "snowman.webp",
      "snow-card.webp",
      "snow-card-light.webp",
      "snow-bar.webp",
      "snow-bar-light.webp",
      "snow-icon-a.webp",
      "snow-icon-a-light.webp",
      "snow-icon-b.webp",
      "snow-icon-b-light.webp",
      "snow-icon-c.webp",
      "snow-icon-c-light.webp",
      "snow-avatar.webp",
      "snow-avatar-light.webp",
   ]),
   theme!("midnight"),
   theme!("catppuccin-mocha"),
   theme!("tokyo-night"),
   theme!("gruvbox-dark"),
   theme!("catppuccin-latte"),
];

/// The theme Phencord puts on for the holidays.
pub const NEW_YEAR: &str = "new-year.theme.css";

/// The built-in theme with this file name.
pub fn built_in(file: &str) -> Option<&'static BuiltInTheme> {
   BUILT_IN.iter().find(|theme| theme.file == file)
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::css::{
      ThemeMode,
      parse_theme_sheet,
   };

   #[test]
   fn every_built_in_theme_is_whole() {
      for theme in &BUILT_IN {
         let sheet = parse_theme_sheet(theme.css, theme.file, None, &Default::default());
         assert!(!sheet.meta.name.is_empty(), "{}", theme.file);
         assert!(sheet.meta.description.is_some(), "{}", theme.file);
         assert!(sheet.meta.author.is_some(), "{}", theme.file);
         let mut used = std::collections::HashSet::new();
         for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let colors = &sheet.for_mode(mode).semantic_colors;
            for token in [
               "background-base-lowest",
               "background-base-lower",
               "chat-background-default",
               "background-floating",
               "text-strong",
               "text-default",
               "text-muted",
               "text-link",
               "background-brand",
            ] {
               assert!(
                  colors.contains_key(token),
                  "{} {mode:?} {token}",
                  theme.file
               );
            }
            let brings: Vec<&str> = theme
               .wallpaper
               .iter()
               .chain(theme.decorations)
               .map(|picture| picture.path)
               .collect();
            let wallpaper = sheet.backdrop_for(mode).image.as_deref();
            assert_eq!(
               wallpaper.is_some(),
               theme.wallpaper.is_some(),
               "{} {mode:?}",
               theme.file
            );
            let rules = &sheet.for_mode(mode).elements.rules;
            for picture in rules
               .iter()
               .flat_map(|rule| {
                  rule
                     .style
                     .content_image
                     .as_deref()
                     .into_iter()
                     .chain(rule.style.content_picks.iter().map(String::as_str))
               })
               .chain(wallpaper)
            {
               assert!(brings.contains(&picture), "{} {picture}", theme.file);
               used.insert(picture.to_owned());
            }
         }
         for picture in theme.decorations {
            assert!(
               used.contains(picture.path),
               "{} never shows {}",
               theme.file,
               picture.path
            );
         }
      }
   }

   /// Text has to be readable, on the surfaces of the theme at least.
   #[test]
   fn text_of_the_built_in_themes_has_contrast() {
      for theme in &BUILT_IN {
         let sheet = parse_theme_sheet(theme.css, theme.file, None, &Default::default());
         for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let colors = &sheet.for_mode(mode).semantic_colors;
            for surface in [
               "background-base-lowest",
               "background-base-lower",
               "chat-background-default",
               "background-floating",
            ] {
               for (text, least) in [
                  ("text-strong", 7.0),
                  ("text-default", 7.0),
                  ("text-muted", 4.5),
                  ("text-link", 4.5),
               ] {
                  let ratio = colors[text].contrast_ratio(colors[surface]);
                  assert!(
                     ratio >= least,
                     "{} {mode:?} {text} on {surface} has {ratio:.2}",
                     theme.file
                  );
               }
            }
         }
      }
   }

   #[test]
   fn built_in_themes_are_found_by_their_file() {
      assert_eq!(
         built_in("blue-hour.theme.css").map(|t| t.file),
         Some("blue-hour.theme.css")
      );
      assert!(built_in("blue-hour").is_none());
      assert!(built_in(NEW_YEAR).is_some_and(|theme| theme.wallpaper.is_some()));
   }
}
