//! Colors of the small window on a card.

use phencord_backdrop::card::CardLook;
use phencord_themes::css::{
   ModeSheet,
   ThemeMode,
};

/// Discord's own colors, for what a theme leaves alone.
const DARK: CardLook = CardLook {
   window:  [0x12, 0x12, 0x14],
   chat:    [0x1A, 0x1A, 0x1E],
   message: [0x22, 0x23, 0x27],
   strong:  [0xF5, 0xF5, 0xF6],
   text:    [0xDF, 0xE0, 0xE2],
   muted:   [0x94, 0x95, 0x9C],
   accent:  [0x58, 0x65, 0xF2],
   link:    [0x7B, 0xB0, 0xF5],
   cover:   1.0,
   dim:     0.0,
};
const LIGHT: CardLook = CardLook {
   window:  [0xEF, 0xEF, 0xF1],
   chat:    [0xFB, 0xFB, 0xFB],
   message: [0xFF, 0xFF, 0xFF],
   strong:  [0x1C, 0x1D, 0x22],
   text:    [0x32, 0x33, 0x3A],
   muted:   [0x68, 0x69, 0x72],
   accent:  [0x58, 0x65, 0xF2],
   link:    [0x00, 0x6B, 0xE0],
   cover:   1.0,
   dim:     0.0,
};
/// The card is small, with all of the theme's cover and shade over it a
/// wallpaper would hardly be seen.
const COVER_SHARE: f32 = 0.70;
const DIM_SHARE: f32 = 0.5;

pub(super) fn of_discord(mode: ThemeMode) -> CardLook {
   match mode {
      ThemeMode::Dark => DARK,
      ThemeMode::Light => LIGHT,
   }
}

pub(super) fn of_sheet(sheet: &ModeSheet, mode: ThemeMode) -> CardLook {
   let own = of_discord(mode);
   let color = |names: &[&str], or: [u8; 3]| {
      names
         .iter()
         .find_map(|name| sheet.semantic_colors.get(*name))
         .map_or(or, |color| [color.r, color.g, color.b])
   };
   CardLook {
      window:  color(&["background-base-lowest"], own.window),
      chat:    color(&["background-base-lower"], own.chat),
      message: color(
         &["chat-background-default", "background-base-low"],
         own.message,
      ),
      strong:  color(&["text-strong"], own.strong),
      text:    color(&["text-default"], own.text),
      muted:   color(&["text-muted"], own.muted),
      accent:  color(&["background-brand", "text-brand"], own.accent),
      link:    color(&["text-link"], own.link),
      cover:   sheet.backdrop.opacity.unwrap_or(0.72) * COVER_SHARE,
      dim:     sheet.backdrop.dim.unwrap_or(0.0) * DIM_SHARE,
   }
}

/// A picture that is no theme yet, its colors are not known.
pub(super) fn of_picture(mode: ThemeMode) -> CardLook {
   CardLook {
      cover: 0.42,
      dim: 0.05,
      ..of_discord(mode)
   }
}
