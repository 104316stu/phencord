//! A picture of the history over everything else, with a menu like the one of
//! Discord's own pictures.

use std::{
   io::Read,
   path::Path,
   sync::PoisonError,
   time::Duration,
};

use phencord_backdrop::picture::{
   DecodedImage,
   decode_picture_bytes,
   encode_png,
};

use super::{
   LIST,
   current,
   saved,
   view,
};
use crate::{
   gpui::{
      actions::Action,
      builder::Builder,
      raw_div::RawDiv,
      style::{
         ALIGN_CENTER,
         CURSOR_POINTER,
         JUSTIFY_CENTER,
         POSITION_ABSOLUTE,
         gpui_frac,
         gpui_px,
      },
   },
   plugins::api::actions::ToastKind,
};

pub(super) const LARGE_PX: f32 = 400.0;
/// Smallest and largest side of a zoomed picture. The largest is also what
/// `clamp_img_metrics` lets through.
const ZOOMED_PX: [f32; 2] = [600.0, 1024.0];
/// Height of the buttons and the space above them.
const BUTTONS_PX: f32 = 48.0;
const MENU: [f32; 2] = [188.0, 4.0 * ITEM_PX + 2.0 * MENU_PAD];
const MENU_PAD: f32 = 8.0;
const ITEM_PX: f32 = 32.0;
const MAX_PICTURE: u64 = 8 * 1024 * 1024;

/// The picture that is shown large.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Large {
   url:  String,
   side: f32,
   /// Top left corner of the open menu, from the middle of the cover.
   menu: Option<[f32; 2]>,
}

fn with_large(change: impl FnOnce(&mut Large)) {
   if let Some(large) = &mut LIST.lock().unwrap_or_else(PoisonError::into_inner).large {
      change(large);
   }
}

pub(in crate::gpui) fn show_picture(url: String) {
   LIST.lock().unwrap_or_else(PoisonError::into_inner).large = Some(Large {
      url,
      side: LARGE_PX,
      menu: None,
   });
}

/// A click next to the picture: closes the menu first, if one is open.
pub(crate) fn close_picture() {
   let mut list = LIST.lock().unwrap_or_else(PoisonError::into_inner);
   match &mut list.large {
      Some(large) if large.menu.is_some() => large.menu = None,
      _ => list.large = None,
   }
}

/// A click on the picture: closes the menu, else zooms in or out.
pub(in crate::gpui) fn zoom_picture() {
   let window = crate::actions::window_size();
   with_large(|large| {
      if large.menu.take().is_none() {
         large.side = if large.side > LARGE_PX {
            LARGE_PX
         } else {
            zoomed(window)
         };
      }
   });
}

/// As large as fits in `window` next to the buttons and Discord's own bars.
fn zoomed(window: Option<[f32; 2]>) -> f32 {
   let [min, max] = ZOOMED_PX;
   window.map_or(min, |[width, height]| {
      (width * 0.7).min(height - 170.0).clamp(min, max)
   })
}

/// Opens the menu at the mouse. `hitbox` is that of the picture: an ID of 8
/// bytes and two rectangles, in an order that `corner` finds out.
pub(in crate::gpui) fn open_menu(hitbox: &[f32; 10]) {
   let mouse = crate::actions::mouse();
   let window = crate::actions::window_size();
   with_large(|large| {
      large.menu = Some(match (mouse, corner(hitbox, large.side)) {
         (Some(mouse), Some(corner)) => menu_at(mouse, corner, large.side, window),
         _ => [0.0, 0.0],
      });
   });
}

/// The top left corner of the picture, from the rectangle with its size.
fn corner(hitbox: &[f32; 10], side: f32) -> Option<[f32; 2]> {
   [2, 6].into_iter().find_map(|at| {
      let same = |n: f32| (n - side).abs() < 1.0;
      (same(hitbox[at + 2]) && same(hitbox[at + 3])).then(|| [hitbox[at], hitbox[at + 1]])
   })
}

