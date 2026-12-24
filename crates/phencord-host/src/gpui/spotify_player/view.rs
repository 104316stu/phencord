//! Draws the player with the sizes of Vencord's `spotifyStyles.css`.

use std::time::Instant;

use super::{
   super::{
      actions::Action,
      builder::Builder,
      chat_modal,
      pictures::Icon,
      raw_div::{
         RawAnyElement,
         RawDiv,
      },
      style::{
         ALIGN_CENTER,
         CURSOR_POINTER,
         JUSTIFY_CENTER,
         OVERFLOW_HIDDEN,
         POSITION_ABSOLUTE,
         POSITION_RELATIVE,
         gpui_frac,
         gpui_px,
      },
      symbols::SYMBOLS,
   },
   Control,
   PLACE,
   Player,
   SEEK_PARTS,
   is_on,
   with_player,
};
use crate::{
   spotify_session::{
      Playing,
      Repeat,
   },
   theme_hook::{
      Hsla,
      rgba_u32_to_hsla,
   },
};

const PADDING: f32 = 12.0;
/// 90 % of `3em`.
const COVER_PX: f32 = 43.0;
const COVER_RADIUS: f32 = 3.0;
const INFO_PX: f32 = 48.0;
const BUTTON_PX: f32 = 32.0;
const BAR_PX: f32 = 3.0;
/// `#1db954` at 10 and 20 %.
const ON_RGBA: u32 = 0x1DB9_541A;
const ON_HOVER_RGBA: u32 = 0x1DB9_5433;

/// The player for the user panel, which is being laid out in `view`.
pub(crate) fn build(view: Option<u64>) -> Option<RawAnyElement> {
   if !is_on() {
      return None;
   }
   PLACE.seen(view);
   with_player(|player| {
      let playing = player.shown(Instant::now())?;
      let b = Builder::new(SYMBOLS.get()?);
      let body = b.style_div(b.v_stack(0.0), |s| {
         s.flex_shrink(0.0);
         s.padding(PADDING, PADDING, PADDING, PADDING);
         s.border_widths(0.0, 0.0, 1.0, 0.0);
         s.border_color(b.pal.divider);
      });
      let body = b.push_div(body, info(&b, player, playing));
      let body = b.push_div(body, progress(&b, playing));
      let body = b.push_div(body, controls(&b, player, playing));
      Some(b.div_into_any(body))
   })
}

fn action(control: Control) -> Action {
   Action::Chat(chat_modal::Control::Player(control))
}

fn info(b: &Builder, player: &Player, playing: &Playing) -> RawDiv {
   let cover = playing.cover.as_deref().and_then(|url| {
      let image = if player.is_cover_big {
         b.new_wide_img_div("pc-spotify-cover-big", url, COVER_RADIUS)?
      } else {
         b.new_img_div("pc-spotify-cover", url, COVER_PX, COVER_RADIUS)?
      };
      let image = b.style_div(image, |s| {
         s.flex_shrink(0.0);
         s.cursor(CURSOR_POINTER);
      });
      Some(b.on_click_action(image, action(Control::Cover)))
   });
   let mut row = b.style_div(b.h_row_auto(8.0, false), |s| {
      s.width(gpui_frac(1.0));
      s.min_height(gpui_px(INFO_PX));
   });
   if let Some(image) = cover {
      if player.is_cover_big {
         return image;
      }
      row = b.push_div(row, image);
   }
   let mut titles = b.style_div(b.v_stack(0.0), |s| {
      s.flex_grow(1.0);
      s.min_width(gpui_px(0.0));
      s.padding(3.0, 3.0, 3.0, 3.0);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
   });
   for (id, text, px, line, weight, control) in [
      (
         "pc-spotify-title",
         &playing.title,
         14.0,
         18.0,
         Some(600.0),
         Control::Title,
      ),
      (
         "pc-spotify-artist",
         &playing.artist,
         12.0,
         16.0,
         None,
         Control::Artist,
      ),
      (
         "pc-spotify-album",
         &playing.album,
         12.0,
         16.0,
         None,
         Control::Album,
      ),
   ] {
      if text.is_empty() {
         continue;
      }
      let style = b.style_div(b.raw_div(), |s| {
         s.width(gpui_frac(1.0));
         // One line; what does not fit is cut off.
         s.min_height(gpui_px(line));
         s.max_size(gpui_frac(1.0), gpui_px(line));
         s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
         s.line_height(line);
         s.font_size(px);
         s.text_color(b.pal.text_strong);
         s.cursor(CURSOR_POINTER);
         if let Some(weight) = weight {
            s.font_weight(weight);
         }
      });
      let Some(line) = b.push_owned_str(style, text) else {
         continue;
      };
      let line = b.hover(line, id, |s| s.text_color(b.pal.text_link));
      titles = b.push_div(titles, b.on_click_action(line, action(control)));
   }
   b.push_div(row, titles)
}

