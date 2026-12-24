//! The player of the `spotifyControls` plugin above the account in Discord's
//! user panel. It looks and behaves as in Vencord.

mod view;

use std::{
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

pub(crate) use view::build;

use super::place::Place;
use crate::spotify_session::{
   self,
   Command,
   Playing,
   Repeat,
};

/// A song that is paused for longer hides the player.
const HIDE_AFTER: Duration = Duration::from_secs(5 * 60);
/// Later in a song, "previous" goes to its start.
const RESTART_AFTER_MS: u64 = 3_000;
/// The parts of the bar that can be clicked, each a place in the song.
const SEEK_PARTS: u8 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Settings {
   pub hover_controls:    bool,
   pub use_uris:          bool,
   pub previous_restarts: bool,
}

/// What can be clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Control {
   Shuffle,
   Previous,
   PlayPause,
   Next,
   Repeat,
   /// To this part of [`SEEK_PARTS`].
   Seek(u8),
   /// Shows the cover large, or small again.
   Cover,
   Title,
   Artist,
   Album,
}

#[derive(Debug)]
struct Player {
   settings:     Settings,
   playing:      Option<Playing>,
   paused_since: Option<Instant>,
   is_cover_big: bool,
   /// Whether there was a player after the last answer.
   was_shown:    bool,
}

/// What a click asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Effect {
   None,
   Draw,
   Send(Command),
   /// Looks for this in Spotify.
   Find(String),
}

impl Player {
   const fn new() -> Self {
      Self {
         settings:     Settings {
            hover_controls:    false,
            use_uris:          false,
            previous_restarts: true,
         },
         playing:      None,
         paused_since: None,
         is_cover_big: false,
         was_shown:    false,
      }
   }

   /// Takes what Spotify plays now. Returns whether that looks different.
   fn update(&mut self, playing: Option<Playing>, now: Instant) -> bool {
      let is_new = |p: &Playing| self.playing.as_ref().is_none_or(|old| old.title != p.title);
      if playing.as_ref().is_none_or(|p| p.is_playing || is_new(p)) {
         self.paused_since = None;
      }
      if playing.as_ref().is_some_and(|p| !p.is_playing) && self.paused_since.is_none() {
         self.paused_since = Some(now);
      }
      let seconds = |p: &Option<Playing>| {
         p.clone().map(|p| {
            Playing {
               position: p.position / 1_000,
               ..p
            }
         })
      };
      let is_changed = seconds(&self.playing) != seconds(&playing);
      self.playing = playing;
      let is_shown = self.shown(now).is_some();
      std::mem::replace(&mut self.was_shown, is_shown) != is_shown || (is_changed && is_shown)
   }

   fn shown(&self, now: Instant) -> Option<&Playing> {
      let is_forgotten = self
         .paused_since
         .is_some_and(|since| now.duration_since(since) >= HIDE_AFTER);
      self.playing.as_ref().filter(|_| !is_forgotten)
   }

   /// Runs a click and shows at once what it changes.
   fn click(&mut self, control: Control) -> Effect {
      let restarts = self.settings.previous_restarts;
      let Some(playing) = &mut self.playing else {
         return Effect::None;
      };
      let find = |parts: &[&str]| {
         let words: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
         if words.is_empty() {
            Effect::None
         } else {
            Effect::Find(words.join(" "))
         }
      };
      Effect::Send(match control {
         Control::Shuffle => {
            playing.shuffle = !playing.shuffle;
            Command::Shuffle(playing.shuffle)
         },
         Control::Previous if restarts && playing.position > RESTART_AFTER_MS => {
            playing.position = 0;
            Command::Seek(0)
         },
         Control::Previous => Command::Previous,
         Control::PlayPause => {
            playing.is_playing = !playing.is_playing;
            if playing.is_playing {
               Command::Play
            } else {
               Command::Pause
            }
         },
         Control::Next => Command::Next,
         Control::Repeat => {
            playing.repeat = match playing.repeat {
               Repeat::Off => Repeat::Context,
               Repeat::Context => Repeat::Track,
               Repeat::Track => Repeat::Off,
            };
            Command::Repeat(playing.repeat)
         },
         Control::Seek(part) => {
            let part = u64::from(part.min(SEEK_PARTS));
            playing.position = playing.duration * part / u64::from(SEEK_PARTS);
            Command::Seek(playing.position)
         },
         Control::Cover => {
            self.is_cover_big = !self.is_cover_big;
            return Effect::Draw;
         },
         Control::Title => return find(&[&playing.title, &playing.artist]),
         Control::Artist => return find(&[&playing.artist]),
         Control::Album => return find(&[&playing.album, &playing.artist]),
      })
   }
}

static PLAYER: Mutex<Player> = Mutex::new(Player::new());
static IS_ON: AtomicBool = AtomicBool::new(false);
static PLACE: Place = Place::new();

fn with_player<R>(run: impl FnOnce(&mut Player) -> R) -> R {
   run(&mut PLAYER.lock().unwrap_or_else(PoisonError::into_inner))
}

pub(crate) fn is_on() -> bool {
   IS_ON.load(Ordering::Acquire)
}