/// Where the menu goes, on the other side of the mouse where the window ends.
fn menu_at(mouse: [f32; 2], picture: [f32; 2], side: f32, window: Option<[f32; 2]>) -> [f32; 2] {
   // The picture and the buttons are in the middle of the cover together.
   let middle = [
      picture[0] + side / 2.0,
      picture[1] + (side + BUTTONS_PX) / 2.0,
   ];
   std::array::from_fn(|i| {
      let over = window.is_some_and(|size| mouse[i] + MENU[i] > size[i]);
      mouse[i] - middle[i] - if over { MENU[i] } else { 0.0 }
   })
}

/// Puts the picture that is shown large, if any, over all of `div`.
pub(super) fn with_picture(b: &Builder, div: RawDiv) -> RawDiv {
   let Some(large) = current().large else {
      return div;
   };
   let div = b.push_div(div, cover(b, &large));
   match large.menu {
      Some(at) => b.push_div(div, menu(b, &large.url, at)),
      None => div,
   }
}

/// Over all of the page, with its contents in the middle.
fn over_page(b: &Builder) -> RawDiv {
   b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_frac(1.0), gpui_frac(1.0));
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
   })
}

fn cover(b: &Builder, large: &Large) -> RawDiv {
   let button = |id: &str, text: &str, action: Action| {
      let button = b.text_line(text, 14.0, Some(500.0), [0.0, 0.0, 1.0, 1.0]);
      let button = b.style_div(button, |s| {
         // 32 high with the line of 20, as Discord's small buttons.
         s.padding(6.0, 16.0, 6.0, 16.0);
         s.flex_shrink(0.0);
         s.corner_radii(8.0, 8.0, 8.0, 8.0);
         // On the dark cover, whatever the theme.
         s.bg([0.0, 0.0, 1.0, 0.14]);
         s.cursor(CURSOR_POINTER);
      });
      let button = b.hover(button, id, |s| s.bg([0.0, 0.0, 1.0, 0.22]));
      // Without it the cover would take the click too, and close.
      b.on_click_action(b.occlude(button), action)
   };
   let link = full_size(&large.url);
   let mut buttons = b.h_row_auto(8.0, false);
   for (id, text, action) in [
      (
         "pc-picture-open",
         "Open in browser",
         Action::HistoryLink(link.clone()),
      ),
      ("pc-picture-copy", "Copy link", Action::HistoryCopy(link)),
      ("pc-picture-close", "Close", Action::HistoryClosePicture),
   ] {
      buttons = b.push_div(buttons, button(id, text, action));
   }
   let shown = view::picture(b, Some(&larger(&large.url)), "expired", large.side, 12.0);
   let shown = b.style_div(b.occlude(shown), |s| s.cursor(CURSOR_POINTER));
   let shown = b.on_click_action(shown, Action::HistoryZoomPicture);
   let shown = b.on_right_mouse_down_action(shown, Action::HistoryPictureMenu);
   let cover = b.style_div(over_page(b), |s| {
      s.gap(0.0, 16.0);
      s.bg(b.pal.lightbox);
   });
   let cover = b.push_div(b.push_div(cover, shown), buttons);
   b.on_click_action(b.occlude(cover), Action::HistoryClosePicture)
}