fn progress(b: &Builder, playing: &Playing) -> RawDiv {
   let done = if playing.duration == 0 {
      0.0
   } else {
      #[allow(clippy::cast_precision_loss)]
      let done = playing.position as f32 / playing.duration as f32;
      done.clamp(0.0, 1.0)
   };
   let line = |color: Hsla| {
      b.style_div(b.raw_div(), |s| {
         s.corner_radii(BAR_PX, BAR_PX, BAR_PX, BAR_PX);
         s.bg(color);
      })
   };
   let filled = b.style_div(line(b.pal.icon_hover), |s| {
      s.size(gpui_frac(done), gpui_px(BAR_PX));
   });
   let track = b.style_div(line(b.pal.item_bg_active), |s| {
      s.size(gpui_frac(1.0), gpui_px(BAR_PX));
   });
   let mut bar = b.style_div(b.h_row_auto(0.0, false), |s| {
      s.position(POSITION_RELATIVE);
      s.size(gpui_frac(1.0), gpui_px(16.0));
      s.cursor(CURSOR_POINTER);
   });
   bar = b.push_div(bar, b.push_div(track, filled));
   if playing.duration > 0 {
      // A listener is not told where on an element the click was.
      let mut parts = b.style_div(b.flex(b.raw_div()), |s| {
         s.position(POSITION_ABSOLUTE);
         s.inset(0.0, 0.0, 0.0, 0.0);
      });
      for part in 0..SEEK_PARTS {
         let place = b.style_div(b.raw_div(), |s| {
            s.flex_grow(1.0);
            s.min_height(gpui_px(16.0));
         });
         parts = b.push_div(parts, b.on_click_action(place, action(Control::Seek(part))));
      }
      bar = b.push_div(bar, parts);
   }
   let time = |ms| {
      let time = b.text_line(&duration(ms), 12.0, Some(500.0), b.pal.text_primary);
      b.style_div(time, |s| s.line_height(16.0))
   };
   let times = b.h_row(0.0, true, false);
   let times = b.push_div(times, time(playing.position));
   let times = b.push_div(times, time(playing.duration));
   let column = b.style_div(b.v_stack(0.0), |s| s.margin(8.0, 0.0, 0.0, 0.0));
   b.push_div(b.push_div(column, bar), times)
}

fn controls(b: &Builder, player: &Player, playing: &Playing) -> RawDiv {
   let play = if playing.is_playing {
      Icon::Pause
   } else {
      Icon::Play
   };
   let repeats = playing.repeat != Repeat::Off;
   let row = b.style_div(b.h_row_auto(4.0, false), |s| {
      s.width(gpui_frac(1.0));
      s.justify_content(JUSTIFY_CENTER);
      s.margin(8.0, 0.0, 0.0, 0.0);
   });
   let mut row = row;
   for (id, icon, px, is_on, control) in [
      (
         "pc-spotify-shuffle",
         Icon::Shuffle,
         22.0,
         playing.shuffle,
         Control::Shuffle,
      ),
      (
         "pc-spotify-previous",
         Icon::Previous,
         24.0,
         false,
         Control::Previous,
      ),
      ("pc-spotify-play", play, 24.0, false, Control::PlayPause),
      ("pc-spotify-next", Icon::Next, 24.0, false, Control::Next),
      (
         "pc-spotify-repeat",
         Icon::Repeat,
         22.0,
         repeats,
         Control::Repeat,
      ),
   ] {
      let mut button = b.style_div(b.flex(b.raw_div()), |s| {
         s.position(POSITION_RELATIVE);
         s.size(gpui_px(BUTTON_PX), gpui_px(BUTTON_PX));
         s.flex_shrink(0.0);
         s.align_items(ALIGN_CENTER);
         s.justify_content(JUSTIFY_CENTER);
         s.corner_radii(8.0, 8.0, 8.0, 8.0);
         s.cursor(CURSOR_POINTER);
         if is_on {
            s.bg(rgba_u32_to_hsla(ON_RGBA));
         }
      });
      button = b.push_div(button, b.vencord_icon(icon, px, b.pal.icon));
      if control == Control::Repeat && playing.repeat == Repeat::Track {
         let one = b.style_div(b.flex(b.raw_div()), |s| {
            s.position(POSITION_ABSOLUTE);
            s.inset(0.0, 0.0, 0.0, 0.0);
            s.align_items(ALIGN_CENTER);
            s.justify_content(JUSTIFY_CENTER);
         });
         let text = b.text_line("1", 9.0, None, b.pal.icon);
         button = b.push_div(button, b.push_div(one, text));
      }
      let button = b.hover(button, id, |s| {
         s.bg(if is_on {
            rgba_u32_to_hsla(ON_HOVER_RGBA)
         } else {
            b.pal.item_bg_active
         });
      });
      row = b.push_div(row, b.on_click_action(button, action(control)));
   }
   if !player.settings.hover_controls {
      return row;
   }
   let row = b.style_div(row, |s| s.opacity(0.0));
   b.hover(row, "pc-spotify-controls", |s| s.opacity(1.0))
}

/// As Vencord's `formatDuration`: hours only when there are some.
fn duration(ms: u64) -> String {
   let seconds = ms / 1_000;
   let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
   if hours == 0 {
      format!("{minutes:02}:{seconds:02}")
   } else {
      format!("{hours:02}:{minutes:02}:{seconds:02}")
   }
}

#[cfg(test)]
mod tests {
   use super::duration;

   #[test]
   fn times_look_as_in_vencord() {
      assert_eq!(duration(0), "00:00");
      assert_eq!(duration(199_999), "03:19");
      assert_eq!(duration(3_661_000), "01:01:01");
   }
}
