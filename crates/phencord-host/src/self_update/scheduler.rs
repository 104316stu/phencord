//! Pure periodic update scheduler state machine: checks at startup, then as
//! often as the user wants while Discord stays open, each time a little later
//! than the last so that not everybody asks at once, after system wake when a
//! check is overdue, and immediately when auto-checks are enabled or the
//! release channel changes.
#![forbid(unsafe_code)]

use std::{
   collections::HashSet,
   time::{
      Duration,
      SystemTime,
   },
};

use phencord_updater::{
   PhoenixCompatStatus,
   UpdateBannerState,
   UpdateChannel,
   UpdateKind,
};

use super::{
   check::{
      DismissTarget,
      should_prompt_at_startup,
   },
   prompt::build_prompt_draft,
};

/// Upper bound of random jitter added to each periodic interval. Intervals
/// under three hours get less, a twelfth of themselves at most.
pub(super) const MAX_JITTER: Duration = Duration::from_secs(15 * 60);
/// Initial delay after boot before the first automatic update check.
pub(super) const STARTUP_DELAY: Duration = Duration::from_secs(2);
/// Brief settle delay after system wake before running an overdue check so
/// Wi-Fi / DHCP / DNS have a moment to reconnect.
#[cfg_attr(
   not(any(target_os = "macos", target_os = "windows", test)),
   allow(dead_code)
)]
pub(super) const WAKE_GRACE_DELAY: Duration = Duration::from_secs(5);

/// Per-run deduplication key for automatic update notifications.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum NotificationKey {
   PhencordVersion(String),
   PhoenixSha(String),
   PhoenixUpstreamVersion(String),
   Fallback(u8, u8),
}

fn fallback_key(kind: UpdateKind, status: PhoenixCompatStatus) -> NotificationKey {
   let k = match kind {
      UpdateKind::UpToDate => 0,
      UpdateKind::NewRelease => 1,
      UpdateKind::PhoenixUpdated => 2,
   };
   let s = match status {
      PhoenixCompatStatus::UpToDate => 0,
      PhoenixCompatStatus::UpdatedAllGood => 1,
      PhoenixCompatStatus::UpstreamSupported => 2,
      PhoenixCompatStatus::UpstreamPatchReady => 3,
      PhoenixCompatStatus::UpstreamWaitForPatch => 4,
      PhoenixCompatStatus::DegradedPatchReady => 5,
      PhoenixCompatStatus::DegradedWaitingForPatch => 6,
   };
   NotificationKey::Fallback(k, s)
}

impl NotificationKey {
   pub(super) fn from_dismiss_target(target: &DismissTarget) -> Option<Self> {
      match target {
         DismissTarget::PhencordVersion(v) => {
            let norm = normalize_version_key(v);
            (!norm.is_empty()).then_some(Self::PhencordVersion(norm))
         },
         DismissTarget::PhoenixSha(s) => {
            let norm = s.trim().to_ascii_lowercase();
            (!norm.is_empty()).then_some(Self::PhoenixSha(norm))
         },
         DismissTarget::PhoenixUpstreamVersion(v) => {
            let norm = v.trim().to_owned();
            (!norm.is_empty()).then_some(Self::PhoenixUpstreamVersion(norm))
         },
         DismissTarget::None => None,
      }
   }
}

fn normalize_version_key(v: &str) -> String {
   v.trim().trim_start_matches(['v', 'V']).to_owned()
}

pub(super) fn notification_key_for_banner(
   banner: &UpdateBannerState,
   channel: UpdateChannel,
   force_show: bool,
) -> Option<NotificationKey> {
   let draft = build_prompt_draft(banner, channel, force_show)?;
   Some(
      NotificationKey::from_dismiss_target(&draft.dismiss_target)
         .unwrap_or_else(|| fallback_key(banner.kind, banner.phoenix.status)),
   )
}