fn menu(b: &Builder, url: &str, [left, top]: [f32; 2]) -> RawDiv {
   let link = full_size(url);
   let mut menu = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(top, 0.0, 0.0, left);
      s.size(gpui_px(MENU[0]), gpui_px(MENU[1]));
      s.padding(MENU_PAD, MENU_PAD, MENU_PAD, MENU_PAD);
      s.corner_radii(8.0, 8.0, 8.0, 8.0);
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.bg(b.pal.modal_bg);
      s.border_color(b.pal.modal_border);
   });
   for (id, text, action) in [
      (
         "pc-menu-copy-image",
         "Copy Image",
         Action::HistoryCopyImage(url.to_owned()),
      ),
      (
         "pc-menu-save-image",
         "Save Image",
         Action::HistorySaveImage(url.to_owned()),
      ),
      (
         "pc-menu-copy-link",
         "Copy Link",
         Action::HistoryCopy(link.clone()),
      ),
      ("pc-menu-open-link", "Open Link", Action::HistoryLink(link)),
   ] {
      let item = b.style_div(b.h_row(0.0, false, false), |s| {
         s.size(gpui_frac(1.0), gpui_px(ITEM_PX));
         s.flex_shrink(1.0);
         s.align_items(ALIGN_CENTER);
         s.padding(0.0, 8.0, 0.0, 8.0);
         s.corner_radii(4.0, 4.0, 4.0, 4.0);
         s.cursor(CURSOR_POINTER);
      });
      let item = b.hover(item, id, |s| s.bg(b.pal.item_bg_hover));
      let item = b.push_div(
         item,
         b.text_line(text, 14.0, Some(500.0), b.pal.item_text_active),
      );
      menu = b.push_div(menu, b.on_click_action(b.occlude(item), action));
   }
   // Without a size, in the middle of the page.
   let anchor = b.style_div(b.raw_div(), |s| {
      s.size(gpui_px(0.0), gpui_px(0.0));
      s.flex_shrink(0.0);
   });
   b.push_div(over_page(b), b.push_div(anchor, b.occlude(menu)))
}

/// Closes the menu after one of its items was chosen.
pub(in crate::gpui) fn close_menu() {
   with_large(|large| large.menu = None);
}

/// The address of the same picture for the large view.
fn larger(url: &str) -> String {
   url.replace("?size=128", "?size=1024")
}

/// The address to open elsewhere, where animated pictures may move.
fn full_size(url: &str) -> String {
   let url = larger(url);
   if url.contains("/a_") {
      url.replace(".png?", ".gif?")
   } else {
      url
   }
}

fn load(url: &str) -> Option<DecodedImage> {
   let bytes = if let Some(file) = saved::file_of(url) {
      std::fs::read(file).ok()?
   } else {
      let agent =
         crate::gpui::net_backup::hardened_http_agent_with_timeout(Duration::from_secs(15));
      let mut bytes = Vec::new();
      agent
         .get(&larger(url))
         .call()
         .ok()?
         .into_reader()
         .take(MAX_PICTURE)
         .read_to_end(&mut bytes)
         .ok()?;
      bytes
   };
   decode_picture_bytes(&bytes).ok()
}

/// The name a picture is saved under: the last part of its address.
fn save_name(url: &str) -> String {
   let name = url.split('?').next().unwrap_or_default();
   let name = name.rsplit('/').next().unwrap_or_default();
   let name = name.rsplit_once('.').map_or(name, |(name, _)| name);
   format!("{name}.png")
}

/// Runs `work` in the background, then says how it went.
fn in_background(
   work: impl FnOnce() -> Option<Result<&'static str, &'static str>> + Send + 'static,
) {
   std::thread::spawn(move || {
      let (text, kind) = match work() {
         Some(Ok(text)) => (text, ToastKind::Success),
         Some(Err(text)) => (text, ToastKind::Error),
         None => return,
      };
      let _ = crate::actions::toast(text, kind);
   });
}

pub(in crate::gpui) fn copy_image(url: String) {
   in_background(move || {
      let done = load(&url).is_some_and(|image| {
         encode_png(&image).is_ok_and(|png| crate::native_input::copy_image(&png, &dib(&image)))
      });
      Some(if done {
         Ok("Image copied")
      } else {
         Err("Could not copy the image")
      })
   });
}

