//! Which window of Discord the wallpaper lies behind.
//!
//! Only the account window becomes see-through, and only while the wallpaper
//! lies behind that very window. Discord opens others next to it, one for a
//! call for example, and from outside nothing tells them apart. So whoever
//! switches the account window names it here, and the wallpaper stays with it.

use std::sync::{
   Mutex,
   MutexGuard,
   PoisonError,
};

/// Windows go by their handle or address, `0` stands for none.
pub(crate) struct Host {
   /// The account window, once somebody named it.
   told:   usize,
   /// The window that has the wallpaper behind it now.
   behind: usize,
}

static HOST: Mutex<Host> = Mutex::new(Host::new());

/// The thread that moves the wallpaper and Discord's UI thread both decide
/// under this lock, so neither acts on a place that has just changed.
pub(crate) fn host() -> MutexGuard<'static, Host> {
   HOST.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Host {
   const fn new() -> Self {
      Self {
         told:   0,
         behind: 0,
      }
   }

   /// Names the account window. Returns whether the wallpaper lies behind it
   /// already; if not, the next [`choose`](Self::choose) sends it there.
   pub(crate) fn tell(&mut self, window: usize) -> bool {
      self.told = window;
      self.is_behind(window)
   }

   /// The account window, `0` before anybody named it.
   #[cfg(target_os = "macos")]
   pub(crate) fn told(&self) -> usize {
      self.told
   }

   pub(crate) fn is_behind(&self, window: usize) -> bool {
      window != 0 && self.behind == window
   }

   /// The wallpaper has arrived behind `window`.
   pub(crate) fn arrived(&mut self, window: usize) {
      self.behind = window;
   }

   /// The wallpaper is taken away. Returns the window it lay behind. The names
   /// are forgotten, because a later window may have the same one.
   pub(crate) fn leave(&mut self) -> usize {
      std::mem::replace(self, Self::new()).behind
   }

   /// Picks the window for the wallpaper: the account window as long as it is
   /// open, even hidden, since it is see-through when it comes back. Before
   /// anybody named it the current window stays while it is visible, and then
   /// `find` looks for another one.
   ///
   /// Returns the window and the one the wallpaper leaves for it, if that is
   /// still open. Until the wallpaper has [`arrived`](Self::arrived) it lies
   /// behind none.
   pub(crate) fn choose(
      &mut self,
      is_open: impl Fn(usize) -> bool,
      is_visible: impl Fn(usize) -> bool,
      find: impl FnOnce() -> usize,
   ) -> (Option<usize>, Option<usize>) {
      let open = |window: usize| (window != 0 && is_open(window)).then_some(window);
      self.told = open(self.told).unwrap_or(0);
      let current = open(self.behind);
      let chosen = open(self.told)
         .or(current.filter(|&window| is_visible(window)))
         .or_else(|| open(find()))
         .or(current);
      if chosen != Some(self.behind) {
         self.behind = 0;
      }
      (chosen, current.filter(|_| chosen != current))
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const ACCOUNT: usize = 0xA0;
   const CALL: usize = 0xC0;

   /// The windows that are open, the visible ones by size.
   struct Screen {
      open:    Vec<usize>,
      visible: Vec<usize>,
   }

   impl Screen {
      fn choose(&self, host: &mut Host) -> (Option<usize>, Option<usize>) {
         host.choose(
            |window| self.open.contains(&window),
            |window| self.visible.contains(&window),
            || self.visible.first().copied().unwrap_or(0),
         )
      }

      /// What the thread with the wallpaper does whenever it wakes up.
      fn move_wallpaper(&self, host: &mut Host) -> Option<usize> {
         let (chosen, _) = self.choose(host);
         if let Some(window) = chosen.filter(|window| self.visible.contains(window)) {
            host.arrived(window);
         }
         chosen
      }
   }

   #[test]
   fn the_wallpaper_goes_to_the_named_window_and_not_to_the_larger_one() {
      let mut host = Host::new();
      let screen = Screen {
         open:    vec![CALL, ACCOUNT],
         visible: vec![CALL, ACCOUNT],
      };
      assert_eq!(screen.move_wallpaper(&mut host), Some(CALL));

      assert!(!host.tell(ACCOUNT), "it lies behind the call");
      assert_eq!(screen.choose(&mut host), (Some(ACCOUNT), Some(CALL)));
      assert!(!host.tell(ACCOUNT), "it is on its way");
      assert!(!host.is_behind(CALL));
      host.arrived(ACCOUNT);
      assert!(host.tell(ACCOUNT));
      assert_eq!(screen.choose(&mut host), (Some(ACCOUNT), None));
      assert!(host.tell(ACCOUNT));
   }

   #[test]
   fn the_wallpaper_stays_with_a_hidden_account_window() {
      let mut host = Host::new();
      let mut screen = Screen {
         open:    vec![CALL, ACCOUNT],
         visible: vec![ACCOUNT, CALL],
      };
      host.tell(ACCOUNT);
      screen.move_wallpaper(&mut host);
      // In the tray, with the call still on the screen.
      screen.visible = vec![CALL];
      assert_eq!(screen.move_wallpaper(&mut host), Some(ACCOUNT));
      assert!(host.tell(ACCOUNT));
      // Named while it is hidden: nothing arrives before it is back.
      host = Host::new();
      screen.move_wallpaper(&mut host);
      assert!(!host.tell(ACCOUNT));
      assert_eq!(screen.move_wallpaper(&mut host), Some(ACCOUNT));
      assert!(!host.tell(ACCOUNT));
      screen.visible = vec![CALL, ACCOUNT];
      screen.move_wallpaper(&mut host);
      assert!(host.tell(ACCOUNT));
   }

   #[test]
   fn a_closed_account_window_is_forgotten() {
      let mut host = Host::new();
      let mut screen = Screen {
         open:    vec![ACCOUNT, CALL],
         visible: vec![ACCOUNT, CALL],
      };
      host.tell(ACCOUNT);
      screen.move_wallpaper(&mut host);
      (screen.open, screen.visible) = (vec![CALL], vec![CALL]);
      assert_eq!(
         screen.choose(&mut host),
         (Some(CALL), None),
         "nothing to give back to a closed window"
      );
      host.arrived(CALL);
      // The system gives its name to another window, which nobody named.
      (screen.open, screen.visible) = (vec![CALL, ACCOUNT], vec![ACCOUNT, CALL]);
      assert_eq!(screen.move_wallpaper(&mut host), Some(CALL));
      // The account window is opened again.
      const REOPENED: usize = 0xB0;
      (screen.open, screen.visible) = (vec![CALL, REOPENED], vec![CALL, REOPENED]);
      assert!(!host.tell(REOPENED));
      assert_eq!(screen.move_wallpaper(&mut host), Some(REOPENED));
      assert!(host.tell(REOPENED));
   }

   #[test]
   fn before_anybody_names_a_window_the_visible_one_is_kept() {
      let mut host = Host::new();
      let mut screen = Screen {
         open:    vec![ACCOUNT, CALL],
         visible: vec![ACCOUNT],
      };
      assert_eq!(screen.move_wallpaper(&mut host), Some(ACCOUNT));
      screen.visible = vec![CALL, ACCOUNT];
      assert_eq!(screen.choose(&mut host), (Some(ACCOUNT), None));
      screen.visible = vec![CALL];
      assert_eq!(screen.choose(&mut host), (Some(CALL), Some(ACCOUNT)));
      host.arrived(CALL);
      // Nothing else to go to, so it waits for the hidden one.
      screen.visible = vec![];
      assert_eq!(screen.choose(&mut host), (Some(CALL), None));
      screen.open = vec![];
      assert_eq!(screen.choose(&mut host), (None, None));
   }

   #[test]
   fn a_wallpaper_that_is_taken_away_lies_behind_nothing() {
      let mut host = Host::new();
      host.tell(ACCOUNT);
      host.arrived(ACCOUNT);
      assert_eq!(host.leave(), ACCOUNT);
      assert!(!host.is_behind(ACCOUNT));
      assert_eq!(host.leave(), 0);
      let screen = Screen {
         open:    vec![CALL, ACCOUNT],
         visible: vec![CALL, ACCOUNT],
      };
      assert_eq!(screen.choose(&mut host), (Some(CALL), None));
   }
}
