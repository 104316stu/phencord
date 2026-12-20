//! Lock-free cached active/visible channel and guild IDs backed by Discord's
//! UI-thread `visible_channel` query and `select_channel` sightings.
//!
//! Readers (such as WASM callbacks running off the UI thread or inside hooks)
//! perform a single `Acquire` atomic load and never dereference GPUI pointers.
//! Background UI-thread refreshes stay completely disabled unless a plugin
//! actively tracks the visible channel or queries it directly.

#![forbid(unsafe_code)]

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

/// Minimum interval between opportunistic UI-thread `visible_channel`
/// refreshes while tracking is active.
const REFRESH_INTERVAL_MS: u64 = 500;

static MONO_EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);
static ACTIVE_CHANNEL_ID: AtomicU64 = AtomicU64::new(0);
static ACTIVE_GUILD_ID: AtomicU64 = AtomicU64::new(0);
static TRACKING_ENABLED: AtomicBool = AtomicBool::new(false);
static REFRESH_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static LAST_REFRESH_MS: AtomicU64 = AtomicU64::new(0);

/// RAII guard guaranteeing `REFRESH_IN_FLIGHT` clears even if a queued refresh
/// job is dropped or panics.
pub(super) struct RefreshGuard;

impl Drop for RefreshGuard {
   fn drop(&mut self) {
      REFRESH_IN_FLIGHT.store(false, Ordering::Release);
   }
}

fn mono_now_ms() -> u64 {
   // Bias past `REFRESH_INTERVAL_MS` so `0` unambiguously means "never
   // refreshed / stale".
   (MONO_EPOCH.elapsed().as_millis() as u64).saturating_add(REFRESH_INTERVAL_MS + 1)
}

/// Returns the last observed active/visible Discord channel ID (`None` when
/// unknown or no chat pane is visible).
#[inline]
pub(crate) fn active_channel_id() -> Option<u64> {
   let raw = ACTIVE_CHANNEL_ID.load(Ordering::Acquire);
   (raw != 0).then_some(raw)
}

/// Returns the guild ID belonging to [`active_channel_id`] when confirmed by
/// Discord's channel store (`None` for DMs or when unconfirmed).
#[inline]
pub(crate) fn active_guild_id() -> Option<u64> {
   let raw = ACTIVE_GUILD_ID.load(Ordering::Acquire);
   (raw != 0).then_some(raw)
}

/// Records a resolved visible channel and optional guild-store lookup result.
///
/// `guild_update` is:
/// - `Some(Some(gid))` when the store confirmed a guild channel,
/// - `Some(None)` when the store confirmed a DM or missing channel,
/// - `None` when the store was unavailable (clears any previous guild ID only
///   if the channel ID changed so stale guild IDs never pair with a new
///   channel).
pub(super) fn record_active_location(channel_id: Option<u64>, guild_update: Option<Option<u64>>) {
   let Some(ch) = channel_id.filter(|&id| id != 0) else {
      ACTIVE_GUILD_ID.store(0, Ordering::Release);
      ACTIVE_CHANNEL_ID.store(0, Ordering::Release);
      return;
   };
   let prev_ch = ACTIVE_CHANNEL_ID.load(Ordering::Acquire);
   match guild_update {
      Some(opt_gid) => ACTIVE_GUILD_ID.store(opt_gid.unwrap_or(0), Ordering::Release),
      None if prev_ch != ch => ACTIVE_GUILD_ID.store(0, Ordering::Release),
      None => {},
   }
   ACTIVE_CHANNEL_ID.store(ch, Ordering::Release);
}

/// Records a `select_channel` transition and marks the cache stale so the next
/// frame tick confirms the visible `ChatPane` and its owning guild ID.
pub(crate) fn record_selected_channel(channel_id: u64) {
   if channel_id == 0 {
      return;
   }
   record_active_location(Some(channel_id), None);
   mark_active_channel_stale();
}

/// Marks the cached visible channel stale so the next UI frame tick refreshes
/// it without waiting for `REFRESH_INTERVAL_MS`.
#[inline]
pub(crate) fn mark_active_channel_stale() {
   LAST_REFRESH_MS.store(0, Ordering::Release);
}

/// Enables or disables opportunistic UI-thread visible-channel refreshes.
///
/// Only marks the cache stale on a `false -> true` transition so repeated
/// `publish_atomics()` calls after WASM dispatches preserve the 500 ms
/// refresh throttle.
#[inline]
pub(crate) fn set_active_channel_tracking(enabled: bool) {
   let was_enabled = TRACKING_ENABLED.swap(enabled, Ordering::AcqRel);
   if enabled && !was_enabled {
      mark_active_channel_stale();
   } else if !enabled && was_enabled {
      // Drop cached IDs when tracking turns off so re-enabling later never
      // serves a stale channel/guild before the async refresh finishes.
      record_active_location(None, None);
   }
}

