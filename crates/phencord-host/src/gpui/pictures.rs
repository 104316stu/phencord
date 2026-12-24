//! Pictures that Discord does not have: Vencord's own icons, and the cover of
//! the song that Spotify plays.
//!
//! Discord loads pictures by address only, so a server on this PC hands them
//! out: only on the loopback address, under a path that is new for every start.

use std::{
   collections::VecDeque,
   hash::{
      BuildHasher,
      RandomState,
   },
   io::{
      Cursor,
      Read,
      Write,
   },
   net::{
      Ipv4Addr,
      TcpListener,
      TcpStream,
   },
   sync::{
      Arc,
      Mutex,
      OnceLock,
      PoisonError,
   },
   time::Duration,
};

use image::{
   ImageFormat,
   Rgba,
   RgbaImage,
};

use super::{
   builder::Builder,
   raw_div::RawDiv,
   style::gpui_px,
};
use crate::theme_hook::{
   Hsla,
   hsla_to_rgba_u32,
};

/// Discord may still ask for the cover of the song before.
const MAX_COVERS: usize = 4;
const MAX_REQUEST: usize = 2_048;
const PATIENCE: Duration = Duration::from_secs(2);

/// An icon of Vencord, drawn from the same shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
   Play,
   Pause,
   Previous,
   Next,
   Repeat,
   Shuffle,
   Voice,
   MediaHide,
   MediaShow,
}

impl Icon {
   const ALL: [Self; 9] = [
      Self::Play,
      Self::Pause,
      Self::Previous,
      Self::Next,
      Self::Repeat,
      Self::Shuffle,
      Self::Voice,
      Self::MediaHide,
      Self::MediaShow,
   ];

   /// The name in the address, which is also the id of the element.
   const fn name(self) -> &'static str {
      match self {
         Self::Play => "pc-icon-play",
         Self::Pause => "pc-icon-pause",
         Self::Previous => "pc-icon-previous",
         Self::Next => "pc-icon-next",
         Self::Repeat => "pc-icon-repeat",
         Self::Shuffle => "pc-icon-shuffle",
         Self::Voice => "pc-icon-voice",
         Self::MediaHide => "pc-icon-media-hide",
         Self::MediaShow => "pc-icon-media-show",
      }
   }

   /// How opaque each pixel is, as a grey picture.
   const fn mask(self) -> &'static [u8] {
      match self {
         Self::Play => include_bytes!("pictures/play.png"),
         Self::Pause => include_bytes!("pictures/pause.png"),
         Self::Previous => include_bytes!("pictures/previous.png"),
         Self::Next => include_bytes!("pictures/next.png"),
         Self::Repeat => include_bytes!("pictures/repeat.png"),
         Self::Shuffle => include_bytes!("pictures/shuffle.png"),
         Self::Voice => include_bytes!("pictures/voice.png"),
         Self::MediaHide => include_bytes!("pictures/media-hide.png"),
         Self::MediaShow => include_bytes!("pictures/media-show.png"),
      }
   }

   /// The icon as a picture in the colour `0xRRGGBBAA`.
   fn png(self, rgba: u32) -> Option<Vec<u8>> {
      let mask = image::load_from_memory_with_format(self.mask(), ImageFormat::Png)
         .ok()?
         .into_luma8();
      let [r, g, b, a] = rgba.to_be_bytes();
      let icon = RgbaImage::from_fn(mask.width(), mask.height(), |x, y| {
         let alpha = u16::from(mask.get_pixel(x, y).0[0]) * u16::from(a) / 255;
         Rgba([r, g, b, u8::try_from(alpha).unwrap_or(u8::MAX)])
      });
      let mut png = Cursor::new(Vec::new());
      icon.write_to(&mut png, ImageFormat::Png).ok()?;
      Some(png.into_inner())
   }
}

type Cover = (u64, Arc<[u8]>);

static COVERS: Mutex<VecDeque<Cover>> = Mutex::new(VecDeque::new());
static ADDRESS: OnceLock<Option<String>> = OnceLock::new();

fn base() -> Option<&'static str> {
   ADDRESS.get_or_init(serve).as_deref()
}

/// Hands out a picture from now on and returns its address.
pub(crate) fn keep_cover(picture: Vec<u8>) -> Option<String> {
   let base = base()?;
   let id = RandomState::new().hash_one(&picture);
   let mut covers = COVERS.lock().unwrap_or_else(PoisonError::into_inner);
   if covers.len() >= MAX_COVERS {
      covers.pop_front();
   }
   covers.push_back((id, picture.into()));
   Some(format!("{base}/cover/{id}"))
}

fn serve() -> Option<String> {
   let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
   let port = listener.local_addr().ok()?.port();
   let hasher = RandomState::new();
   let key = format!(
      "{:016x}{:016x}",
      hasher.hash_one(port),
      hasher.hash_one("key")
   );
   let base = format!("http://127.0.0.1:{port}/{key}");
   std::thread::Builder::new()
      .name("phencord-pictures".to_owned())
      .spawn(move || {
         for stream in listener.incoming().flatten() {
            if let Err(error) = answer(stream, &key) {
               log::debug!("pictures: {error}");
            }
         }
      })
      .ok()?;
   Some(base)
}

