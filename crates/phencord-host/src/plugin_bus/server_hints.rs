//! What `forceOwnerCrown` and `showHiddenThings` tell about servers, for
//! `server_hints_hooks`.

use std::{
   collections::HashMap,
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

/// The owner of each server.
static OWNERS: LazyLock<Mutex<HashMap<u64, u64>>> = LazyLock::new(Mutex::default);
static CROWNS: AtomicBool = AtomicBool::new(false);
/// The servers that paused their invites, with the time in milliseconds since
/// 1970 until which they did, or `None` for good.
static PAUSED: LazyLock<Mutex<HashMap<u64, Option<u64>>>> = LazyLock::new(Mutex::default);
static TELLS_PAUSED: AtomicBool = AtomicBool::new(false);

fn change<V, R>(map: &Mutex<HashMap<u64, V>>, run: impl FnOnce(&mut HashMap<u64, V>) -> R) -> R {
   run(&mut map.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Whether owners always have their crown.
pub(crate) fn shows_crowns() -> bool {
   CROWNS.load(Ordering::Acquire)
}

/// Takes owners, `None` for a server that is gone. Returns whether crowns were
/// off.
pub(crate) fn set_owners(
   reset: bool,
   owners: impl IntoIterator<Item = (u64, Option<u64>)>,
) -> bool {
   change(&OWNERS, |known| {
      if reset {
         known.clear();
      }
      for (server, owner) in owners {
         match owner {
            Some(owner) => known.insert(server, owner),
            None => known.remove(&server),
         };
      }
   });
   !CROWNS.swap(true, Ordering::AcqRel)
}

/// Returns whether crowns were on.
pub(crate) fn forget_owners() -> bool {
   change(&OWNERS, HashMap::clear);
   CROWNS.swap(false, Ordering::AcqRel)
}

pub(super) fn is_owner(server: Option<u64>, person: u64) -> bool {
   server.is_some_and(|server| change(&OWNERS, |owners| owners.get(&server) == Some(&person)))
}

pub(super) fn tells_paused() -> bool {
   TELLS_PAUSED.load(Ordering::Acquire)
}

/// Takes all servers that paused their invites. Returns whether this was off.
pub(crate) fn set_paused(
   reset: bool,
   servers: impl IntoIterator<Item = (u64, Option<u64>)>,
) -> bool {
   change(&PAUSED, |paused| {
      if reset {
         paused.clear();
      }
      paused.extend(servers);
   });
   !TELLS_PAUSED.swap(true, Ordering::AcqRel)
}

/// Returns whether this was on.
pub(crate) fn forget_paused() -> bool {
   change(&PAUSED, HashMap::clear);
   TELLS_PAUSED.swap(false, Ordering::AcqRel)
}

pub(super) fn is_paused(server: u64, now_ms: u64) -> bool {
   change(&PAUSED, |paused| {
      paused
         .get(&server)
         .is_some_and(|until| until.is_none_or(|until| until > now_ms))
   })
}

#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn knows_the_owner_of_each_server() {
      let _lock = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      forget_owners();
      assert!(set_owners(true, [(1, Some(7)), (2, Some(8))]));
      assert!(!set_owners(false, [(2, None)]));
      assert!(is_owner(Some(1), 7));
      assert!(!is_owner(Some(1), 8));
      assert!(!is_owner(Some(2), 8), "gone");
      assert!(!is_owner(None, 7), "in a group");
      assert!(forget_owners());
      assert!(!is_owner(Some(1), 7));
   }

   #[test]
   fn a_pause_ends() {
      let _lock = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      forget_paused();
      assert!(set_paused(true, [(1, None), (2, Some(50))]));
      assert!(is_paused(1, 99) && is_paused(2, 49));
      assert!(!is_paused(2, 50) && !is_paused(3, 0));
      assert!(forget_paused());
      assert!(!is_paused(1, 0));
   }
}
