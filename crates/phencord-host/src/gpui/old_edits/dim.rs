//! The colours of old versions.

use crate::theme_hook::Hsla;

/// `filter: brightness(80%)` in Vencord, for dark themes.
const BRIGHTNESS: f32 = 0.8;
/// `opacity: 0.5`, for light ones.
const OPACITY: f32 = 0.5;

/// `color` in an old version, where `text` is the colour of normal text.
pub(crate) fn dim(mut color: Hsla, text: Hsla) -> Hsla {
   if text[2] >= 0.5 {
      color[2] *= BRIGHTNESS;
   } else {
      color[3] *= OPACITY;
   }
   color
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn is_darker_in_dark_themes_and_paler_in_light_ones() {
      let link = [0.6, 0.9, 0.5, 1.0];
      assert_eq!(dim(link, [0.0, 0.0, 0.9, 1.0]), [0.6, 0.9, 0.4, 1.0]);
      assert_eq!(dim(link, [0.0, 0.0, 0.2, 1.0]), [0.6, 0.9, 0.5, 0.5]);
   }
}