fn answer(mut stream: TcpStream, key: &str) -> std::io::Result<()> {
   stream.set_read_timeout(Some(PATIENCE))?;
   stream.set_write_timeout(Some(PATIENCE))?;
   let mut request = Vec::new();
   let mut part = [0u8; 512];
   while !request.windows(4).any(|end| end == b"\r\n\r\n") {
      let read = stream.read(&mut part)?;
      if read == 0 || request.len() + read > MAX_REQUEST {
         return Ok(());
      }
      request.extend_from_slice(&part[..read]);
   }
   let request = String::from_utf8_lossy(&request);
   let Some(picture) = path(&request, key).and_then(picture) else {
      return stream
         .write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
   };
   let kind = if picture.starts_with(b"\x89PNG") {
      "image/png"
   } else {
      "image/jpeg"
   };
   let head = format!(
      "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\ncache-control: \
       max-age=31536000\r\nconnection: close\r\n\r\n",
      picture.len()
   );
   stream.write_all(head.as_bytes())?;
   stream.write_all(&picture)
}

/// What a request asks for, `None` without the secret `key`.
fn path<'a>(request: &'a str, key: &str) -> Option<&'a str> {
   request
      .strip_prefix("GET /")?
      .split(' ')
      .next()?
      .strip_prefix(key)?
      .strip_prefix('/')
}

fn picture(path: &str) -> Option<Arc<[u8]>> {
   let (kind, rest) = path.split_once('/')?;
   if kind == "cover" {
      let id = rest.parse::<u64>().ok()?;
      let covers = COVERS.lock().unwrap_or_else(PoisonError::into_inner);
      return covers
         .iter()
         .find(|cover| cover.0 == id)
         .map(|cover| Arc::clone(&cover.1));
   }
   let icon = Icon::ALL.into_iter().find(|icon| icon.name() == kind)?;
   let rgba = u32::from_str_radix(rest, 16).ok()?;
   icon.png(rgba).map(Into::into)
}

/// Whether Discord can get pictures from here.
pub(super) fn are_served() -> bool {
   base().is_some()
}

impl Builder {
   /// An icon of `px` in `color`, an empty place of that size without it.
   pub(super) fn vencord_icon(&self, icon: Icon, px: f32, color: Hsla) -> RawDiv {
      let image = hsla_to_rgba_u32(color)
         .zip(base())
         .and_then(|(rgba, base)| {
            let url = format!("{base}/{}/{rgba:08x}", icon.name());
            self.new_img_div(icon.name(), &url, px, 0.0)
         })
         .unwrap_or_else(|| self.raw_div());
      self.style_div(image, |s| {
         s.size(gpui_px(px), gpui_px(px));
         s.flex_shrink(0.0);
      })
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn every_icon_takes_the_colour() {
      for icon in Icon::ALL {
         let png = icon.png(0x23A5_5AFF).unwrap();
         let picture = image::load_from_memory(&png).unwrap().into_rgba8();
         assert_eq!(picture.dimensions(), (48, 48));
         let drawn = picture.pixels().filter(|p| p.0[3] == 255).count();
         assert!((60..1_800).contains(&drawn), "{icon:?}: {drawn}");
         assert!(picture.pixels().all(|p| p.0[..3] == [0x23, 0xA5, 0x5A]));
      }
      let faint = Icon::Pause.png(0xFFFF_FF80).unwrap();
      let faint = image::load_from_memory(&faint).unwrap().into_rgba8();
      assert_eq!(faint.pixels().map(|p| p.0[3]).max(), Some(0x80));
   }

   #[test]
   fn hands_out_only_what_was_asked_for_with_the_key() {
      let ask = |url: &str| {
         let mut stream = TcpStream::connect(url.split('/').nth(2).unwrap()).unwrap();
         let path = url.splitn(4, '/').nth(3).unwrap();
         write!(stream, "GET /{path} HTTP/1.1\r\nhost: x\r\n\r\n").unwrap();
         let mut answer = Vec::new();
         stream.read_to_end(&mut answer).unwrap();
         answer
      };
      let cover = keep_cover(b"\xff\xd8\xffpicture".to_vec()).unwrap();
      let answer = ask(&cover);
      assert!(answer.starts_with(b"HTTP/1.1 200") && answer.ends_with(b"\xff\xd8\xffpicture"));
      let base = base().unwrap();
      assert!(ask(&format!("{base}/pc-icon-voice/ffffffff")).starts_with(b"HTTP/1.1 200"));
      assert!(ask(&format!("{base}/pc-icon-none/ffffffff")).starts_with(b"HTTP/1.1 404"));
      let (host, _) = base.rsplit_once('/').unwrap();
      assert!(ask(&format!("{host}/other/pc-icon-voice/ffffffff")).starts_with(b"HTTP/1.1 404"));
      for _ in 0..MAX_COVERS {
         keep_cover(vec![1]).unwrap();
      }
      assert!(ask(&cover).starts_with(b"HTTP/1.1 404"), "old covers go");
   }
}
