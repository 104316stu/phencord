//! What Spotify plays on this PC, and how to control it: by the session it
//! shares with Windows, which also feeds the media keys.
//!
//! A thread asks once a second, and only while the player of `spotifyControls`
//! is on.

#![cfg_attr(not(windows), allow(dead_code))]

use std::{
   sync::{
      Mutex,
      PoisonError,
      mpsc::{
         self,
         RecvTimeoutError,
         Sender,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

const PLAYING_EVERY: Duration = Duration::from_secs(1);
const IDLE_EVERY: Duration = Duration::from_secs(3);
/// How long Spotify takes to tell what a command changed.
const AFTER_COMMAND: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Repeat {
   #[default]
   Off,
   /// The album or playlist.
   Context,
   Track,
}

/// A song and what happens to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Playing {
   pub title:      String,
   pub artist:     String,
   pub album:      String,
   pub is_playing: bool,
   pub shuffle:    bool,
   pub repeat:     Repeat,
   /// Both in milliseconds.
   pub position:   u64,
   pub duration:   u64,
   /// The address of its cover.
   pub cover:      Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
   Play,
   Pause,
   Next,
   Previous,
   /// To this place, in milliseconds.
   Seek(u64),
   Shuffle(bool),
   Repeat(Repeat),
}

static WORKER: Mutex<Option<Sender<Command>>> = Mutex::new(None);

/// Starts to tell `told` what Spotify plays, `None` for nothing.
pub(crate) fn start(told: impl Fn(Option<Playing>) + Send + 'static) {
   let mut worker = WORKER.lock().unwrap_or_else(PoisonError::into_inner);
   if worker.is_some() {
      return;
   }
   let (send, commands) = mpsc::channel();
   let thread = std::thread::Builder::new()
      .name("phencord-spotify".to_owned())
      .spawn(move || work(&commands, told));
   match thread {
      Ok(_) => *worker = Some(send),
      Err(error) => log::warn!("spotify: no thread: {error}"),
   }
}

pub(crate) fn stop() {
   *WORKER.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

pub(crate) fn send(command: Command) {
   if let Some(worker) = &*WORKER.lock().unwrap_or_else(PoisonError::into_inner) {
      let _ = worker.send(command);
   }
}

fn work(commands: &mpsc::Receiver<Command>, told: impl Fn(Option<Playing>)) {
   #[allow(clippy::default_constructed_unit_structs)] // It has fields on Windows.
   let mut spotify = os::Spotify::default();
   let mut wait = Duration::ZERO;
   loop {
      match commands.recv_timeout(wait) {
         Ok(command) => {
            spotify.run(command);
            wait = AFTER_COMMAND;
            continue;
         },
         Err(RecvTimeoutError::Timeout) => {},
         Err(RecvTimeoutError::Disconnected) => return,
      }
      let asked = Instant::now();
      let playing = spotify.playing();
      let every = if playing.as_ref().is_some_and(|p| p.is_playing) {
         PLAYING_EVERY
      } else {
         IDLE_EVERY
      };
      told(playing);
      wait = every.saturating_sub(asked.elapsed());
   }
}

/// The time in a song now, if Spotify told `position` some time `ago`.
fn position_now(position: u64, duration: u64, ago: u64, is_playing: bool) -> u64 {
   let now = if is_playing {
      position.saturating_add(ago)
   } else {
      position
   };
   now.min(duration.max(position))
}

/// The cover without the frame and logo that Spotify draws around it for
/// Windows; as it is when there is none.
fn without_frame(picture: Vec<u8>) -> Vec<u8> {
   const SIZE: u32 = 300;
   const LEFT: u32 = 33;
   const COVER: u32 = 234;
   let mut reader = image::ImageReader::new(std::io::Cursor::new(&picture));
   let mut limits = image::Limits::default();
   limits.max_image_width = Some(4_096);
   limits.max_image_height = Some(4_096);
   reader.limits(limits);
   let decoded = reader
      .with_guessed_format()
      .ok()
      .and_then(|reader| reader.decode().ok());
   let Some(decoded) = decoded.filter(|d| d.width() == SIZE && d.height() == SIZE) else {
      return picture;
   };
   let pixels = decoded.to_rgba8();
   // The frame is of one colour on both sides.
   let edge = *pixels.get_pixel(0, 0);
   let is_framed = (0..COVER).step_by(9).all(|y| {
      [2, LEFT - 3, LEFT + COVER + 3, SIZE - 3]
         .into_iter()
         .all(|x| *pixels.get_pixel(x, y) == edge)
   });
   if !is_framed {
      return picture;
   }
   let cover = image::imageops::crop_imm(&pixels, LEFT, 0, COVER, COVER).to_image();
   let mut png = std::io::Cursor::new(Vec::new());
   match cover.write_to(&mut png, image::ImageFormat::Png) {
      Ok(()) => png.into_inner(),
      Err(_) => picture,
   }
}

#[cfg(windows)]
mod os {
   use std::time::{
      SystemTime,
      UNIX_EPOCH,
   };

   use windows::{
      Media::{
         Control::{
            GlobalSystemMediaTransportControlsSession as Session,
            GlobalSystemMediaTransportControlsSessionManager as Manager,
            GlobalSystemMediaTransportControlsSessionMediaProperties as Media,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
         },
         MediaPlaybackAutoRepeatMode as RepeatMode,
      },
      Storage::Streams::DataReader,
      core::Result,
   };

   use super::{
      Command,
      Playing,
      Repeat,
      position_now,
      without_frame,
   };

   const TICKS_PER_MS: i64 = 10_000;
   /// Between the years 1601, where Windows starts to count, and 1970.
   const EPOCH_MS: i64 = 11_644_473_600_000;
   const MAX_COVER: u64 = 4 * 1024 * 1024;
   const CHECKS: u8 = 3;

   struct Cover {
      song:    String,
      /// As Spotify gave it.
      picture: Vec<u8>,
      address: String,
      /// How often it was the same.
      checked: u8,
   }

   #[derive(Default)]
   pub(super) struct Spotify {
      manager: Option<Manager>,
      cover:   Option<Cover>,
   }

   impl Spotify {
      fn session(&mut self) -> Result<Option<Session>> {
         let manager = match &self.manager {
            Some(manager) => manager,
            None => self.manager.insert(Manager::RequestAsync()?.join()?),
         };
         for session in &manager.GetSessions()? {
            let app = session.SourceAppUserModelId()?.to_string_lossy();
            if app.to_ascii_lowercase().contains("spotify") {
               return Ok(Some(session));
            }
         }
         Ok(None)
      }

      pub(super) fn run(&mut self, command: Command) {
         let done = self.session().and_then(|session| {
            let Some(session) = session else {
               return Ok(false);
            };
            match command {
               Command::Play => session.TryPlayAsync()?,
               Command::Pause => session.TryPauseAsync()?,
               Command::Next => session.TrySkipNextAsync()?,
               Command::Previous => session.TrySkipPreviousAsync()?,
               Command::Seek(ms) => {
                  let ticks = i64::try_from(ms).unwrap_or(0).saturating_mul(TICKS_PER_MS);
                  session.TryChangePlaybackPositionAsync(ticks)?
               },
               Command::Shuffle(on) => session.TryChangeShuffleActiveAsync(on)?,
               Command::Repeat(repeat) => {
                  session.TryChangeAutoRepeatModeAsync(match repeat {
                     Repeat::Off => RepeatMode::None,
                     Repeat::Context => RepeatMode::List,
                     Repeat::Track => RepeatMode::Track,
                  })?
               },
            }
            .join()
         });
         if !matches!(done, Ok(true)) {
            log::info!("spotify: did not take {command:?}: {done:?}");
         }
      }

      pub(super) fn playing(&mut self) -> Option<Playing> {
         match self.ask() {
            Ok(playing) => playing,
            Err(error) => {
               log::debug!("spotify: {error}");
               self.manager = None;
               None
            },
         }
      }

      fn ask(&mut self) -> Result<Option<Playing>> {
         let Some(session) = self.session()? else {
            return Ok(None);
         };
         let info = session.GetPlaybackInfo()?;
         let is_playing = match info.PlaybackStatus()? {
            Status::Playing | Status::Changing => true,
            Status::Paused => false,
            _ => return Ok(None),
         };
         let media = session.TryGetMediaPropertiesAsync()?.join()?;
         let title = media.Title()?.to_string_lossy();
         if title.is_empty() {
            return Ok(None);
         }
         let artist = media.Artist()?.to_string_lossy();
         let album = media.AlbumTitle()?.to_string_lossy();
         // Both are left out when Spotify cannot tell.
         let shuffle = info.IsShuffleActive().and_then(|on| on.Value());
         let repeat = info.AutoRepeatMode().and_then(|mode| mode.Value());
         let line = session.GetTimelineProperties()?;
         let ms = |ticks: i64| u64::try_from(ticks / TICKS_PER_MS).unwrap_or(0);
         let duration = ms(line.EndTime()?.Duration);
         let told = line.LastUpdatedTime()?.UniversalTime / TICKS_PER_MS - EPOCH_MS;
         let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
         let ago = u64::try_from(told)
            .ok()
            .filter(|&told| told > 0)
            .map_or(0, |told| {
               u64::try_from(now).unwrap_or(0).saturating_sub(told)
            });
         let position = position_now(ms(line.Position()?.Duration), duration, ago, is_playing);
         let cover = self.cover(&media, format!("{title}\n{artist}\n{album}"));
         Ok(Some(Playing {
            title,
            artist,
            album,
            is_playing,
            shuffle: shuffle.unwrap_or(false),
            repeat: match repeat {
               Ok(RepeatMode::Track) => Repeat::Track,
               Ok(RepeatMode::List) => Repeat::Context,
               _ => Repeat::Off,
            },
            position,
            duration,
            cover,
         }))
      }

      /// The address of the cover of `song`. Spotify may tell it a moment after
      /// the song, so it is asked for a few times.
      fn cover(&mut self, media: &Media, song: String) -> Option<String> {
         let known = self.cover.take().filter(|cover| cover.song == song);
         if let Some(cover) = known.as_ref().filter(|c| c.checked >= CHECKS) {
            let address = cover.address.clone();
            self.cover = known;
            return Some(address);
         }
         let picture = read_cover(media).unwrap_or_default();
         self.cover = match known {
            Some(cover) if picture.is_empty() || picture == cover.picture => {
               Some(Cover {
                  checked: cover.checked + 1,
                  ..cover
               })
            },
            _ if picture.is_empty() => None,
            _ => {
               crate::gpui::keep_cover(without_frame(picture.clone())).map(|address| {
                  Cover {
                     song,
                     picture,
                     address,
                     checked: 0,
                  }
               })
            },
         };
         self.cover.as_ref().map(|cover| cover.address.clone())
      }
   }

   fn read_cover(media: &Media) -> Result<Vec<u8>> {
      let stream = media.Thumbnail()?.OpenReadAsync()?.join()?;
      let size = stream.Size()?;
      if size > MAX_COVER {
         return Ok(Vec::new());
      }
      let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
      let read = reader.LoadAsync(u32::try_from(size).unwrap_or(0))?.join()?;
      let mut picture = vec![0; read as usize];
      reader.ReadBytes(&mut picture)?;
      Ok(picture)
   }
}

#[cfg(not(windows))]
mod os {
   use super::{
      Command,
      Playing,
   };

   /// Not made yet for this system.
   #[derive(Default)]
   pub(super) struct Spotify;

   impl Spotify {
      #[allow(clippy::unused_self)]
      pub(super) fn run(&mut self, _command: Command) {}

      #[allow(clippy::unused_self)]
      pub(super) fn playing(&mut self) -> Option<Playing> {
         None
      }
   }
}

#[cfg(test)]
mod tests {
   use image::{
      ImageFormat,
      Rgba,
      RgbaImage,
   };

   use super::*;

   #[test]
   fn the_time_goes_on_only_while_playing() {
      assert_eq!(position_now(1_000, 60_000, 500, true), 1_500);
      assert_eq!(position_now(1_000, 60_000, 500, false), 1_000);
      assert_eq!(position_now(59_000, 60_000, 5_000, true), 60_000);
      assert_eq!(
         position_now(1_000, 0, 5_000, true),
         1_000,
         "no length known"
      );
   }

   fn png(picture: &RgbaImage) -> Vec<u8> {
      let mut png = std::io::Cursor::new(Vec::new());
      picture.write_to(&mut png, ImageFormat::Png).unwrap();
      png.into_inner()
   }

   #[test]
   fn only_the_frame_of_spotify_goes() {
      let framed = RgbaImage::from_fn(300, 300, |x, y| {
         if (33..267).contains(&x) && y < 234 {
            Rgba([u8::try_from(x % 256).unwrap(), 9, 9, 255])
         } else {
            Rgba([0, 0, 0, 0])
         }
      });
      let cover = image::load_from_memory(&without_frame(png(&framed))).unwrap();
      assert_eq!((cover.width(), cover.height()), (234, 234));
      assert_eq!(cover.to_rgba8().get_pixel(0, 0).0, [33, 9, 9, 255]);

      let whole = png(&RgbaImage::from_fn(300, 300, |x, _| {
         Rgba([u8::try_from(x % 256).unwrap(), 9, 9, 255])
      }));
      assert_eq!(without_frame(whole.clone()), whole);
      assert_eq!(without_frame(b"no picture".to_vec()), b"no picture");
   }
}
