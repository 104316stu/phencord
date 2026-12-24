//! "In voice for …" in the card that Discord shows for a person in a voice
//! channel, by the `callTimer` plugin as in Vencord.

use std::{
   collections::HashMap,
   sync::{
      LazyLock,
      Mutex,
      Once,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
   time::{
      Duration,
      SystemTime,
      UNIX_EPOCH,
   },
};

use super::{
   builder::Builder,
   place::Place,
   raw_div::RawAnyElement,
   symbols::SYMBOLS,
};

const TEXT_PX: f32 = 14.0;
const LINE_PX: f32 = 18.0;
const AROUND_PX: f32 = 12.0;
const SECOND: Duration = Duration::from_secs(1);

/// Who joined when, in milliseconds since 1970.
static JOINED: LazyLock<Mutex<HashMap<u64, u64>>> = LazyLock::new(Mutex::default);
static IS_ON: AtomicBool = AtomicBool::new(false);
static IS_HUMAN: AtomicBool = AtomicBool::new(false);
/// The person on the card, `0` for none that is known.
static PERSON: AtomicU64 = AtomicU64::new(0);
static PLACE: Place = Place::new();
/// The card was drawn since the clock looked last, and the clock runs.
static WAS_DRAWN: AtomicBool = AtomicBool::new(false);
static IS_TICKING: AtomicBool = AtomicBool::new(false);

fn with_joined<R>(run: impl FnOnce(&mut HashMap<u64, u64>) -> R) -> R {
   run(&mut JOINED.lock().unwrap_or_else(PoisonError::into_inner))
}

pub(crate) fn is_on() -> bool {
   IS_ON.load(Ordering::Acquire)
}

/// Takes who joined when, `None` for who left. Returns whether this was off.
pub(crate) fn set(
   is_human: bool,
   reset: bool,
   people: impl IntoIterator<Item = (u64, Option<u64>)>,
) -> bool {
   with_joined(|joined| {
      if reset {
         joined.clear();
      }
      for (person, at) in people {
         match at {
            Some(at) => joined.insert(person, at),
            None => joined.remove(&person),
         };
      }
   });
   IS_HUMAN.store(is_human, Ordering::Release);
   !IS_ON.swap(true, Ordering::AcqRel)
}

/// Returns whether this was on.
pub(crate) fn turn_off() -> bool {
   with_joined(HashMap::clear);
   IS_ON.swap(false, Ordering::AcqRel)
}

/// Discord's ids have the person on the card as the number of one.
fn person_of(numbers: impl IntoIterator<Item = u64>) -> Option<u64> {
   with_joined(|joined| {
      numbers
         .into_iter()
         .find(|number| joined.contains_key(number))
   })
}

/// A part inside of the card has the id number `number`. Draws the card again
/// if that tells whose it is.
pub(crate) fn is_about(number: u64) {
   if is_on()
      && PERSON.load(Ordering::Acquire) != number
      && person_of([number]).is_some()
      && PERSON.swap(number, Ordering::AcqRel) != number
   {
      PLACE.wake();
      PLACE.refresh();
   }
}

/// The line for the card, which is being laid out in `view` inside of elements
/// whose ids have `numbers`, the nearest first.
pub(crate) fn build(
   view: Option<u64>,
   numbers: impl IntoIterator<Item = u64>,
) -> Option<RawAnyElement> {
   if !is_on() {
      return None;
   }
   PLACE.seen(view);
   if let Some(person) = person_of(numbers) {
      PERSON.store(person, Ordering::Release);
   }
   let person = PERSON.load(Ordering::Acquire);
   let Some(at) = with_joined(|joined| joined.get(&person).copied()) else {
      static FIRST: Once = Once::new();
      FIRST.call_once(|| {
         let known = with_joined(|joined| joined.len());
         log::info!("callTimer: the card is about nobody known, of {known}");
      });
      return None;
   };
   WAS_DRAWN.store(true, Ordering::Release);
   tick();
   let now = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map_or(0, |since| since.as_millis());
   let seconds = u64::try_from(now).unwrap_or(0).saturating_sub(at) / 1_000;
   let time = duration(seconds, IS_HUMAN.load(Ordering::Acquire));
   let b = Builder::new(SYMBOLS.get()?);
   let line = b.style_div(b.raw_div(), |s| {
      s.font_size(TEXT_PX);
      s.line_height(LINE_PX);
      s.text_color(b.pal.text_voice);
      s.flex_shrink(0.0);
      s.padding(AROUND_PX, AROUND_PX, 0.0, AROUND_PX);
   });
   let line = b.push_owned_str(line, &format!("In voice for {time}"))?;
   Some(b.div_into_any(line))
}

/// Draws the card each second while it is there.
fn tick() {
   if cfg!(test) || IS_TICKING.swap(true, Ordering::AcqRel) {
      return;
   }
   let clock = std::thread::Builder::new()
      .name("phencord-voice-hover".to_owned())
      .spawn(|| {
         loop {
            std::thread::sleep(SECOND);
            if !WAS_DRAWN.swap(false, Ordering::AcqRel) || !is_on() {
               break;
            }
            PLACE.refresh();
         }
         // The next card may be about somebody else.
         PERSON.store(0, Ordering::Release);
         IS_TICKING.store(false, Ordering::Release);
      });
   if clock.is_err() {
      IS_TICKING.store(false, Ordering::Release);
   }
}

/// As Vencord's `formatDuration`.
fn duration(seconds: u64, is_human: bool) -> String {
   let (days, hours) = (seconds / 86_400, seconds / 3_600 % 24);
   let (minutes, seconds) = (seconds / 60 % 60, seconds % 60);
   let mut out = String::new();
   if days > 0 {
      out = format!("{days}d ");
   }
   if is_human {
      if days > 0 || hours > 0 {
         out += &format!("{hours}h ");
      }
      if days > 0 || hours > 0 || minutes > 0 {
         out += &format!("{minutes}m ");
      }
      return out + &format!("{seconds}s");
   }
   out + &format!("{hours:02}:{minutes:02}:{seconds:02}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn times_look_as_in_vencord() {
      assert_eq!(duration(3_723, false), "01:02:03");
      assert_eq!(duration(3_723, true), "1h 2m 3s");
      assert_eq!(duration(59, true), "59s");
      assert_eq!(
         duration(30 * 86_400 + 23 * 3_600 + 42, false),
         "30d 23:00:42"
      );
      assert_eq!(
         duration(30 * 86_400 + 23 * 3_600 + 42, true),
         "30d 23h 0m 42s"
      );
   }

   #[test]
   fn finds_the_person_among_the_numbers() {
      assert!(set(false, true, [(7, Some(1)), (8, Some(2)), (9, None)]));
      assert!(!set(true, false, [(8, None)]));
      assert_eq!(person_of([3, 8, 7]), Some(7));
      assert_eq!(person_of([3, 8]), None);
      is_about(3);
      assert_eq!(PERSON.load(Ordering::Acquire), 0);
      assert!(turn_off());
      assert_eq!(person_of([7]), None);
      assert!(!turn_off());
   }
}
