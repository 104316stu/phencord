//! What is on the card on Windows. Shapes go to the canvas at once, texts are
//! collected for GDI, which draws them over everything else.

use super::{
   PromptHeaderMeta,
   PromptProgress,
   PromptTone,
   canvas::Canvas,
   layout::{
      PromptHit,
      PromptLayout,
      PromptRect,
   },
   skin::Skin,
   style::{
      BUTTON_RADIUS,
      CARD_RADIUS,
      CLOSE_RADIUS,
      Color,
      PILL_RADIUS,
      PROGRESS_HEIGHT,
      Palette,
      snowflake,
   },
};

#[derive(Clone, Debug)]
pub(super) enum WinRenderMode {
   Plain {
      title: String,
      body:  String,
   },
   Prompt {
      tone:               PromptTone,
      title:              String,
      header_meta:        PromptHeaderMeta,
      body:               String,
      primary_label:      String,
      secondary_label:    Option<String>,
      single_button:      bool,
      show_close:         bool,
      progress:           PromptProgress,
      is_busy:            bool,
      is_error:           bool,
      is_complete:        bool,
      hover:              PromptHit,
      displayed_progress: f64,
      shimmer_pos:        f64,
      icon_bob_px:        f64,
      medallion_pulse:    f64,
   },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Align {
   Left,
   Center,
   Right,
   /// Over several lines.
   Paragraph,
}

/// How a text looks, sizes in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Font {
   pub(super) size:   f64,
   /// 400 is regular, 700 is bold.
   pub(super) weight: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Text {
   pub(super) text:  String,
   pub(super) rect:  PromptRect,
   pub(super) font:  Font,
   pub(super) color: Color,
   pub(super) align: Align,
}

const TITLE: Font = Font {
   size:   15.0,
   weight: 700,
};
const BODY: Font = Font {
   size:   13.0,
   weight: 400,
};
const STATUS: Font = Font {
   size:   13.0,
   weight: 500,
};
const SMALL: Font = Font {
   size:   12.0,
   weight: 500,
};
const SMALL_STRONG: Font = Font {
   size:   12.0,
   weight: 600,
};
const LABEL: Font = Font {
   size:   13.5,
   weight: 600,
};

struct Card<'a, 'b> {
   canvas:  &'a mut Canvas<'b>,
   palette: &'a Palette,
   texts:   Vec<Text>,
}

/// Draws the shapes of a card of `width` by `height` points and returns its
/// texts. `width_of` measures one. Windows 11 rounds the window itself and
/// draws the border, the card does it where that is not so.
pub(super) fn draw(
   canvas: &mut Canvas<'_>,
   skin: &Skin,
   mode: &WinRenderMode,
   [width, height]: [f64; 2],
   has_border: bool,
   width_of: &dyn Fn(&str, Font) -> f64,
) -> Vec<Text> {
   let palette = &skin.palette;
   canvas.cover(skin.picture.as_ref(), palette.card);
   if !has_border {
      let all = PromptRect::new(0.0, 0.0, width, height);
      canvas.round_box(
         all,
         CARD_RADIUS,
         palette.card.alpha(0.0),
         Some(palette.border),
      );
   }
   let mut card = Card {
      canvas,
      palette,
      texts: Vec::new(),
   };
   match mode {
      WinRenderMode::Plain { title, body } => {
         let icon = PromptRect::new(14.0, 26.0, 32.0, 32.0);
         card.medal(icon, PromptTone::Update, false, true, 0.0, 0.0);
         let line = PromptRect::new(56.0, 14.0, width - 70.0, 20.0);
         card.text(title, line, TITLE, palette.title, Align::Left);
         let rest = PromptRect::new(56.0, 36.0, width - 70.0, height - 46.0);
         card.text(body, rest, BODY, palette.body, Align::Paragraph);
      },
      WinRenderMode::Prompt {
         tone,
         title,
         header_meta,
         body,
         primary_label,
         secondary_label,
         single_button,
         show_close,
         progress,
         is_busy,
         is_error,
         is_complete,
         hover,
         displayed_progress,
         shimmer_pos,
         icon_bob_px,
         medallion_pulse,
      } => {
         let layout = PromptLayout::STANDARD;
         card.medal(
            layout.medallion,
            *tone,
            *is_error,
            false,
            *icon_bob_px,
            *medallion_pulse,
         );
         let line = if *show_close {
            layout.title
         } else {
            layout.title_no_close
         };
         card.text(title, line, TITLE, palette.title, Align::Left);
         card.pills(layout.pills_row, header_meta, *tone, width_of);
         if *show_close {
            card.close(layout.close_btn, *hover == PromptHit::CloseButton);
         }
         if matches!(progress, PromptProgress::Hidden) {
            let color = if *is_error {
               palette.error
            } else {
               palette.body
            };
            card.text(body, layout.body, BODY, color, Align::Paragraph);
         } else {
            let meta = match progress {
               PromptProgress::Determinate { meta, .. } => meta.as_deref(),
               _ => None,
            };
            let row = layout.status_row;
            let meta_width = if meta.is_some() { 136.0 } else { 0.0 };
            let color = if *is_complete {
               palette.success
            } else {
               palette.title
            };
            let left = PromptRect::new(row.x, row.y, row.width - meta_width, row.height);
            card.text(body, left, STATUS, color, Align::Left);
            if let Some(meta) = meta {
               let end = row.x + row.width - meta_width;
               let right = PromptRect::new(end, row.y, meta_width, row.height);
               card.text(meta, right, SMALL, palette.muted, Align::Right);
            }
            card.progress(
               layout.progress_track,
               progress,
               *displayed_progress,
               *shimmer_pos,
            );
         }

         let is_done = *is_complete || *tone == PromptTone::Success;
         let button = if is_done {
            &palette.done
         } else {
            &palette.primary
         };
         let (fill, text) = if *is_busy {
            (button.busy, button.faint)
         } else if *hover == PromptHit::PrimaryButton && !*is_complete {
            (button.hover, button.text)
         } else {
            (button.fill, button.text)
         };
         let place = if *single_button {
            layout.full_primary_btn
         } else {
            layout.primary_btn
         };
         card.button(place, primary_label, fill, text);
         if let Some(label) = secondary_label.as_deref().filter(|_| !*single_button) {
            let button = &palette.secondary;
            let fill = if *hover == PromptHit::SecondaryButton {
               button.hover
            } else {
               button.fill
            };
            card.button(layout.secondary_btn, label, fill, button.text);
         }
      },
   }
   card.texts
}

impl Card<'_, '_> {
   fn text(&mut self, text: &str, rect: PromptRect, font: Font, color: Color, align: Align) {
      if !text.is_empty() {
         self.texts.push(Text {
            text: text.to_owned(),
            rect,
            font,
            color,
            align,
         });
      }
   }

