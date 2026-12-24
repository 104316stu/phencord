//! Deleted messages that Discord does not have any more after a restart, drawn
//! as Discord draws its own. `keepDeleted` sends one element for each: a column
//! whose first child is an icon with a name that is no icon, see
//! [`LostMessage`].

use phencord_sdk::types_v2_ui::{
   UiBoxSpec,
   UiLeafElement,
};

use super::{
   builder::Builder,
   raw_div::{
      RawAnyElement,
      RawDiv,
   },
   style::{
      OVERFLOW_HIDDEN,
      POSITION_ABSOLUTE,
      POSITION_RELATIVE,
      gpui_frac,
      gpui_px,
   },
   symbols::SYMBOLS,
};

const NAME: &str = "KeepDeleted:lost:";
/// Same as of the deleted messages Discord still has: `red-430` at 15 %.
const RED: u32 = 0xF047_4726;

const PICTURE_PX: f32 = 40.0;
const PICTURE_LEFT: f32 = 16.0;
const PICTURE_TOP: f32 = 4.0;
const TEXT_LEFT: f32 = 72.0;
const TEXT_RIGHT: f32 = 48.0;
const ABOVE_AUTHOR: f32 = 17.0;
const PADDING_V: f32 = 2.0;
/// So high that the picture fits.
const AUTHOR_ROW_PX: f32 = 48.0;
const TEXT_PX: f32 = 16.0;
const LINE_PX: f32 = 22.0;
const SMALL_PX: f32 = 12.0;

/// Pictures below one message need ids of their own.
const PICTURE_IDS: [&str; 6] = [
   "pc-lost-picture-0",
   "pc-lost-picture-1",
   "pc-lost-picture-2",
   "pc-lost-picture-3",
   "pc-lost-picture-4",
   "pc-lost-picture-5",
];

/// Whom a message is from, for the first one of an author.
#[derive(Debug, PartialEq, Eq)]
struct Author<'a> {
   picture:    String,
   picture_id: &'static str,
   name:       &'a str,
   time:       &'a str,
}

/// Read from the name of the first child:
/// - `...:R:<number>:<user>:<picture>` with name, time and text after it,
/// - `...:R` with the text of one more message of the same author,
/// - `...:hint` with a small text about messages that are not drawn.
///
/// `P` instead of `R` is without the red background. A long text comes in
/// several parts.
#[derive(Debug, PartialEq, Eq)]
struct LostMessage<'a> {
   red:    bool,
   hint:   bool,
   author: Option<Author<'a>>,
   text:   String,
}

fn name_of(spec: &UiBoxSpec) -> Option<&str> {
   match spec.children.first()? {
      UiLeafElement::Icon(icon) => icon.icon_name.strip_prefix(NAME),
      _ => None,
   }
}

pub(crate) fn is_one(spec: &UiBoxSpec) -> bool {
   name_of(spec).is_some()
}

fn read(spec: &UiBoxSpec) -> Option<LostMessage<'_>> {
   let mut parts = name_of(spec)?.split(':');
   let (red, hint) = match parts.next()? {
      "R" => (true, false),
      "P" => (false, false),
      "hint" => (false, true),
      _ => return None,
   };
   let mut texts = spec.children[1..].iter().filter_map(|child| {
      match child {
         UiLeafElement::Text(text) => Some(text.text.as_str()),
         _ => None,
      }
   });
   let author = match parts.next() {
      Some(number) => {
         Some(Author {
            picture_id: PICTURE_IDS.get(number.parse::<usize>().ok()?)?,
            picture:    picture_url(parts.next()?.parse().ok()?, parts.next()?),
            name:       texts.next()?,
            time:       texts.next()?,
         })
      },
      None => None,
   };
   Some(LostMessage {
      red,
      hint,
      author,
      text: texts.collect(),
   })
}

/// The picture of a user, or Discord's default one if `hash` is none.
fn picture_url(user: u64, hash: &str) -> String {
   const CDN: &str = "https://cdn.discordapp.com";
   let hex = hash.strip_prefix("a_").unwrap_or(hash);
   if hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
      return format!("{CDN}/avatars/{user}/{hash}.png?size=80");
   }
   format!("{CDN}/embed/avatars/{}.png", (user >> 22) % 6)
}