pub(in crate::gpui) fn save_image(url: String) {
   in_background(move || {
      let Some(png) = load(&url).and_then(|image| encode_png(&image).ok()) else {
         return Some(Err("Could not load the image"));
      };
      let file = crate::gpui::os_dialogs::native_save_image_dialog(&save_name(&url))?;
      Some(write(&file, &png))
   });
}

fn write(file: &Path, png: &[u8]) -> Result<&'static str, &'static str> {
   std::fs::write(file, png).map_or_else(
      |error| {
         log::warn!("history: could not save an image: {error}");
         Err("Could not save the image")
      },
      |()| Ok("Image saved"),
   )
}

/// The picture on white as a `CF_DIB`, for programs that do not take PNG.
fn dib(image: &DecodedImage) -> Vec<u8> {
   let mut out = Vec::with_capacity(40 + image.rgba.len());
   out.extend(40u32.to_le_bytes());
   out.extend(image.width.to_le_bytes());
   out.extend(image.height.to_le_bytes());
   out.extend(1u16.to_le_bytes());
   out.extend(32u16.to_le_bytes());
   out.extend([0; 24]);
   // The lowest line first.
   for line in image.rgba.chunks_exact(image.width as usize * 4).rev() {
      for pixel in line.as_chunks::<4>().0 {
         let alpha = u32::from(pixel[3]);
         let on_white = |part: u8| ((u32::from(part) * alpha + 255 * (255 - alpha)) / 255) as u8;
         out.extend([
            on_white(pixel[2]),
            on_white(pixel[1]),
            on_white(pixel[0]),
            255,
         ]);
      }
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn opens_pictures_large_and_animated_ones_moving() {
      let url = |hash: &str, end: &str| format!("https://cdn.discordapp.com/avatars/1/{hash}{end}");
      let small = url("b1", ".png?size=128");
      assert_eq!(larger(&small), url("b1", ".png?size=1024"));
      assert_eq!(full_size(&small), url("b1", ".png?size=1024"));
      assert_eq!(
         full_size(&url("a_b1", ".png?size=128")),
         url("a_b1", ".gif?size=1024")
      );
      let default = "https://cdn.discordapp.com/embed/avatars/1.png";
      assert_eq!(full_size(default), default);
      assert_eq!(save_name(&small), "b1.png");
      assert_eq!(save_name(default), "1.png");
   }

   #[test]
   fn zoomed_pictures_fit_in_the_window() {
      assert_eq!(zoomed(None), 600.0);
      assert_eq!(zoomed(Some([1936.0, 1048.0])), 878.0);
      assert_eq!(zoomed(Some([4000.0, 3000.0])), 1024.0);
      assert_eq!(zoomed(Some([800.0, 500.0])), 600.0);
   }

   #[test]
   fn the_menu_opens_at_the_mouse_and_stays_in_the_window() {
      let mut hitbox = [0.0; 10];
      hitbox[2..6].copy_from_slice(&[500.0, 100.0, 400.0, 400.0]);
      assert_eq!(corner(&hitbox, 400.0), Some([500.0, 100.0]));
      hitbox.rotate_right(4);
      assert_eq!(corner(&hitbox, 400.0), Some([500.0, 100.0]));
      assert_eq!(corner(&hitbox, 600.0), None);
      // The middle is at 700, 324.
      let at = |x, y| menu_at([x, y], [500.0, 100.0], 400.0, Some([1000.0, 600.0]));
      assert_eq!(at(600.0, 200.0), [-100.0, -124.0]);
      assert_eq!(at(850.0, 490.0), [150.0 - MENU[0], 166.0 - MENU[1]]);
   }

   #[test]
   fn a_dib_starts_with_the_lowest_line_and_is_on_white() {
      let image = DecodedImage {
         width:  1,
         height: 2,
         rgba:   vec![1, 2, 3, 255, 9, 9, 9, 0],
      };
      let dib = dib(&image);
      assert_eq!(dib.len(), 48);
      assert_eq!(dib[40..], [255, 255, 255, 255, 3, 2, 1, 255]);
   }
}