   fn button(&mut self, place: PromptRect, label: &str, fill: Color, text: Color) {
      self.canvas.round_box(place, BUTTON_RADIUS, fill, None);
      let inside = PromptRect::new(place.x + 8.0, place.y, place.width - 16.0, place.height);
      self.text(label, inside, LABEL, text, Align::Center);
   }

   fn close(&mut self, place: PromptRect, is_hovered: bool) {
      let mut color = self.palette.close;
      if is_hovered {
         color = self.palette.close_hover;
         let fill = self.palette.close_hover_bg;
         self.canvas.round_box(place, CLOSE_RADIUS, fill, None);
      }
      let [x, y] = middle(place);
      let end = 4.2;
      for side in [-end, end] {
         let line = [[x - end, y - side], [x + end, y + side]];
         self.canvas.line(&line, 1.6, color);
      }
   }

   fn pills(
      &mut self,
      row: PromptRect,
      meta: &PromptHeaderMeta,
      tone: PromptTone,
      width_of: &dyn Fn(&str, Font) -> f64,
   ) {
      let (left, right, has_arrow) = match meta {
         PromptHeaderMeta::VersionTransition { current, target } => (current, target, true),
         PromptHeaderMeta::StatusBadges { subject, status } => (subject, status, false),
      };
      let end = row.x + row.width;
      let mut x = row.x;
      if !left.is_empty() {
         let most = if has_arrow { 108.0 } else { 156.0 };
         let width = (width_of(left, SMALL).ceil() + 12.0).min(most);
         let place = PromptRect::new(x, row.y, width, row.height);
         let pill = self.palette.pill;
         self
            .canvas
            .round_box(place, PILL_RADIUS, pill.fill, Some(pill.border));
         self.text(left, place, SMALL, pill.text, Align::Center);
         x += width;
         if has_arrow && !right.is_empty() && x + 20.0 < end {
            let place = PromptRect::new(x + 4.0, row.y, 14.0, row.height);
            self.text("→", place, SMALL, self.palette.muted, Align::Center);
            x += 22.0;
         } else {
            x += 6.0;
         }
      }
      if !right.is_empty() && x + 28.0 <= end {
         let width = (width_of(right, SMALL_STRONG).ceil() + 14.0).min(end - x);
         let place = PromptRect::new(x, row.y, width, row.height);
         let pill = self.palette.pill_for(tone);
         self
            .canvas
            .round_box(place, PILL_RADIUS, pill.fill, Some(pill.border));
         self.text(right, place, SMALL_STRONG, pill.text, Align::Center);
      }
   }