/// Switches the player on or changes its settings. Returns whether it was off.
pub(crate) fn turn_on(settings: Settings) -> bool {
   let is_changed = with_player(|player| {
      let is_changed = player.settings != settings;
      player.settings = settings;
      is_changed
   });
   if IS_ON.swap(true, Ordering::AcqRel) {
      if is_changed {
         PLACE.refresh();
      }
      return false;
   }
   PLACE.wake();
   spotify_session::start(|playing| {
      if with_player(|player| player.update(playing, Instant::now())) && is_on() {
         PLACE.refresh();
      }
   });
   true
}

/// Returns whether the player was on.
pub(crate) fn turn_off() -> bool {
   spotify_session::stop();
   with_player(|player| *player = Player::new());
   IS_ON.swap(false, Ordering::AcqRel)
}

pub(crate) fn run(control: Control) {
   match with_player(|player| player.click(control)) {
      Effect::None => return,
      Effect::Draw => {},
      Effect::Send(command) => spotify_session::send(command),
      Effect::Find(words) => {
         find(&words, with_player(|player| player.settings.use_uris));
         return;
      },
   }
   PLACE.wake();
   PLACE.refresh();
}

/// Everything but plain letters and digits as `%XX`.
fn encoded(text: &str) -> String {
   use std::fmt::Write as _;
   let mut out = String::new();
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
         out.push(char::from(byte));
      } else {
         let _ = write!(out, "%{byte:02X}");
      }
   }
   out
}

/// Windows does not tell which song it is on Spotify, so look for it there.
fn find(words: &str, use_uris: bool) {
   let words = encoded(words);
   #[cfg(all(windows, not(test)))]
   if use_uris {
      let opened = std::process::Command::new("explorer.exe")
         .arg(format!("spotify:search:{words}"))
         .spawn();
      if opened.is_ok() {
         return;
      }
   }
   let _ = use_uris;
   crate::actions::open_url(&format!("https://open.spotify.com/search/{words}"));
}

#[cfg(test)]
mod tests {
   use super::*;

   fn song() -> Playing {
      Playing {
         title:      "Resonance".to_owned(),
         artist:     "HOME".to_owned(),
         album:      "Odyssey".to_owned(),
         is_playing: true,
         shuffle:    false,
         repeat:     Repeat::Off,
         position:   10_000,
         duration:   200_000,
         cover:      None,
      }
   }

   #[test]
   fn draws_only_what_changed() {
      let mut player = Player::new();
      let now = Instant::now();
      assert!(!player.update(None, now));
      assert!(player.update(Some(song()), now));
      let at = |position| Some(Playing { position, ..song() });
      assert!(!player.update(at(10_400), now), "the same second");
      assert!(player.update(at(11_000), now));
      assert!(player.update(None, now));
   }

   #[test]
   fn hides_after_five_minutes_of_pause() {
      let mut player = Player::new();
      let now = Instant::now();
      let paused = Some(Playing {
         is_playing: false,
         ..song()
      });
      player.update(paused.clone(), now);
      let soon = now + Duration::from_secs(299);
      let late = now + HIDE_AFTER;
      assert!(!player.update(paused.clone(), soon));
      assert!(player.shown(soon).is_some());
      assert!(player.shown(late).is_none());
      assert!(player.update(paused.clone(), late), "it goes");
      assert!(!player.update(paused.clone(), late), "once only");
      assert!(player.update(Some(song()), late), "plays again");
      player.update(paused, late);
      let other = Some(Playing {
         title: "Other".to_owned(),
         is_playing: false,
         ..song()
      });
      player.update(other, late + HIDE_AFTER);
      assert!(player.shown(late + HIDE_AFTER).is_some(), "a new song");
   }

   #[test]
   fn clicks_do_what_vencord_does() {
      let mut player = Player::new();
      assert_eq!(player.click(Control::Next), Effect::None);
      player.playing = Some(song());
      let send = Effect::Send;
      assert_eq!(player.click(Control::Previous), send(Command::Seek(0)));
      assert_eq!(player.click(Control::Previous), send(Command::Previous));
      player.playing = Some(song());
      player.settings.previous_restarts = false;
      assert_eq!(player.click(Control::Previous), send(Command::Previous));
      for repeat in [Repeat::Context, Repeat::Track, Repeat::Off] {
         assert_eq!(player.click(Control::Repeat), send(Command::Repeat(repeat)));
      }
      assert_eq!(player.click(Control::PlayPause), send(Command::Pause));
      assert_eq!(player.click(Control::PlayPause), send(Command::Play));
      assert_eq!(player.click(Control::Shuffle), send(Command::Shuffle(true)));
      assert_eq!(
         player.click(Control::Seek(50)),
         send(Command::Seek(100_000))
      );
      assert_eq!(player.click(Control::Cover), Effect::Draw);
      assert!(player.is_cover_big);
      let find = |words: &str| Effect::Find(words.to_owned());
      assert_eq!(player.click(Control::Title), find("Resonance HOME"));
      assert_eq!(player.click(Control::Artist), find("HOME"));
   }

   #[test]
   fn searches_are_encoded() {
      assert_eq!(encoded("a b&c/ü"), "a%20b%26c%2F%C3%BC");
   }
}
