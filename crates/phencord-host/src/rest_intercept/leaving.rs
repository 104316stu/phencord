//! What the user leaves or removes: the gateway tells of it in the same words
//! as when others remove the user. Only the ids of such requests are kept, and
//! only while a plugin wants to tell the two apart.

#![forbid(unsafe_code)]

use std::{
   collections::VecDeque,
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

use super::filter::{
   parse_and_normalize,
   parse_snowflake,
};

/// `http::Method::DELETE`.
pub(super) const METHOD_DELETE_TAG: u8 = 4;
/// The gateway answers sooner.
const KEPT_FOR: Duration = Duration::from_secs(60);
const MAX_KEPT: usize = 256;

static IS_WATCHED: AtomicBool = AtomicBool::new(false);
static LEFT: Mutex<VecDeque<(u64, Instant)>> = Mutex::new(VecDeque::new());

pub(crate) fn watch(on: bool) {
   IS_WATCHED.store(on, Ordering::Release);
   if !on {
      LEFT.lock().unwrap_or_else(PoisonError::into_inner).clear();
   }
}

#[inline]
pub(crate) fn is_watched() -> bool {
   IS_WATCHED.load(Ordering::Relaxed)
}

/// The server, group or person that a request leaves or removes.
fn target(method_tag: u8, path: &[u8]) -> Option<u64> {
   if method_tag != METHOD_DELETE_TAG {
      return None;
   }
   match parse_and_normalize(path)?.0.as_slice() {
      ["users", "@me", "guilds" | "relationships", id] | ["channels", id] => parse_snowflake(id),
      _ => None,
   }
}

/// Looks at a request that is about to be sent.
pub(super) fn note(method_tag: u8, path: &[u8]) {
   let Some(id) = target(method_tag, path) else {
      return;
   };
   log::debug!("rest_intercept: the user leaves or removes something");
   let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
   if left.len() >= MAX_KEPT {
      left.pop_front();
   }
   left.push_back((id, Instant::now()));
}

/// Whether the user just left or removed `id`.
pub(crate) fn was_left(id: u64) -> bool {
   let left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
   left
      .iter()
      .any(|&(left, at)| left == id && at.elapsed() < KEPT_FOR)
}

#[cfg(test)]
mod tests {
   use super::*;

   const ID: u64 = 123_456_789_012_345_678;

   #[test]
   fn only_what_the_user_leaves_counts() {
      let target = |method, path: &str| target(method, path.as_bytes());
      for path in [
         "/api/v9/users/@me/guilds/123456789012345678",
         "/users/@me/relationships/123456789012345678",
         "/channels/123456789012345678?silent=false",
      ] {
         assert_eq!(target(METHOD_DELETE_TAG, path), Some(ID), "{path}");
         assert_eq!(target(1, path), None, "{path}");
      }
      for path in [
         "/channels/123456789012345678/messages/123456789012345678",
         "/users/@me/guilds/123456789012345678/settings",
         "/users/@me/guilds/x",
         "/auth/logout",
      ] {
         assert_eq!(target(METHOD_DELETE_TAG, path), None, "{path}");
      }
   }

   #[test]
   fn ids_are_kept_while_somebody_watches() {
      watch(true);
      let own = ID + 1;
      note(
         METHOD_DELETE_TAG,
         format!("/users/@me/guilds/{own}").as_bytes(),
      );
      assert!(was_left(own));
      assert!(!was_left(ID + 2));
      watch(false);
      assert!(!was_left(own));
   }
}
