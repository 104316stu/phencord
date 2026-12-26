//! The words beside the bird: which letters they have, and how large they can
//! be in the room between the wing and the card.

use gpui::{
   App,
   Font,
   FontWeight,
   Pixels,
   SharedString,
   TextRun,
   Window,
   font,
   px,
};

use crate::picture::paper::{
   TAG_ROOM,
   label_room,
};

/// The first one that is on this computer is taken. Bahnschrift is on every
/// Windows and DIN Alternate on every Mac.
const NARROW: [&str; 7] = [
   "Bahnschrift",
   "DIN Alternate",
   "Barlow Semi Condensed",
   "Roboto Condensed",
   "Ubuntu Condensed",
   "Noto Sans Condensed",
   "DejaVu Sans Condensed",
];
const PLAIN: [&str; 8] = [
   "Segoe UI Variable Text",
   "Segoe UI",
   ".SystemUIFont",
   "Adwaita Sans",
   "Cantarell",
   "Ubuntu",
   "Noto Sans",
   "DejaVu Sans",
];
const TECHNICAL: [&str; 6] = [
   "Cascadia Mono",
   "Consolas",
   "Menlo",
   "Ubuntu Mono",
   "Noto Sans Mono",
   "DejaVu Sans Mono",
];

#[derive(Clone)]
pub(crate) struct Fonts {
   pub narrow:    Font,
   pub plain:     Font,
   pub technical: Font,
}

impl Fonts {
   pub fn of_this_computer(cx: &App) -> Self {
      let there = cx.text_system().all_font_names();
      let first = |names: &[&'static str]| {
         let is_there = |name: &&&'static str| there.iter().any(|known| known == **name);
         // The system's own one is not in the list of names.
         font(
            names
               .iter()
               .find(is_there)
               .copied()
               .unwrap_or(".SystemUIFont"),
         )
      };
      let plain = if cfg!(target_os = "macos") {
         font(".SystemUIFont")
      } else {
         first(&PLAIN)
      };
      Self {
         narrow: Font {
            weight: FontWeight::BOLD,
            ..first(&NARROW)
         },
         plain,
         technical: first(&TECHNICAL),
      }
   }
}

/// One text in one size.
struct Words<'a> {
   text: &'a str,
   font: &'a Font,
   size: Pixels,
}

impl Words<'_> {
   /// How many lines it takes, and the widest of them.
   fn lines(&self, width: Option<Pixels>, window: &Window) -> (usize, Pixels) {
      let run = TextRun {
         len:              self.text.len(),
         font:             self.font.clone(),
         color:            gpui::black(),
         background_color: None,
         underline:        None,
         strikethrough:    None,
      };
      let text = SharedString::from(self.text.to_owned());
      let system = window.text_system();
      let shaped = system.shape_text(text, self.size, &[run], width, None);
      let mut count = 0;
      let mut widest = Pixels::ZERO;
      for line in shaped.unwrap_or_default() {
         count += line.wrap_boundaries().len() + 1;
         widest = widest.max(line.width());
      }
      (count, widest)
   }

   /// The narrowest column that does not need more lines, so that they are
   /// about equally long. Returns the number of lines and the width.
   fn balance(&self, room: Pixels, window: &Window) -> (usize, Pixels) {
      let room = room - SLACK;
      let (count, widest) = self.lines(Some(room), window);
      if count < 2 {
         return (count, widest.min(room) + SLACK);
      }
      let [mut low, mut high] = [room / (count as f32 + 1.0), room];
      while high - low > px(2.0) {
         let middle = (low + high) / 2.0;
         if self.lines(Some(middle), window).0 > count {
            low = middle;
         } else {
            high = middle;
         }
      }
      (count, high + SLACK)
   }
}

/// The layout moves the edges of a column to whole pixels of the screen. It can
/// get narrower by that, and the last word would need a line of its own.
const SLACK: Pixels = px(1.0);

/// Sizes in units of the stage.
const LARGEST_TITLE: f64 = 27.0;
const SMALLEST_TITLE: f64 = 19.0;
pub(crate) const TITLE_LINE: f32 = 1.08;
pub(crate) const TEXT_LINE: f32 = 1.42;
/// Between the wing and the card.
const ROOM: f64 = 138.0;
pub(crate) const COLUMN: f64 = 314.0;
const LABEL: f64 = 19.0;

/// How the words fit into the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Fit {
   pub title:       Pixels,
   pub title_width: Pixels,
   pub text:        Pixels,
   pub text_width:  Pixels,
   /// Below the title.
   pub gap:         Pixels,
   /// Of all the words together.
   pub height:      Pixels,
   pub label:       Pixels,
   pub tag:         Pixels,
}

/// Letters never get smaller than `least`, else nobody can read them.
pub(crate) fn letters(size: f64, least: f32, scale: f64) -> Pixels {
   px((size * scale) as f32).max(px(least))
}

/// What has to fit.
pub(crate) struct Texts<'a> {
   pub title: &'a str,
   pub text:  &'a str,
   pub label: &'a str,
   pub tag:   &'a str,
   /// How much is wound on the card, the label makes room for it.
   pub wound: f64,
}

impl Fit {
   /// Not every system has a narrow font. Long words get smaller letters, so
   /// that a title stays below the wing and a label stays on its paper.
   pub fn of(texts: &Texts, fonts: &Fonts, scale: f64, window: &Window) -> Self {
      let units = |length: f64| px((length * scale) as f32);
      let room = units(COLUMN);
      let text = letters(14.5, 12.0, scale);
      let words = Words {
         text: texts.text,
         font: &fonts.plain,
         size: text,
      };
      let (text_lines, text_width) = if texts.text.is_empty() {
         (0, room)
      } else {
         words.balance(room, window)
      };
      let gap = text * 0.55;
      let mut fit = Self {
         text,
         text_width,
         gap,
         label: shrink(
            texts.label,
            &fonts.narrow,
            units(LABEL),
            units(label_room(texts.wound)),
            window,
         ),
         tag: shrink(
            texts.tag,
            &fonts.narrow,
            letters(14.5, 12.0, scale),
            units(TAG_ROOM),
            window,
         ),
         ..Self::default()
      };
      let mut size = LARGEST_TITLE;
      loop {
         let title = Words {
            text: texts.title,
            font: &fonts.narrow,
            size: units(size),
         };
         let (lines, width) = title.balance(room, window);
         fit.title = title.size;
         fit.title_width = width;
         fit.height =
            title.size * TITLE_LINE * lines as f32 + gap + text * TEXT_LINE * text_lines as f32;
         size -= 2.0;
         if fit.height <= units(ROOM) || size < SMALLEST_TITLE {
            return fit;
         }
      }
   }
}

/// The size in which a label fits into its room.
fn shrink(text: &str, font: &Font, size: Pixels, room: Pixels, window: &Window) -> Pixels {
   if text.is_empty() {
      return size;
   }
   let (_, width) = Words { text, font, size }.lines(None, window);
   size * (room / width).min(1.0)
}