/// The element for the message in `spec`, as wide as what it is put into.
pub(crate) fn build(spec: &UiBoxSpec) -> Option<RawAnyElement> {
   let message = read(spec)?;
   let b = Builder::new(SYMBOLS.get()?);
   let above = if message.author.is_some() {
      ABOVE_AUTHOR
   } else {
      0.0
   };
   let row = b.style_div(b.v_stack(0.0), |s| {
      s.position(POSITION_RELATIVE);
      s.flex_shrink(0.0);
      s.margin(above, 0.0, 0.0, 0.0);
      s.padding(PADDING_V, TEXT_RIGHT, PADDING_V, TEXT_LEFT);
      if message.author.is_some() {
         s.min_height(gpui_px(AUTHOR_ROW_PX));
      }
      if message.red {
         s.bg(crate::theme_hook::rgba_u32_to_hsla(RED));
      }
   });
   let row = match &message.author {
      Some(author) => {
         let row = b.push_div(row, picture(&b, author));
         b.push_div(row, title(&b, author)?)
      },
      None => row,
   };
   let (px, color) = if message.hint {
      (SMALL_PX, b.pal.text_muted)
   } else {
      (TEXT_PX, b.pal.text_primary)
   };
   let text = b.style_div(b.raw_div(), |s| {
      s.width(gpui_frac(1.0));
      s.min_width(gpui_px(0.0));
      s.font_size(px);
      s.line_height(LINE_PX);
      s.text_color(color);
   });
   let text = b.push_owned_str(text, &message.text)?;
   Some(b.div_into_any(b.push_div(row, text)))
}

fn title(b: &Builder, author: &Author<'_>) -> Option<RawDiv> {
   let name = b.style_div(b.raw_div(), |s| {
      s.font_size(TEXT_PX);
      s.line_height(LINE_PX);
      s.font_weight(500.0);
      s.text_color(b.pal.text_strong);
   });
   let time = b.style_div(b.raw_div(), |s| {
      s.font_size(SMALL_PX);
      s.line_height(LINE_PX);
      s.text_color(b.pal.text_muted);
      s.flex_shrink(0.0);
   });
   let name = b.push_owned_str(name, author.name)?;
   let time = b.push_owned_str(time, author.time)?;
   Some(b.push_div(b.push_div(b.h_row(8.0, false, false), name), time))
}

fn picture(b: &Builder, author: &Author<'_>) -> RawDiv {
   let radius = PICTURE_PX / 2.0;
   let slot = b.style_div(b.raw_div(), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(PICTURE_TOP, 0.0, 0.0, PICTURE_LEFT);
      s.size(gpui_px(PICTURE_PX), gpui_px(PICTURE_PX));
      s.corner_radii(radius, radius, radius, radius);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      s.bg(b.pal.card_bg_subtle);
   });
   match b.new_img_div(author.picture_id, &author.picture, PICTURE_PX, radius) {
      Some(image) => b.push_div(slot, image),
      None => slot,
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::types_v2_ui::{
      UiIconSpec,
      UiTextSpec,
   };

   use super::*;

   const HASH: &str = "0123456789abcdef0123456789abcdef";

   fn spec(name: &str, texts: &[&str]) -> UiBoxSpec {
      let icon = UiLeafElement::Icon(UiIconSpec {
         icon_name: name.to_owned(),
         size_px:   None,
         color:     None,
         tooltip:   None,
      });
      let texts = texts.iter().map(|text| {
         UiLeafElement::Text(UiTextSpec {
            text:         (*text).to_owned(),
            color:        None,
            font_size_px: None,
            bold:         false,
            tooltip:      None,
         })
      });
      UiBoxSpec {
         gap_px:     None,
         padding_px: None,
         children:   std::iter::once(icon).chain(texts).collect(),
      }
   }

   #[test]
   fn reads_what_the_plugin_sends() {
      let first = spec(&format!("KeepDeleted:lost:R:1:4194304:{HASH}"), &[
         "Name", "17:59", "a long ", "text\nb",
      ]);
      assert!(is_one(&first));
      assert_eq!(
         read(&first),
         Some(LostMessage {
            red:    true,
            hint:   false,
            author: Some(Author {
               picture:    format!("https://cdn.discordapp.com/avatars/4194304/{HASH}.png?size=80"),
               picture_id: "pc-lost-picture-1",
               name:       "Name",
               time:       "17:59",
            }),
            text:   "a long text\nb".to_owned(),
         })
      );
      let more = spec("KeepDeleted:lost:P", &["more"]);
      let more = read(&more).unwrap();
      assert!(!more.red && !more.hint && more.author.is_none());
      assert!(read(&spec("KeepDeleted:lost:hint", &["3"])).unwrap().hint);
   }

   #[test]
   fn leaves_everything_else_alone() {
      assert!(!is_one(&spec("KeepDeleted:overlay", &[])));
      assert!(!is_one(&spec("Trash", &["a"])));
      for bad in ["X", "R:6:1:", "R:0:x:", "R:0"] {
         let bad = spec(&format!("KeepDeleted:lost:{bad}"), &["a", "b", "c"]);
         assert_eq!(read(&bad), None);
      }
      assert_eq!(read(&spec("KeepDeleted:lost:R:0:1:", &["name"])), None);
   }

   #[test]
   fn pictures_only_come_from_discord() {
      for bad in ["", "../x", "a_", &format!("{HASH}/"), &format!("b_{HASH}")] {
         assert_eq!(
            picture_url(4_194_304, bad),
            "https://cdn.discordapp.com/embed/avatars/1.png",
            "{bad}"
         );
      }
      assert!(picture_url(1, &format!("a_{HASH}")).contains("/avatars/1/a_0"));
   }
}