/// Maps a 64-bit random value into `0..=MAX_JITTER` with millisecond
/// resolution.
pub(super) fn jitter_from_u64(raw: u64) -> Duration {
   let max_ms = MAX_JITTER.as_millis() as u64;
   Duration::from_millis(raw % (max_ms + 1))
}

/// The part of `jitter` that suits checks `every` so often.
fn jitter_for(every: Duration, jitter: Duration) -> Duration {
   let most = (every / 12).min(MAX_JITTER);
   jitter * most.as_secs() as u32 / MAX_JITTER.as_secs() as u32
}

/// Elapsed time since the previous check using both wall clock (captures
/// suspend/sleep time when monotonic clocks pause) and monotonic clock
/// (resilient to backward NTP/wall-clock jumps).
pub(super) fn elapsed_since(
   last_wall: SystemTime,
   now_wall: SystemTime,
   last_mono: Duration,
   now_mono: Duration,
) -> Duration {
   let wall_elapsed = now_wall.duration_since(last_wall).unwrap_or(Duration::ZERO);
   let mono_elapsed = now_mono.saturating_sub(last_mono);
   wall_elapsed.max(mono_elapsed)
}

/// Decides whether an automatic background check result should replace the
/// live `UpdateBannerState`.
///
/// Offline failures on the same channel do not overwrite the previous banner
/// (nor fabricate an "Up to Date!" state before any check succeeded); a
/// channel switch still clears a stale banner from the previous channel.
pub(super) fn should_publish_auto_banner(
   prev_channel: Option<UpdateChannel>,
   next_channel: UpdateChannel,
   next_banner: &UpdateBannerState,
) -> bool {
   let failed_without_info = next_banner.last_error.is_some()
      && next_banner.latest_version.is_none()
      && !next_banner.phoenix.status.should_notify();
   if !failed_without_info {
      return true;
   }
   prev_channel.is_some_and(|ch| ch != next_channel)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SchedulerAction {
   Park,
   Wait(Duration),
   RunCheck,
}

#[derive(Clone, Debug)]
pub(super) struct AutoCheckOutcome {
   pub(super) channel:          UpdateChannel,
   pub(super) github_repo:      String,
   pub(super) banner:           UpdateBannerState,
   pub(super) notify_on_update: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CheckDecision {
   Discard,
   Apply {
      publish_banner: bool,
      show_prompt:    bool,
   },
}

/// Pure, clock-injected scheduler state machine shared by production and
/// fake-time unit tests.
pub(super) struct UpdateScheduler {
   /// Time between two automatic checks, `None` when they are switched off.
   every:               Option<Duration>,
   channel:             UpdateChannel,
   github_repo:         String,
   config_gen:          u64,
   started_at:          Duration,
   last_check:          Option<(SystemTime, Duration)>,
   cycle_jitter:        Duration,
   check_now:           bool,
   wake_due_at:         Option<Duration>,
   max_wait_slice:      Option<Duration>,
   last_banner_channel: Option<UpdateChannel>,
   notified_keys:       HashSet<NotificationKey>,
}

impl UpdateScheduler {
   pub(super) fn new(
      every: Option<Duration>,
      channel: UpdateChannel,
      github_repo: String,
      started_at: Duration,
      max_wait_slice: Option<Duration>,
   ) -> Self {
      Self {
         every,
         channel,
         github_repo,
         config_gen: 1,
         started_at,
         last_check: None,
         cycle_jitter: Duration::ZERO,
         check_now: false,
         wake_due_at: None,
         max_wait_slice,
         last_banner_channel: None,
         notified_keys: HashSet::new(),
      }
   }

   fn clamp_wait(&self, wait: Duration) -> Duration {
      match self.max_wait_slice {
         Some(cap) => wait.min(cap),
         None => wait,
      }
   }

   pub(super) fn config_gen(&self) -> u64 {
      self.config_gen
   }

   pub(super) fn set_initial_banner_channel(&mut self, channel: UpdateChannel) {
      self.last_banner_channel = Some(channel);
   }

   /// Configures the scheduler at startup while preserving any `last_check` or
   /// session dismissals recorded before bootstrap completed.
   pub(super) fn initialize(
      &mut self,
      every: Option<Duration>,
      channel: UpdateChannel,
      github_repo: String,
      started_at: Duration,
   ) {
      self.every = every;
      self.channel = channel;
      self.github_repo = github_repo;
      self.started_at = started_at;
      self.check_now = false;
      self.wake_due_at = None;
      self.config_gen = self.config_gen.wrapping_add(1);
   }

   /// A check that started with `started_gen` found the automatic ones switched
   /// off. Whoever switched them on again meanwhile keeps them.
   pub(super) fn mark_auto_check_disabled(&mut self, started_gen: u64) {
      if started_gen != self.config_gen {
         return;
      }
      self.every = None;
      self.check_now = false;
      self.wake_due_at = None;
   }

   pub(super) fn next_action(&self, now_wall: SystemTime, now_mono: Duration) -> SchedulerAction {
      let Some(every) = self.every else {
         return SchedulerAction::Park;
      };
      if self.check_now {
         return SchedulerAction::RunCheck;
      }
      if let Some(due) = self.wake_due_at {
         return if now_mono >= due {
            SchedulerAction::RunCheck
         } else {
            SchedulerAction::Wait(self.clamp_wait(due.saturating_sub(now_mono)))
         };
      }
      if let Some((last_wall, last_mono)) = self.last_check {
         let elapsed = elapsed_since(last_wall, now_wall, last_mono, now_mono);
         let target = every.saturating_add(jitter_for(every, self.cycle_jitter));
         return if elapsed >= target {
            SchedulerAction::RunCheck
         } else {
            SchedulerAction::Wait(self.clamp_wait(target.saturating_sub(elapsed)))
         };
      }
      let since_start = now_mono.saturating_sub(self.started_at);
      if since_start >= STARTUP_DELAY {
         SchedulerAction::RunCheck
      } else {
         SchedulerAction::Wait(self.clamp_wait(STARTUP_DELAY.saturating_sub(since_start)))
      }
   }

   /// Updates tracked settings. Returns `true` when the sleeping updater thread
   /// must be woken up (either to check immediately or to park).
   pub(super) fn on_config_changed(
      &mut self,
      every: Option<Duration>,
      channel: UpdateChannel,
      github_repo: String,
   ) -> bool {
      let was = self.every;
      let channel_changed = self.channel != channel;
      let repo_changed = self.github_repo != github_repo;
      let any_changed = was != every || channel_changed || repo_changed;

      self.every = every;
      self.channel = channel;
      self.github_repo = github_repo;
      if any_changed {
         self.config_gen = self.config_gen.wrapping_add(1);
      }

      if every.is_none() {
         let wake = was.is_some() || self.check_now || self.wake_due_at.is_some();
         self.check_now = false;
         self.wake_due_at = None;
         return wake;
      }

      if was.is_none() || channel_changed || repo_changed {
         self.check_now = true;
         self.wake_due_at = None;
         return true;
      }
      // Another interval counts from the last check as well.
      if was != every {
         self.wake_due_at = None;
         return true;
      }
      false
   }

   /// Records a channel change that is already being checked by the UI's
   /// immediate manual check so `on_config_changed` does not fire a duplicate
   /// request.
   pub(super) fn sync_channel_for_manual_check(&mut self, channel: UpdateChannel) {
      if self.channel != channel {
         self.channel = channel;
         self.config_gen = self.config_gen.wrapping_add(1);
         self.check_now = false;
         self.wake_due_at = None;
      }
   }

   /// Handles an OS wake-from-sleep signal. Returns `true` when the waiting
   /// thread should wake to either schedule an overdue check or recompute a
   /// shorter remaining sleep.
   #[cfg(any(target_os = "macos", target_os = "windows", test))]
   pub(super) fn on_system_wake(&mut self, now_wall: SystemTime, now_mono: Duration) -> bool {
      let Some(every) = self.every else {
         return false;
      };
      if let Some((last_wall, last_mono)) = self.last_check {
         let elapsed = elapsed_since(last_wall, now_wall, last_mono, now_mono);
         if elapsed >= every && self.wake_due_at.is_none() {
            self.wake_due_at = Some(now_mono.saturating_add(WAKE_GRACE_DELAY));
         }
      }
      true
   }

   /// Records the completion of an automatic check and returns whether to
   /// publish the banner and/or show an automatic toast.
   pub(super) fn complete_auto_check(
      &mut self,
      started_gen: u64,
      now_wall: SystemTime,
      now_mono: Duration,
      next_jitter: Duration,
      outcome: &AutoCheckOutcome,
   ) -> CheckDecision {
      if started_gen != self.config_gen
         && (self.every.is_none()
            || self.channel != outcome.channel
            || self.github_repo != outcome.github_repo)
      {
         return CheckDecision::Discard;
      }

      self.last_check = Some((now_wall, now_mono));
      self.cycle_jitter = next_jitter.min(MAX_JITTER);
      self.check_now = false;
      self.wake_due_at = None;

      let publish_banner =
         should_publish_auto_banner(self.last_banner_channel, outcome.channel, &outcome.banner);
      if publish_banner {
         self.last_banner_channel = Some(outcome.channel);
      }

      let show_prompt =
         if publish_banner && should_prompt_at_startup(&outcome.banner, outcome.notify_on_update) {
            notification_key_for_banner(&outcome.banner, outcome.channel, false)
               .is_some_and(|key| self.notified_keys.insert(key))
         } else {
            false
         };

      CheckDecision::Apply {
         publish_banner,
         show_prompt,
      }
   }

   /// Records a completed manual check so the timer restarts from now
   /// and any shown version will not be re-notified automatically in this run.
   pub(super) fn on_manual_check_finished(
      &mut self,
      now_wall: SystemTime,
      now_mono: Duration,
      next_jitter: Duration,
      channel: UpdateChannel,
      shown_key: Option<NotificationKey>,
   ) {
      self.last_check = Some((now_wall, now_mono));
      self.cycle_jitter = next_jitter.min(MAX_JITTER);
      self.last_banner_channel = Some(channel);
      self.wake_due_at = None;
      if self.channel == channel {
         self.check_now = false;
      }
      if let Some(key) = shown_key {
         self.notified_keys.insert(key);
      }
   }

   pub(super) fn record_dismissal(&mut self, key: NotificationKey) {
      self.notified_keys.insert(key);
   }
}

/// Execution seam allowing tests to drive the exact scheduler loop with fake
/// time and zero real sleeps.
pub(super) trait SchedulerDriver {
   /// Returns the next action (and current `config_gen` when `RunCheck`), or
   /// blocks/advances until woken. Returns `None` to stop the loop.
   fn next_or_wait(&mut self) -> Option<u64>;
   /// Executes the check outside the scheduler lock. Returns `None` if
   /// `auto_check` was disabled on disk before the request ran.
   fn run_check(&mut self) -> Option<AutoCheckOutcome>;
   /// Commits the check outcome back into the scheduler and applies banner/UI
   /// refresh/prompt side effects.
   fn finish_check(&mut self, started_gen: u64, outcome: Option<AutoCheckOutcome>);
}

pub(super) fn run_scheduler_loop<D: SchedulerDriver>(driver: &mut D) {
   while let Some(started_gen) = driver.next_or_wait() {
      let outcome = driver.run_check();
      driver.finish_check(started_gen, outcome);
   }
}

#[cfg(test)]
#[path = "scheduler_tests.rs"]
mod tests;
