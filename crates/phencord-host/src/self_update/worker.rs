//! Global Condvar-parked background updater thread (`phencord-updater`) wired
//! to config reloads, manual checks, dismissals, and OS wake hooks.
#![forbid(unsafe_code)]

use std::{
   sync::{
      Condvar,
      LazyLock,
      Mutex,
      PoisonError,
   },
   time::{
      Duration,
      Instant,
      SystemTime,
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   config::UpdateConfig,
};
use phencord_updater::{
   UpdateBannerState,
   UpdateChannel,
   current_banner,
   set_banner,
};

use super::{
   check::{
      DismissTarget,
      run_full_update_check,
   },
   clear_update_status,
   present_banner_prompt,
   scheduler::{
      AutoCheckOutcome,
      CheckDecision,
      NotificationKey,
      SchedulerAction,
      SchedulerDriver,
      UpdateScheduler,
      jitter_from_u64,
      notification_key_for_banner,
      run_scheduler_loop,
   },
};
use crate::native_input;

/// On platforms without an OS wake hook (Linux), cap each Condvar wait so
/// suspend/resume is still noticed without a spinning thread.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const OS_MAX_WAIT_SLICE: Option<Duration> = Some(Duration::from_secs(15 * 60));
#[cfg(any(target_os = "macos", target_os = "windows"))]
const OS_MAX_WAIT_SLICE: Option<Duration> = None;

struct GlobalUpdater {
   initialized:    bool,
   thread_started: bool,
   paths:          Option<PhencordPaths>,
   scheduler:      UpdateScheduler,
}

static MONO_ORIGIN: LazyLock<Instant> = LazyLock::new(Instant::now);
static GLOBAL_UPDATER: LazyLock<Mutex<GlobalUpdater>> = LazyLock::new(|| {
   Mutex::new(GlobalUpdater {
      initialized:    false,
      thread_started: false,
      paths:          None,
      scheduler:      UpdateScheduler::new(
         None,
         UpdateChannel::Beta,
         String::new(),
         Duration::ZERO,
         OS_MAX_WAIT_SLICE,
      ),
   })
});
static GLOBAL_CV: LazyLock<Condvar> = LazyLock::new(Condvar::new);

fn now_mono() -> Duration {
   MONO_ORIGIN.elapsed()
}

fn random_jitter() -> Duration {
   let mut buf = [0u8; 8];
   if getrandom::getrandom(&mut buf).is_ok() {
      jitter_from_u64(u64::from_le_bytes(buf))
   } else {
      Duration::ZERO
   }
}

struct ProdDriver;

impl SchedulerDriver for ProdDriver {
   fn next_or_wait(&mut self) -> Option<u64> {
      let mut g = GLOBAL_UPDATER
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      loop {
         let action = g.scheduler.next_action(SystemTime::now(), now_mono());
         match action {
            SchedulerAction::RunCheck => return Some(g.scheduler.config_gen()),
            SchedulerAction::Park => {
               g = GLOBAL_CV.wait(g).unwrap_or_else(PoisonError::into_inner);
            },
            SchedulerAction::Wait(dur) => {
               let (guard, _) = GLOBAL_CV
                  .wait_timeout(g, dur)
                  .unwrap_or_else(PoisonError::into_inner);
               g = guard;
            },
         }
      }
   }

   fn run_check(&mut self) -> Option<AutoCheckOutcome> {
      let paths = GLOBAL_UPDATER
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .paths
         .clone()?;
      let cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default();
      if !cfg.updates.auto_check {
         return None;
      }
      let channel = UpdateChannel::parse(&cfg.updates.channel);
      let banner = run_full_update_check(&paths, &cfg.updates);
      Some(AutoCheckOutcome {
         channel,
         github_repo: cfg.updates.github_repo,
         banner,
         notify_on_update: cfg.updates.notify_on_update,
      })
   }

   fn finish_check(&mut self, started_gen: u64, outcome: Option<AutoCheckOutcome>) {
      let Some(outcome) = outcome else {
         let mut g = GLOBAL_UPDATER
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
         g.scheduler.mark_auto_check_disabled(started_gen);
         return;
      };

      let (decision, paths) = {
         let mut g = GLOBAL_UPDATER
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
         let decision = g.scheduler.complete_auto_check(
            started_gen,
            SystemTime::now(),
            now_mono(),
            random_jitter(),
            &outcome,
         );
         (decision, g.paths.clone())
      };

      let CheckDecision::Apply {
         publish_banner,
         show_prompt,
      } = decision
      else {
         return;
      };

      if publish_banner {
         clear_update_status();
         set_banner(outcome.banner.clone());
         native_input::schedule_ui_refresh();
      }
      if show_prompt {
         if let Some(paths) = paths {
            present_banner_prompt(paths, &outcome.banner, outcome.channel, false);
         }
      }
   }
}

fn ensure_thread_started(g: &mut GlobalUpdater) {
   if g.thread_started {
      return;
   }
   let spawn_res = std::thread::Builder::new()
      .name("phencord-updater".to_owned())
      .spawn(|| {
         let mut driver = ProdDriver;
         run_scheduler_loop(&mut driver);
      });
   if spawn_res.is_ok() {
      g.thread_started = true;
   } else {
      log::warn!("updater: failed to spawn background updater thread");
   }
}

/// Initializes the background updater after bootstrap and starts the
/// `"phencord-updater"` thread when `auto_check` is enabled.
pub(crate) fn start_background_updater(paths: PhencordPaths, fallback_cfg: UpdateConfig) {
   let upd_cfg = PhencordConfig::load_or_default(&paths.config_file)
      .map(|c| c.updates)
      .unwrap_or(fallback_cfg);
   let channel = UpdateChannel::parse(&upd_cfg.channel);
   let every = upd_cfg.check_every();
   let mut g = GLOBAL_UPDATER
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   if g.initialized {
      return;
   }
   g.initialized = true;
   g.paths = Some(paths);
   g.scheduler
      .initialize(every, channel, upd_cfg.github_repo, now_mono());
   if current_banner().last_checked_unix.is_some() {
      g.scheduler.set_initial_banner_channel(channel);
   }
   if every.is_some() {
      ensure_thread_started(&mut g);
   }
}

/// Propagates `config.json` update setting changes to the background scheduler.
pub(crate) fn on_update_config_changed(paths: &PhencordPaths, upd_cfg: &UpdateConfig) {
   let mut g = GLOBAL_UPDATER
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   if !g.initialized {
      return;
   }
   g.paths = Some(paths.clone());
   let wake = g.scheduler.on_config_changed(
      upd_cfg.check_every(),
      UpdateChannel::parse(&upd_cfg.channel),
      upd_cfg.github_repo.clone(),
   );
   if upd_cfg.auto_check {
      ensure_thread_started(&mut g);
   }
   if wake {
      GLOBAL_CV.notify_one();
   }
}

/// Marks a channel switch initiated from the Settings UI so the ensuing config
/// reload does not trigger a second check alongside `spawn_update_check`.
pub(crate) fn note_ui_channel_switch(channel: UpdateChannel) {
   let mut g = GLOBAL_UPDATER
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   if !g.initialized {
      return;
   }
   g.scheduler.sync_channel_for_manual_check(channel);
}

/// Records completion of an explicit manual update check (Settings button or
/// toast recheck) so the timer resets and any displayed version is
/// tracked for this run.
pub(crate) fn on_manual_check_finished(
   channel: UpdateChannel,
   banner: &UpdateBannerState,
   prompt_shown: bool,
) {
   let shown_key = prompt_shown
      .then(|| notification_key_for_banner(banner, channel, true))
      .flatten();
   let mut g = GLOBAL_UPDATER
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   g.scheduler.on_manual_check_finished(
      SystemTime::now(),
      now_mono(),
      random_jitter(),
      channel,
      shown_key,
   );
   GLOBAL_CV.notify_one();
}

/// Marks a user-dismissed toast target (`×` or `Later`) so background checks
/// never bring it back during the current run.
pub(super) fn record_session_dismissal(target: &DismissTarget) {
   let Some(key) = NotificationKey::from_dismiss_target(target) else {
      return;
   };
   let mut g = GLOBAL_UPDATER
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   g.scheduler.record_dismissal(key);
}

/// Called by `native_input` when the computer wakes up
/// (`NSWorkspaceDidWakeNotification` on macOS, `WM_POWERBROADCAST` on Windows).
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) fn on_system_wake() {
   let mut g = GLOBAL_UPDATER
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   if !g.initialized || !g.thread_started {
      return;
   }
   if g.scheduler.on_system_wake(SystemTime::now(), now_mono()) {
      GLOBAL_CV.notify_one();
   }
}