fn trigger_refresh_if_stale(require_tracking: bool) {
   if require_tracking && !TRACKING_ENABLED.load(Ordering::Acquire) {
      return;
   }
   let now = mono_now_ms();
   let last = LAST_REFRESH_MS.load(Ordering::Acquire);
   if last != 0 && now.saturating_sub(last) < REFRESH_INTERVAL_MS {
      return;
   }
   if REFRESH_IN_FLIGHT.load(Ordering::Acquire) {
      return;
   }
   if !super::composer::has_visible_channel_addrs() {
      // Back off for `REFRESH_INTERVAL_MS` so hot frame ticks never hammer
      // `ADDRS.read()` when scanner addresses are missing.
      LAST_REFRESH_MS.store(now, Ordering::Release);
      return;
   }
   if REFRESH_IN_FLIGHT
      .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
      .is_err()
   {
      return;
   }
   LAST_REFRESH_MS.store(now, Ordering::Release);
   // `refresh_active_channel` moves `RefreshGuard` into the UI-thread job; if
   // queueing fails the guard drops immediately and clears `REFRESH_IN_FLIGHT`.
   let _ = super::composer::refresh_active_channel(RefreshGuard);
}

/// Called from `jobs::on_frame_tick()`; costs a single `Acquire` load when no
/// active plugin tracks the visible channel.
pub(super) fn maybe_refresh_on_frame() {
   trigger_refresh_if_stale(true);
}

/// Requests an asynchronous, throttled visible-channel refresh when called by a
/// plugin reading `active_channel_id()` / `active_guild_id()`.
pub(crate) fn request_active_channel_refresh_if_stale() {
   trigger_refresh_if_stale(false);
}

#[cfg(test)]
pub(crate) fn record_active_location_for_tests(
   channel_id: Option<u64>,
   guild_update: Option<Option<u64>>,
) {
   record_active_location(channel_id, guild_update);
}

#[cfg(test)]
pub(crate) fn reset_for_tests() {
   ACTIVE_CHANNEL_ID.store(0, Ordering::Release);
   ACTIVE_GUILD_ID.store(0, Ordering::Release);
   TRACKING_ENABLED.store(false, Ordering::Release);
   REFRESH_IN_FLIGHT.store(false, Ordering::Release);
   LAST_REFRESH_MS.store(0, Ordering::Release);
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn active_location_updates_preserves_and_clears_guild_safely() {
      let _lock = crate::actions::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      reset_for_tests();
      assert_eq!(active_channel_id(), None);
      assert_eq!(active_guild_id(), None);

      // Guild channel sets both IDs.
      record_active_location(Some(101), Some(Some(202)));
      assert_eq!(active_channel_id(), Some(101));
      assert_eq!(active_guild_id(), Some(202));

      // Same channel without store update keeps its confirmed guild ID.
      record_active_location(Some(101), None);
      assert_eq!(active_channel_id(), Some(101));
      assert_eq!(active_guild_id(), Some(202));

      // Switching channels without store update clears the stale guild ID.
      record_selected_channel(303);
      assert_eq!(active_channel_id(), Some(303));
      assert_eq!(active_guild_id(), None);
      assert_eq!(LAST_REFRESH_MS.load(Ordering::Acquire), 0);

      // DM (`Some(None)`) clears any prior guild ID.
      record_active_location(Some(303), Some(Some(404)));
      assert_eq!(active_guild_id(), Some(404));
      record_active_location(Some(303), Some(None));
      assert_eq!(active_channel_id(), Some(303));
      assert_eq!(active_guild_id(), None);

      // Clearing or zero clears both IDs.
      record_active_location(Some(505), Some(Some(606)));
      record_active_location(Some(0), None);
      assert_eq!(active_channel_id(), None);
      assert_eq!(active_guild_id(), None);

      record_active_location(Some(505), Some(Some(606)));
      record_active_location(None, None);
      assert_eq!(active_channel_id(), None);
      assert_eq!(active_guild_id(), None);

      reset_for_tests();
   }

   #[test]
   fn repeated_enable_preserves_refresh_throttle_and_false_to_true_marks_stale() {
      let _lock = crate::actions::tests::ACTIONS_TEST_LOCK
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner);
      reset_for_tests();

      // Transition `false -> true` marks stale so the first refresh runs.
      LAST_REFRESH_MS.store(mono_now_ms(), Ordering::Release);
      set_active_channel_tracking(true);
      assert_eq!(LAST_REFRESH_MS.load(Ordering::Acquire), 0);

      // Once stamped, repeated `set_active_channel_tracking(true)` calls from
      // `publish_atomics` must NOT reset `LAST_REFRESH_MS`.
      let stamped = mono_now_ms();
      LAST_REFRESH_MS.store(stamped, Ordering::Release);
      set_active_channel_tracking(true);
      set_active_channel_tracking(true);
      assert_eq!(LAST_REFRESH_MS.load(Ordering::Acquire), stamped);

      // Disabling clears cached location so a later re-enable never serves
      // stale IDs, and re-enabling transitions `false -> true` and marks stale.
      record_active_location(Some(707), Some(Some(808)));
      assert_eq!(active_channel_id(), Some(707));
      assert_eq!(active_guild_id(), Some(808));
      set_active_channel_tracking(false);
      assert_eq!(LAST_REFRESH_MS.load(Ordering::Acquire), stamped);
      assert_eq!(active_channel_id(), None);
      assert_eq!(active_guild_id(), None);
      set_active_channel_tracking(true);
      assert_eq!(LAST_REFRESH_MS.load(Ordering::Acquire), 0);

      // Missing scanner addrs still stamps `LAST_REFRESH_MS` to avoid
      // per-frame lock contention on `ADDRS.read()`.
      maybe_refresh_on_frame();
      assert_ne!(LAST_REFRESH_MS.load(Ordering::Acquire), 0);

      reset_for_tests();
   }
}
