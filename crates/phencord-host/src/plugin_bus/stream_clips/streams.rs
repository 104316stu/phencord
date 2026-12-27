//! The streams that run, each with its recorder.

use std::{
   collections::BTreeMap,
   mem,
   sync::{
      Mutex,
      MutexGuard,
      PoisonError,
      atomic::Ordering,
   },
   time::{
      Duration,
      Instant,
   },
};

use super::{
   SECONDS,
   is_wanted,
   keys,
   recorder::{
      Copy,
      Recorder,
      Shown,
   },
};

/// A stream that ended can still be saved for this long.
const STAYS: Duration = Duration::from_secs(60);
/// More at once would be too much for the graphics card.
const MAX_RECORDERS: usize = 3;
const MAX_KNOWN: usize = 64;
/// So many pictures in a row that can't be taken end the recording.
const MAX_FAILED: u32 = 60;

enum State {
   /// No picture came yet, or its recorder was let go.
   Known,
   Starting,
   Runs(Box<Recorder>),
   /// It can't be recorded.
   Failed,
}

struct Stream {
   user:   u64,
   name:   Option<String>,
   state:  State,
   seen:   Instant,
   failed: u32,
}

static STREAMS: Mutex<BTreeMap<String, Stream>> = Mutex::new(BTreeMap::new());

fn streams() -> MutexGuard<'static, BTreeMap<String, Stream>> {
   STREAMS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The own stream is only a small preview and has another sort of id.
fn is_of_somebody_else(id: &str) -> bool {
   id.starts_with(|c: char| c.is_ascii_digit())
}

/// Somebody shares a screen under this id. Noted while the plugin is off too.
pub(super) fn announced(id: &str, user: u64) {
   if !is_of_somebody_else(id) {
      return;
   }
   let mut streams = streams();
   if streams.len() >= MAX_KNOWN {
      streams.retain(|_, stream| !matches!(stream.state, State::Known | State::Failed));
   }
   let stream = streams.entry(id.to_owned()).or_insert_with(|| {
      Stream {
         user,
         name: None,
         state: State::Known,
         seen: Instant::now(),
         failed: 0,
      }
   });
   if matches!(stream.state, State::Failed) {
      stream.state = State::Known;
   }
   stream.failed = 0;
}

/// Asks for the name of who shares, for the clip.
fn ask_name(id: String) {
   let user = match streams().get(&id) {
      Some(stream) if stream.name.is_none() => stream.user,
      _ => return,
   };
   crate::actions::read(
      move |view| {
         view
            .user(user)
            .map(|user| user.global_name.unwrap_or(user.username))
      },
      move |name| {
         if let Some(stream) = streams().get_mut(&id) {
            stream.name = name.flatten();
         }
      },
   );
}

/// Discord is about to draw a picture of this stream. Runs on its own thread,
/// so it never waits.
pub(super) fn picture(id: &str, shown: impl FnOnce() -> Option<Shown>) {
   let Ok(mut streams) = STREAMS.try_lock() else {
      return;
   };
   let running = streams
      .values()
      .filter(|stream| matches!(stream.state, State::Runs(_) | State::Starting))
      .count();
   let Some(stream) = streams.get_mut(id) else {
      return;
   };
   match &mut stream.state {
      State::Known if running < MAX_RECORDERS => {
         if let Some(shown) = shown() {
            stream.state = State::Starting;
            stream.seen = Instant::now();
            start(id.to_owned(), shown);
         }
      },
      State::Runs(recorder) => {
         stream.seen = Instant::now();
         match shown().map(|shown| recorder.take(shown)) {
            Some(Ok(())) => stream.failed = 0,
            Some(Err(error)) => {
               stream.failed += 1;
               if stream.failed == 1 {
                  log::warn!("streamClips: a picture could not be taken: {error}");
               }
            },
            None => stream.failed += 1,
         }
         if stream.failed >= MAX_FAILED {
            log::warn!("streamClips: this stream can't be recorded");
            let ended = mem::replace(&mut stream.state, State::Failed);
            drop(streams);
            let_go(vec![ended]);
         }
      },
      State::Known | State::Starting | State::Failed => {},
   }
}

/// Makes the recorder on a thread of its own.
fn start(id: String, shown: Shown) {
   let copy = Copy::of(shown.handle);
   let made = std::thread::Builder::new()
      .name("phencord-stream-clips-start".to_owned())
      .spawn(move || {
         let handle = copy.as_ref().map_or(shown.handle, Copy::handle);
         let recorder = Recorder::new(handle, SECONDS.load(Ordering::Relaxed));
         drop(copy);
         let state = match recorder {
            Ok(recorder) => {
               log::info!(
                  "streamClips: records a stream of {}x{}",
                  shown.size.0,
                  shown.size.1
               );
               State::Runs(Box::new(recorder))
            },
            Err(error) => {
               log::warn!("streamClips: no recorder for this stream: {error}");
               State::Failed
            },
         };
         let mut state = Some(state);
         if is_wanted() {
            if let Some(stream) = self::streams().get_mut(&id) {
               stream.state = state.take().unwrap_or(State::Known);
            }
         }
         if state.is_none() {
            ask_name(id);
            keys::listen();
         }
      });
   if let Err(error) = made {
      log::warn!("streamClips: no thread for the recorder: {error}");
   }
}

/// The encoder needs a moment to stop, so not on Discord's own thread.
fn let_go(ended: Vec<State>) {
   if !ended.is_empty() {
      std::thread::spawn(move || drop(ended));
   }
}

/// Lets go of streams that ended a while ago. `false` if none is left.
pub(super) fn tidy() -> bool {
   let mut ended = Vec::new();
   let mut streams = streams();
   for stream in streams.values_mut() {
      if matches!(stream.state, State::Runs(_)) && stream.seen.elapsed() > STAYS {
         ended.push(mem::replace(&mut stream.state, State::Known));
      }
      if let State::Runs(recorder) = &stream.state {
         recorder
            .kept()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_seconds(SECONDS.load(Ordering::Relaxed));
      }
   }
   let left = streams
      .values()
      .any(|stream| matches!(stream.state, State::Runs(_)));
   drop(streams);
   if !ended.is_empty() {
      log::info!("streamClips: let go of {} ended stream(s)", ended.len());
   }
   let_go(ended);
   left
}

/// Ends every recording. The streams stay known, as Discord tells of each only
/// once and the plugin may be switched on again.
pub(super) fn end_all() {
   let ended = streams()
      .values_mut()
      .map(|stream| mem::replace(&mut stream.state, State::Known))
      .collect();
   let_go(ended);
}

/// What `use_it` makes of each stream that is recorded.
pub(super) fn each<T>(mut use_it: impl FnMut(Option<&str>, u64, &Recorder) -> T) -> Vec<T> {
   streams()
      .values()
      .filter_map(|stream| {
         match &stream.state {
            State::Runs(recorder) => Some(use_it(stream.name.as_deref(), stream.user, recorder)),
            _ => None,
         }
      })
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn only_streams_of_others_are_recorded() {
      assert!(is_of_somebody_else("1-244769848"));
      assert!(!is_of_somebody_else("screen-handle:131073"));
      assert!(!is_of_somebody_else(""));
   }
}
