//! The status `AutoDndWhilePlaying` gives the account while a game runs, and
//! the way back.
//!
//! Discord keeps the new status in the account, also when it is closed or the
//! plugin goes off before the game ends. The status from before the game waits
//! for that among the ones that come back with the plugin, and on the disk. It
//! is forgotten as soon as somebody picks a status during the game.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   sync::{
      PoisonError,
      atomic::Ordering,
   },
};

use phencord_common::PhencordPaths;
use phencord_sdk::types_v2_system::{
   AutoDndPolicy,
   UserStatus,
};

use super::{
   super::store,
   AUTO_DND_ACTIVE,
   STORE,
   V2PolicyStore,
   upsert_opt,
};

const BEFORE_GAME: &str = "statusBeforeGame";

/// A game that runs, and what Discord says about the status meanwhile.
#[derive(Debug)]
struct Game {
   /// The status as long as nobody picks another one.
   expected:   UserStatus,
   /// Whether Discord has said so since. Until then it may still repeat the
   /// status from before.
   is_settled: bool,
   /// Whether somebody has picked another one. From then on others see what
   /// was picked.
   is_picked:  bool,
}

#[derive(Debug, Default)]
pub(super) struct AutoDnd {
   pub(super) policies: BTreeMap<String, AutoDndPolicy>,
   game:                Option<Game>,
   /// What the account had before a game during which Discord was closed.
   left_behind:         Option<UserStatus>,
   paths:               Option<PhencordPaths>,
}

impl AutoDnd {
   fn stop_without_policy(&mut self) {
      if !self.policies.values().any(|policy| policy.enabled) {
         self.game = None;
         self.left_behind = None;
      }
   }

   /// `restored` is the status that comes back now that the plugin is off.
   pub(super) fn revoke(&mut self, plugin_id: &str, restored: Option<UserStatus>) {
      self.policies.remove(plugin_id);
      self.stop_without_policy();
      if restored.is_some() {
         self.keep(plugin_id, None);
      }
   }

   /// Keeps the status from before a game on the disk, none when there is
   /// nothing left to bring back.
   fn keep(&self, plugin_id: &str, status: Option<UserStatus>) {
      let Some(paths) = &self.paths else {
         return;
      };
      let entry = status.map(|status| (BEFORE_GAME.to_owned(), status_to_code(status).to_string()));
      let name = file_of(plugin_id);
      if let Err(err) = store::enqueue_async_store_write(paths, &name, entry.into_iter().collect())
      {
         log::warn!("wasm_plugins: status from before the game is not on the disk: {err}");
      }
   }
}

/// No plugin has an id with a colon, so this is not the store of one.
fn file_of(plugin_id: &str) -> String {
   format!("{plugin_id}:{BEFORE_GAME}")
}

pub(in crate::wasm_bridge) fn kept(paths: &PhencordPaths, plugin_id: &str) -> Option<UserStatus> {
   let entries = store::load_store_file_from(paths, &file_of(plugin_id)).ok()?;
   status_of_code(entries.get(BEFORE_GAME)?.parse().ok()?)
}

const fn status_to_code(status: UserStatus) -> u8 {
   match status {
      UserStatus::Online => 0,
      UserStatus::Idle => 1,
      UserStatus::Dnd => 2,
      UserStatus::Invisible => 3,
   }
}

const fn status_of_code(code: u8) -> Option<UserStatus> {
   match code {
      0 => Some(UserStatus::Online),
      1 => Some(UserStatus::Idle),
      2 => Some(UserStatus::Dnd),
      3 => Some(UserStatus::Invisible),
      _ => None,
   }
}

pub(in crate::wasm_bridge) fn set_auto_dnd_paths(paths: &PhencordPaths) {
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   st.auto_dnd.paths = Some(paths.clone());
}

pub(in crate::wasm_bridge) fn set_auto_dnd_policy(
   plugin_id: &str,
   policy: Option<&AutoDndPolicy>,
) -> bool {
   let paths = {
      let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
      let is_new = policy.is_some() && !st.auto_dnd.policies.contains_key(plugin_id);
      st.auto_dnd.paths.clone().filter(|_| is_new)
   };
   let left_behind = paths.and_then(|paths| kept(&paths, plugin_id));
   let mut st = STORE.write().unwrap_or_else(PoisonError::into_inner);
   upsert_opt(&mut st.auto_dnd.policies, plugin_id, policy);
   st.auto_dnd.left_behind = left_behind.or(st.auto_dnd.left_behind);
   st.auto_dnd.stop_without_policy();
   st.sync_atomics()
}

