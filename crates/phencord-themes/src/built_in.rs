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
      "shade.webp",
      "shade-light.webp",
      "shade-side.webp",
      "shade-side-light.webp",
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
   use phencord_backdrop::{
      DecodedImage,
      picture::decode_picture_bytes,
   };

   use super::*;
   use crate::{
      Color,
      css::{
         ModeSheet,
         ThemeMode,
         parse_theme_sheet,
      },
      elements::{
         RuleTarget,
         SegmentKind,
      },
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

   /// What the theme puts behind the text of the element `id`.
   fn shade_behind(sheet: &ModeSheet, id: &str) -> String {
      sheet
         .elements
         .rules
         .iter()
         .rfind(|rule| {
            let last = rule.selector.segments.last().map(|segment| &segment.kind);
            rule.selector.target == RuleTarget::Before
               && matches!(last, Some(SegmentKind::Id(own)) if own.matches(id))
         })
         .and_then(|rule| rule.style.content_image.clone())
         .unwrap_or_else(|| panic!("nothing lies behind the text of {id}"))
   }

   /// The colors of a picture in squares as high as a line of small text.
   fn squares(picture: &DecodedImage) -> Vec<[f32; 3]> {
      const SIDE: usize = 24;
      let (width, height) = (picture.width as usize, picture.height as usize);
      let mut squares = Vec::new();
      for y in (0..=height - SIDE).step_by(SIDE) {
         for x in (0..=width - SIDE).step_by(SIDE) {
            let mut sum = [0.0; 3];
            for row in y..y + SIDE {
               let start = (row * width + x) * 4;
               for pixel in picture.rgba[start..start + SIDE * 4].as_chunks::<4>().0 {
                  (0..3).for_each(|i| sum[i] += f32::from(pixel[i]));
               }
            }
            squares.push(sum.map(|sum| sum / (SIDE * SIDE) as f32));
         }
      }
      squares
   }

   /// The sweater has bright figures. Where lines begin, the shades have to
   /// calm it down so far that quiet text keeps most of the contrast it has
   /// without a wallpaper. They have the color of the window itself, so without
   /// one nobody sees them.
   #[test]
   fn quiet_text_of_new_year_stands_out_from_the_sweater() {
      let theme = built_in(NEW_YEAR).expect("the theme");
      let sheet = parse_theme_sheet(theme.css, theme.file, None, &Default::default());
      let picture = |path: &str| {
         let mut files = theme.wallpaper.iter().chain(theme.decorations);
         let file = files.find(|file| file.path == path).expect("a file");
         decode_picture_bytes(file.bytes).expect("a picture")
      };
      for mode in [ThemeMode::Dark, ThemeMode::Light] {
         let colors = &sheet.for_mode(mode).semantic_colors;
         let backdrop = sheet.backdrop_for(mode);
         let sweater = squares(&picture(backdrop.image.as_deref().expect("a wallpaper")));
         let shows: f32 = 1.0 - backdrop.opacity.expect("an opacity");
         let text = colors["text-muted"];
         // The channel list has fewer layers of the window under it than the
         // rest, the powers are those of `theme_paint/backdrop.rs`.
         for (id, surface, layers) in [
            ("sidebar-nav", "background-base-lowest", 0.75),
            ("chat-messages", "background-base-lower", 1.0),
            ("member-list", "background-base-lower", 1.0),
            ("friends-main", "background-base-lower", 1.0),
            ("friends-active-now", "background-base-lower", 1.0),
         ] {
            let surface = colors[surface];
            let shade = picture(&shade_behind(sheet.for_mode(mode), id));
            let own = [surface.r, surface.g, surface.b];
            assert!(
               shade
                  .rgba
                  .as_chunks::<4>()
                  .0
                  .iter()
                  .all(|pixel| pixel[..3] == own),
               "{mode:?} {id} has a shade in another color than the window"
            );
            let shows = shows.powf(layers) * (1.0 - f32::from(shade.rgba[3]) / 255.0);
            let mut ratios: Vec<f32> = sweater
               .iter()
               .map(|square| {
                  let [r, g, b] = [0, 1, 2].map(|i| {
                     (square[i] * shows + f32::from(own[i]) * (1.0 - shows)).round() as u8
                  });
                  text.contrast_ratio(Color { r, g, b, ..surface })
               })
               .collect();
            ratios.sort_by(f32::total_cmp);
            // A few stitches of the brightest yarn may be brighter.
            let ratio = ratios[ratios.len() / 20];
            let least = 4.5_f32.max(text.contrast_ratio(surface) * 0.72);
            assert!(
               ratio >= least,
               "{mode:?} {id} has {ratio:.2}, not {least:.2}"
            );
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
