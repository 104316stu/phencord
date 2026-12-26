//! Colors and sizes of the card, the same for macOS and Windows.

use super::PromptTone;

/// RGBA color in 0..=255 channels with alpha in 0.0..=1.0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Color {
   pub(super) r: u8,
   pub(super) g: u8,
   pub(super) b: u8,
   pub(super) a: f64,
}

impl Color {
   pub(super) const fn rgb(r: u8, g: u8, b: u8) -> Self {
      Self { r, g, b, a: 1.0 }
   }

   pub(super) const fn of([r, g, b]: [u8; 3]) -> Self {
      Self::rgb(r, g, b)
   }

   pub(super) const fn alpha(self, a: f64) -> Self {
      Self { a, ..self }
   }

   #[cfg(target_os = "macos")]
   pub(super) fn rf(self) -> f64 {
      f64::from(self.r) / 255.0
   }

   #[cfg(target_os = "macos")]
   pub(super) fn gf(self) -> f64 {
      f64::from(self.g) / 255.0
   }

   #[cfg(target_os = "macos")]
   pub(super) fn bf(self) -> f64 {
      f64::from(self.b) / 255.0
   }

   /// Packs RGB into Win32 `COLORREF` (`0x00BBGGRR`), as it looks over `card`.
   /// GDI knows no alpha.
   #[cfg(any(target_os = "windows", test))]
   pub(super) fn colorref_over(self, card: Self) -> u32 {
      let a = self.a.clamp(0.0, 1.0);
      let blend = |fg: u8, bg: u8| -> u32 {
         ((f64::from(fg) * a + f64::from(bg) * (1.0 - a)).round() as u32).min(255)
      };
      let r = blend(self.r, card.r);
      let g = blend(self.g, card.g);
      let b = blend(self.b, card.b);
      (b << 16) | (g << 8) | r
   }
}

/// A small box or circle with something in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Chip {
   pub(super) fill:   Color,
   pub(super) border: Color,
   pub(super) text:   Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Button {
   pub(super) fill:  Color,
   pub(super) hover: Color,
   pub(super) busy:  Color,
   pub(super) text:  Color,
   /// Text on `busy`.
   pub(super) faint: Color,
}

/// All colors of the card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Palette {
   pub(super) card:           Color,
   pub(super) border:         Color,
   pub(super) title:          Color,
   pub(super) body:           Color,
   /// Instead of `body` and `muted` when there is a picture behind them.
   pub(super) on_picture:     [Color; 2],
   pub(super) muted:          Color,
   pub(super) error:          Color,
   pub(super) success:        Color,
   /// The version that is there now, or what a badge is about.
   pub(super) pill:           Chip,
   pub(super) pill_new:       Chip,
   pub(super) pill_warning:   Chip,
   pub(super) pill_success:   Chip,
   /// The circle with the icon.
   pub(super) medal:          Chip,
   pub(super) medal_warning:  Chip,
   pub(super) medal_success:  Chip,
   pub(super) medal_error:    Chip,
   pub(super) track:          Color,
   pub(super) track_fill:     Color,
   pub(super) track_shimmer:  Color,
   pub(super) track_done:     Color,
   pub(super) primary:        Button,
   pub(super) done:           Button,
   pub(super) secondary:      Button,
   pub(super) close:          Color,
   pub(super) close_hover:    Color,
   pub(super) close_hover_bg: Color,
}

impl Palette {
   pub(super) fn medal_for(&self, tone: PromptTone, is_error: bool, is_info: bool) -> Chip {
      match tone {
         _ if is_error => self.medal_error,
         _ if is_info => self.medal,
         PromptTone::Update | PromptTone::Holiday => self.medal,
         PromptTone::Warning => self.medal_warning,
         PromptTone::Success => self.medal_success,
      }
   }

   pub(super) fn pill_for(&self, tone: PromptTone) -> Chip {
      match tone {
         PromptTone::Update | PromptTone::Holiday => self.pill_new,
         PromptTone::Warning => self.pill_warning,
         PromptTone::Success => self.pill_success,
      }
   }
}

/// Lines of a snowflake around its middle, `y` goes down.
pub(super) fn snowflake() -> impl Iterator<Item = [[f64; 2]; 3]> {
   const ARM: f64 = 8.0;
   // From the end of a twig to the arm and out again.
   const TWIG: [f64; 2] = [2.5, 6.6];
   const FORK: f64 = 4.1;
   (0..6).flat_map(|arm| {
      let (sin, cos) = (f64::from(arm) * std::f64::consts::FRAC_PI_3).sin_cos();
      let turned = move |[side, out]: [f64; 2]| [side * cos + out * sin, side * sin - out * cos];
      [
         [[0.0, 0.0], [0.0, ARM / 2.0], [0.0, ARM]].map(turned),
         [[-TWIG[0], TWIG[1]], [0.0, FORK], TWIG].map(turned),
      ]
   })
}

pub(super) const CARD_RADIUS: f64 = 12.0;
pub(super) const BUTTON_RADIUS: f64 = 8.0;
pub(super) const PILL_RADIUS: f64 = 5.0;
pub(super) const CLOSE_RADIUS: f64 = 6.0;
pub(super) const PROGRESS_HEIGHT: f64 = 5.0;

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_colorref_is_packed_backwards_and_blended_over_the_card() {
      let card = Color::rgb(0x24, 0x24, 0x29);
      assert_eq!(card.colorref_over(card), 0x0029_2424);
      let blurple = Color::rgb(0x58, 0x65, 0xF2);
      assert_eq!(blurple.colorref_over(card), 0x00F2_6558);
      assert_eq!(blurple.alpha(0.0).colorref_over(card), 0x0029_2424);
      assert_eq!(blurple.alpha(0.5).colorref_over(card), 0x008E_453E);
   }
}
