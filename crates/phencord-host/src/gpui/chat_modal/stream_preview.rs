//! The large preview of a stream, by the `biggerStreamPreview` plugin.

use std::sync::{
   Arc,
   Mutex,
   PoisonError,
};

use serde::Deserialize;

use super::{
   super::{
      builder::Builder,
      raw_div::RawDiv,
      style::{
         ALIGN_CENTER,
         JUSTIFY_CENTER,
         gpui_px,
      },
   },
   Window,
   show,
};
use crate::plugins::api::actions::{
   Method,
   RestError,
   RestResponse,
   ToastKind,
};

/// As Vencord opens it.
const SIZE: [f32; 2] = [1280.0, 720.0];
/// How much of Discord's window it takes at most.
const PART: f32 = 0.85;
/// The largest side Phencord draws a picture with.
const MAX_WIDTH: f32 = 1024.0;
const RADIUS: f32 = 8.0;

/// The picture in the window.
static PICTURE: Mutex<Option<Arc<str>>> = Mutex::new(None);

#[derive(Deserialize)]
struct Preview {
   url: String,
}

/// Whether `key` is Discord's name for a stream, `guild:1:2:3` or `call:2:3`.
fn is_stream_key(key: &str) -> bool {
   let mut parts = key.split(':');
   let ids = match parts.next() {
      Some("guild") => 3,
      Some("call") => 2,
      _ => return false,
   };
   let is_id = |part: &str| part.parse::<u64>().is_ok_and(|id| id != 0);
   let parts: Vec<&str> = parts.collect();
   parts.len() == ids
      && parts
         .iter()
         .all(|part| part.bytes().all(|b| b.is_ascii_digit()) && is_id(part))
}

/// The address in Discord's answer, only from where Discord keeps previews.
fn address(answer: &[u8]) -> Option<String> {
   let Preview { url } = serde_json::from_slice(answer).ok()?;
   let host = url
      .strip_prefix("https://")?
      .split(['/', '?', '#'])
      .next()?;
   let is_discord = ["discordapp.com", "discordapp.net", "discord.com"]
      .iter()
      .any(|site| {
         host
            .strip_suffix(site)
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
      });
   is_discord.then_some(url)
}

/// Asks Discord for the preview of the stream `key` and shows it. Returns
/// `None` when it cannot be asked for.
pub(crate) fn open(key: &str) -> Option<()> {
   if !is_stream_key(key) {
      return None;
   }
   crate::actions::rest(
      Method::Get,
      &format!("/streams/{key}/preview"),
      None,
      answered,
   )
   .then_some(())
}

fn answered(answer: Result<RestResponse, RestError>) {
   let url = answer
      .ok()
      .filter(|answer| (200..300).contains(&answer.status))
      .and_then(|answer| address(&answer.body));
   let Some(url) = url else {
      log::info!("biggerStreamPreview: Discord has no preview of this stream");
      let _ = crate::actions::toast("This stream has no preview yet", ToastKind::Plain);
      return;
   };
   *PICTURE.lock().unwrap_or_else(PoisonError::into_inner) = Some(url.into());
   show(Window::StreamPreview);
}

/// As large as in Vencord, or as fits in `window`.
fn size_in(window: Option<[f32; 2]>) -> [f32; 2] {
   let fits = window.map_or(1.0, |[width, height]| {
      (width * PART / SIZE[0]).min(height * PART / SIZE[1])
   });
   let scale = fits.min(MAX_WIDTH / SIZE[0]).max(0.1);
   SIZE.map(|side| (side * scale).round())
}

pub(super) fn window(b: &Builder) -> Option<RawDiv> {
   let url = PICTURE
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()?;
   let [width, height] = size_in(crate::actions::window_size());
   let frame = b.style_div(b.flex(b.raw_div()), |s| {
      s.size(gpui_px(width), gpui_px(height));
      s.flex_shrink(0.0);
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
      s.corner_radii(RADIUS, RADIUS, RADIUS, RADIUS);
      s.bg(b.pal.card_bg_subtle);
   });
   let picture = b.new_img_div_of("pc-stream-preview", &url, [width, height], RADIUS)?;
   Some(b.occlude(b.push_div(frame, picture)))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn only_streams_are_asked_for() {
      assert!(is_stream_key("guild:1:2:3") && is_stream_key("call:2:3"));
      for key in [
         "",
         "guild:1:2",
         "call:1:2:3",
         "guild:1:2:3:4",
         "guild:1:+2:3",
         "guild:0:2:3",
         "guild:1:2:3/../x",
         "other:1:2",
      ] {
         assert!(!is_stream_key(key), "{key}");
         assert_eq!(open(key), None);
      }
   }

   #[test]
   fn pictures_are_only_from_discord() {
      let from = |url: &str| address(format!(r#"{{"url":"{url}"}}"#).as_bytes());
      let good = "https://media.discordapp.net/stream/1.jpg?x=1";
      assert_eq!(from(good).as_deref(), Some(good));
      assert!(from("https://discordapp.com/a").is_some());
      for bad in [
         "http://media.discordapp.net/a",
         "https://notdiscordapp.net/a",
         "https://a.example/discordapp.net",
      ] {
         assert_eq!(from(bad), None, "{bad}");
      }
      assert_eq!(address(b"{}"), None);
   }

   #[test]
   fn it_fits_into_the_window_and_keeps_its_shape() {
      assert_eq!(size_in(None), [1024.0, 576.0]);
      assert_eq!(size_in(Some([4000.0, 3000.0])), [1024.0, 576.0]);
      let [width, height] = size_in(Some([1000.0, 400.0]));
      assert!((height - 340.0).abs() < 1.0);
      assert!((width / height - 16.0 / 9.0).abs() < 0.01);
   }
}