pub(crate) fn auto_dnd_status_override(has_playing_game: bool, current_status: u8) -> Option<u8> {
   if !AUTO_DND_ACTIVE.load(Ordering::Acquire) || !has_playing_game {
      return None;
   }
   let st = STORE.read().unwrap_or_else(PoisonError::into_inner);
   let policy = st.auto_dnd.policies.values().find(|p| p.enabled)?;
   if policy.exclude_invisible && (current_status == 3 || current_status == 4) {
      return None;
   }
   if st.auto_dnd.game.as_ref().is_some_and(|game| game.is_picked) {
      return None;
   }
   Some(status_to_code(policy.target_status))
}

/// The status the account gets now, if a game began or ended.
///
/// `is_inactive` means that nobody has touched the computer for a while. Then
/// Discord says "idle" for somebody who is online.
pub(crate) fn auto_dnd_on_presence_game(
   has_playing_game: bool,
   raw_status_code: u8,
   is_inactive: bool,
) -> Option<UserStatus> {
   if !AUTO_DND_ACTIVE.load(Ordering::Acquire) {
      return None;
   }
   let status = status_of_code(raw_status_code)?;
   // Discord leaves out the games of somebody who is invisible, so nobody knows
   // whether one runs.
   let is_invisible = status == UserStatus::Invisible;
   let has_playing_game = has_playing_game && !is_invisible;
   let is = |other| {
      status == other || other == UserStatus::Online && status == UserStatus::Idle && is_inactive
   };
   // The status of every account comes by here, and nothing tells whose it is.
   let is_only_account = crate::plugins::signed_in_accounts().len() < 2;
   let mut guard = STORE.write().unwrap_or_else(PoisonError::into_inner);
   let V2PolicyStore {
      auto_dnd,
      restore_statuses,
      ..
   } = &mut *guard;
   let mut policies = auto_dnd.policies.iter();
   let (plugin_id, policy) = policies.find(|(_, policy)| policy.enabled)?;
   let (plugin_id, target) = (plugin_id.clone(), policy.target_status);
   if let Some(game) = &mut auto_dnd.game {
      let before = restore_statuses.get(&plugin_id).copied();
      let is_repeated = !game.is_settled && before.is_some_and(is);
      game.is_settled |= is(game.expected);
      let is_picked = !is(game.expected) && !is_repeated && (is_only_account || is_invisible);
      game.is_picked |= is_picked && is_only_account;
      let is_over = !has_playing_game && !is_invisible;
      if is_over {
         auto_dnd.game = None;
      }
      if !is_over && !is_picked {
         return None;
      }
      let before = restore_statuses.remove(&plugin_id)?;
      auto_dnd.keep(&plugin_id, None);
      return (!is_picked).then_some(before);
   }
   // An account that is invisible to Discord itself would never say that the
   // game is over. So it becomes invisible only in what others get to see.
   let stays = target == UserStatus::Invisible;
   auto_dnd.game = has_playing_game.then_some(Game {
      expected:   if stays { status } else { target },
      is_settled: stays || is(target),
      is_picked:  false,
   });
   let left_behind = auto_dnd.left_behind.take();
   if has_playing_game && is(target) {
      // The game may run since before Discord was started again.
      restore_statuses.extend(left_behind.map(|before| (plugin_id, before)));
      return None;
   }
   if left_behind.is_some() {
      auto_dnd.keep(&plugin_id, None);
   }
   if !has_playing_game {
      // By now somebody may have chosen another status elsewhere. Invisible is
      // always somebody's choice, the account never gets it from a game.
      return left_behind.filter(|_| !stays && is(target));
   }
   if stays {
      return None;
   }
   auto_dnd.keep(&plugin_id, Some(status));
   restore_statuses.insert(plugin_id, status);
   Some(target)
}