   fn progress(
      &mut self,
      track: PromptRect,
      progress: &PromptProgress,
      displayed: f64,
      shimmer: f64,
   ) {
      let radius = PROGRESS_HEIGHT / 2.0;
      self
         .canvas
         .round_box(track, radius, self.palette.track, None);
      let (x, width, color) = match progress {
         PromptProgress::Hidden => return,
         PromptProgress::Complete => (track.x, track.width, self.palette.track_done),
         PromptProgress::Determinate { .. } => {
            let part = displayed.clamp(0.0, 1.0);
            if part <= 0.0 {
               return;
            }
            let width = (track.width * part).max(PROGRESS_HEIGHT);
            (track.x, width, self.palette.track_fill)
         },
         PromptProgress::Indeterminate => {
            let width = 96.0;
            let x = track.x + (track.width - width) * shimmer;
            (x, width, self.palette.track_shimmer)
         },
      };
      let bar = PromptRect::new(x, track.y, width, track.height);
      self.canvas.round_box(bar, radius, color, None);
   }

   fn medal(
      &mut self,
      place: PromptRect,
      tone: PromptTone,
      is_error: bool,
      is_info: bool,
      bob: f64,
      pulse: f64,
   ) {
      let mut chip = self.palette.medal_for(tone, is_error, is_info);
      if !is_error && !is_info && tone == PromptTone::Update {
         chip.fill.a = (chip.fill.a + pulse * 0.08).clamp(0.14, 0.30);
      }
      let radius = place.width / 2.0;
      self
         .canvas
         .round_box(place, radius, chip.fill, Some(chip.border));
      let [x, y] = middle(place);
      let mut line = |points: &[[f64; 2]], width: f64| {
         let points: Vec<_> = points.iter().map(|[dx, dy]| [x + dx, y + dy]).collect();
         self.canvas.line(&points, width, chip.text);
      };
      if is_error {
         line(&[[0.0, -5.5], [0.0, 1.5]], 2.1);
         line(&[[0.0, 5.5], [0.0, 5.6]], 2.4);
         return;
      }
      if is_info {
         line(&[[0.0, -4.8], [0.0, -4.7]], 2.4);
         line(&[[0.0, -1.4], [0.0, 5.6]], 2.1);
         return;
      }
      match tone {
         PromptTone::Success => line(&[[-5.5, 0.2], [-1.6, 4.2], [5.8, -4.0]], 2.1),
         PromptTone::Warning => {
            line(&[[0.0, -7.0], [7.2, 5.8], [-7.2, 5.8], [0.0, -7.0]], 1.65);
            line(&[[0.0, -2.6], [0.0, 0.8]], 1.7);
            line(&[[0.0, 3.2], [0.0, 3.3]], 1.9);
         },
         PromptTone::Holiday => snowflake().for_each(|points| line(&points, 1.5)),
         PromptTone::Update => {
            line(&[[0.0, bob - 6.0], [0.0, bob + 2.2]], 1.9);
            line(
               &[[-4.0, bob - 1.4], [0.0, bob + 2.7], [4.0, bob - 1.4]],
               1.9,
            );
            line(&[[-5.5, 5.8], [5.5, 5.8]], 1.8);
         },
      }
   }
}

fn middle(place: PromptRect) -> [f64; 2] {
   [place.x + place.width / 2.0, place.y + place.height / 2.0]
}

#[cfg(test)]
#[path = "win_card_tests.rs"]
mod tests;
