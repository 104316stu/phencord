//! Whether Discord is dark or light. A part of the window can have a theme of
//! its own, such as a coloured profile: both are asked for in each frame then,
//! and only the one of the window counts.

use std::{
   sync::{
      LazyLock,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
   time::Instant,
};

use phencord_themes::{
   ThemeEngine,
   ThemeMode,
};

/// So long the known mode has to be gone before the other one replaces it.
const SETTLE_MS: u64 = 400;

static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static LIVE: Settling = Settling::new();

struct Settling {
   is_known: AtomicBool,
   /// Since when only the other mode was seen, 0 for not at all.
   since_ms: AtomicU64,
}

impl Settling {
   const fn new() -> Self {
      Self {
         is_known: AtomicBool::new(false),
         since_ms: AtomicU64::new(0),
      }
   }

   /// Whether the mode that was just seen is the one of the window from now on.
   fn takes_over(&self, is_active: bool, now_ms: impl FnOnce() -> u64) -> bool {
      let since = self.since_ms.load(Ordering::Relaxed);
      if is_active {
         if since != 0 {
            self.since_ms.store(0, Ordering::Relaxed);
         }
         return false;
      }
      if !self.is_known.swap(true, Ordering::Relaxed) {
         return true;
      }
      let now = now_ms().max(1);
      if since == 0 {
         self.since_ms.store(now, Ordering::Relaxed);
         return false;
      }
      if now.saturating_sub(since) < SETTLE_MS {
         return false;
      }
      self.since_ms.store(0, Ordering::Relaxed);
      true
   }
}

/// Notes that a theme with `mode` was asked for. Returns whether it is the mode
/// of the window.
pub(super) fn saw(mode: ThemeMode) -> bool {
   let engine = ThemeEngine::global();
   let is_active = engine.active_mode() == mode;
   let now_ms = || START.elapsed().as_millis() as u64;
   if !LIVE.takes_over(is_active, now_ms) {
      return is_active;
   }
   if engine.set_active_mode(mode) {
      log::info!("mana_theme: detected Discord appearance mode {mode:?}");
      crate::ui_tap::on_theme_mode_changed();
   }
   true
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_first_mode_counts_at_once() {
      let settling = Settling::new();
      assert!(settling.takes_over(false, || 5));
   }

   #[test]
   fn a_part_with_a_theme_of_its_own_changes_nothing() {
      let settling = Settling::new();
      settling.takes_over(false, || 0);
      for frame in 1..500 {
         assert!(!settling.takes_over(true, || unreachable!()));
         assert!(!settling.takes_over(false, || frame * 16));
         assert!(!settling.takes_over(false, || frame * 16 + 1));
      }
   }

   #[test]
   fn another_mode_takes_over_once_the_old_one_is_gone() {
      let settling = Settling::new();
      settling.takes_over(false, || 0);
      assert!(!settling.takes_over(false, || 1000));
      assert!(!settling.takes_over(false, || 1000 + SETTLE_MS - 1));
      assert!(settling.takes_over(false, || 1000 + SETTLE_MS));
      assert!(!settling.takes_over(true, || unreachable!()));
   }
}
