//! The menus of direct messages and groups. Discord builds them as menus of a
//! person, so what builds their rows tells here which channel they belong to.

use std::{
   collections::{
      BTreeSet,
      HashSet,
   },
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicU32,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use super::targets::TARGET_FRESHNESS_MS;
use crate::plugins::api::menus::{
   MenuKind,
   MenuTarget,
};

const DM_MENU_PREFIX: &str = "dm-menu-";
/// The entries of `pinDms`, in place of Discord's "Pin".
const PIN_ENTRY_PREFIX: &str = "pin-dms-";
/// Rows of one menu come at once, later ones are of another menu.
const NEXT_MENU: Duration = Duration::from_millis(500);
/// Menus in a row that may come without the entries.
const MAX_WITHOUT_ENTRIES: u32 = 2;
const MAX_LOGGED: usize = 32;

#[derive(Clone, Copy)]
struct Opened {
   at:      Instant,
   channel: u64,
   user:    Option<u64>,
}

static OPENED: Mutex<Option<Opened>> = Mutex::new(None);
/// Menus of direct messages since one had the entries.
static WITHOUT_ENTRIES: AtomicU32 = AtomicU32::new(0);
static LOGGED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Discord collects the rows for the menu of a direct message with `user`, or
/// of a group.
pub(crate) fn record_dm_menu(channel: u64, user: Option<u64>) {
   let now = Instant::now();
   let mut opened = OPENED.lock().unwrap_or_else(PoisonError::into_inner);
   let is_same = opened.is_some_and(|last| last.channel == channel && now - last.at < NEXT_MENU);
   if user.is_some() && !is_same {
      WITHOUT_ENTRIES.fetch_add(1, Ordering::AcqRel);
   }
   *opened = Some(Opened {
      at: now,
      channel,
      user,
   });
}

/// Whether the menu being built will have the entries of the plugin, as far as
/// the ones before it tell. Otherwise nobody could pin anything any more.
pub(crate) fn shows_dm_entries() -> bool {
   WITHOUT_ENTRIES.load(Ordering::Acquire) <= MAX_WITHOUT_ENTRIES
}

/// The direct message or group a menu belongs to.
pub(super) fn classify(menu_id: &str) -> Option<MenuTarget> {
   let number: u64 = menu_id.rsplit_once('-')?.1.parse().ok()?;
   let opened = OPENED
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .filter(|last| last.at.elapsed() <= Duration::from_millis(TARGET_FRESHNESS_MS))
      .filter(|last| last.channel == number || last.user == Some(number));
   let (channel, user) = match opened {
      Some(last) => (last.channel, last.user),
      None if menu_id.starts_with(DM_MENU_PREFIX) => (number, None),
      None => return None,
   };
   let mut target = MenuTarget::new(MenuKind::User);
   target.channel_id = Some(channel);
   target.user_id = user;
   target.menu_id = Some(menu_id.to_owned());
   Some(target)
}

/// The ids of the rows a menu gets.
pub(super) fn entries_added<'a>(mut ids: impl Iterator<Item = &'a str>) {
   if ids.any(|id| id.starts_with(PIN_ENTRY_PREFIX)) {
      WITHOUT_ENTRIES.store(0, Ordering::Release);
   }
}

/// Every group of digits as one `#`.
fn without_digits(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for c in text.chars() {
      if !c.is_ascii_digit() {
         out.push(c);
      } else if !out.ends_with('#') {
         out.push('#');
      }
   }
   out
}

/// Writes the kind of a menu into the log, once for each.
pub(super) fn log_kind(menu_id: &str, row_ids: &HashSet<String>, target: Option<&MenuTarget>) {
   let kind = without_digits(menu_id);
   let mut logged = LOGGED.lock().unwrap_or_else(PoisonError::into_inner);
   if logged.len() >= MAX_LOGGED || logged.contains(&kind) {
      return;
   }
   let rows: BTreeSet<String> = row_ids.iter().map(|id| without_digits(id)).collect();
   log::info!(
      "menus: first '{kind}', taken for {:?}{}, rows {rows:?}",
      target.map(|t| t.kind),
      if target.is_some_and(|t| t.channel_id.is_some()) {
         " of a channel"
      } else {
         ""
      },
   );
   logged.insert(kind);
}

/// For tests that open menus: one at a time, each as if it was the first.
#[cfg(test)]
pub(crate) fn lock_for_tests() -> std::sync::MutexGuard<'static, ()> {
   static LOCK: Mutex<()> = Mutex::new(());
   let lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   *OPENED.lock().unwrap_or_else(PoisonError::into_inner) = None;
   WITHOUT_ENTRIES.store(0, Ordering::Release);
   lock
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::menus::pipeline2::classify_hosted_menu;

   const CHANNEL: u64 = 300_000_000_000_000_001;
   const PERSON: u64 = 200_000_000_000_000_001;

   #[test]
   fn pins_menus_of_direct_messages_know_their_channel() {
      let _lock = lock_for_tests();
      let ids = |menu: &str| {
         let target = classify(menu)?;
         assert_eq!((target.kind, target.guild_id), (MenuKind::User, None));
         Some((target.channel_id.unwrap(), target.user_id))
      };
      let of_person = format!("user-menu-{PERSON}");
      let of_channel = format!("dm-menu-{CHANNEL}");
      assert_eq!(ids(&of_person), None);
      assert_eq!(ids(&of_channel), Some((CHANNEL, None)));

      record_dm_menu(CHANNEL, Some(PERSON));
      for menu in [&of_person, &of_channel, &format!("anything-{PERSON}")] {
         assert_eq!(ids(menu), Some((CHANNEL, Some(PERSON))), "{menu}");
      }
      for menu in ["user-menu-7", "expression-picker", "", "user-menu-", "-"] {
         assert_eq!(ids(menu), None, "{menu}");
      }
      let target = classify_hosted_menu(&of_person, &HashSet::new()).unwrap();
      assert_eq!(target.channel_id, Some(CHANNEL));

      record_dm_menu(CHANNEL, None);
      assert_eq!(ids(&of_channel), Some((CHANNEL, None)));
      assert_eq!(ids(&of_person), None);

      let long_ago = Instant::now().checked_sub(Duration::from_millis(TARGET_FRESHNESS_MS + 1));
      if let Some(at) = long_ago {
         *OPENED.lock().unwrap() = Some(Opened {
            at,
            channel: CHANNEL,
            user: Some(PERSON),
         });
         assert_eq!(ids(&of_person), None, "of an earlier menu");
      }
   }

   #[test]
   fn pins_of_discord_come_back_when_the_entries_do_not_show() {
      let _lock = lock_for_tests();
      // The rows of one menu may be collected more than once.
      for _ in 0..9 {
         record_dm_menu(CHANNEL, Some(PERSON));
      }
      assert!(shows_dm_entries());
      record_dm_menu(CHANNEL + 1, Some(PERSON));
      assert!(shows_dm_entries());
      record_dm_menu(CHANNEL + 2, Some(PERSON));
      assert!(!shows_dm_entries());
      entries_added(["copy-id", "view-raw"].into_iter());
      assert!(!shows_dm_entries());
      entries_added(["copy-id", "pin-dms-to-0"].into_iter());
      assert!(shows_dm_entries());
      // Discord's "Pin" stays in groups, whose menus do not count.
      for channel in 0..9 {
         record_dm_menu(channel, None);
      }
      assert!(shows_dm_entries());
   }

   #[test]
   fn pins_log_shows_no_ids() {
      assert_eq!(
         without_digits("user-menu-200000000000000001/3x"),
         "user-menu-#/#x"
      );
   }
}
