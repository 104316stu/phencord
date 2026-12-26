//! Fake-clock unit tests for the periodic background update scheduler (zero
//! real sleeps).

use std::{
   collections::VecDeque,
   time::{
      Duration,
      SystemTime,
      UNIX_EPOCH,
   },
};

use phencord_updater::{
   PhoenixCompatInput,
   PhoenixCompatStatus,
   ReleaseInfo,
   UpdateBannerState,
   UpdateChannel,
   UpdateKind,
   compute_banner_for_channel,
   evaluate_phoenix_compat,
};

use super::*;
use crate::self_update::check::single_line_error;

const HOUR: Duration = Duration::from_secs(3600);
const MIN: Duration = Duration::from_secs(60);
const SEC: Duration = Duration::from_secs(1);

fn t0() -> SystemTime {
   UNIX_EPOCH + Duration::from_secs(1_760_000_000)
}

fn mk_release(version: &str, channel: UpdateChannel) -> ReleaseInfo {
   ReleaseInfo {
      tag_name: format!("v{version}"),
      version: version.to_owned(),
      channel,
      prerelease: channel == UpdateChannel::Nightly,
      commit: (channel == UpdateChannel::Nightly).then(|| format!("commit-{version}")),
      html_url: format!("https://github.com/aerosstube/phencord/releases/tag/v{version}"),
      published_at: None,
      body: String::new(),
      platform_asset_name: None,
      platform_asset_url: None,
      archive_asset_name: None,
      archive_asset_url: None,
      checksums_url: None,
      supported_phoenix_version: None,
   }
}

fn mk_release_banner(version: &str, channel: UpdateChannel) -> UpdateBannerState {
   let rel = mk_release(version, channel);
   compute_banner_for_channel(
      "0.3.8",
      "1111111",
      "beta",
      channel,
      Some(&rel),
      Vec::new(),
      None,
      None,
   )
}

fn mk_uptodate_banner(channel: UpdateChannel) -> UpdateBannerState {
   let rel = mk_release("0.3.8", channel);
   compute_banner_for_channel(
      "0.3.8",
      "1111111",
      channel.as_str(),
      channel,
      Some(&rel),
      Vec::new(),
      None,
      None,
   )
}

fn mk_offline_banner(channel: UpdateChannel) -> UpdateBannerState {
   compute_banner_for_channel(
      "0.3.8",
      "1111111",
      channel.as_str(),
      channel,
      None,
      Vec::new(),
      None,
      Some("network unreachable".to_owned()),
   )
}

#[derive(Clone, Debug)]
enum ScriptEvent {
   Config {
      auto_check:  bool,
      channel:     UpdateChannel,
      github_repo: String,
   },
   Wake {
      sleep_wall: Duration,
   },
   Dismiss(DismissTarget),
   ManualCheck {
      channel:      UpdateChannel,
      banner:       Box<UpdateBannerState>,
      prompt_shown: bool,
   },
}

type CheckResponseFn = Box<dyn FnMut(&mut FakeDriver) -> Option<AutoCheckOutcome>>;

struct ScheduledEvent {
   at_mono: Duration,
   event:   ScriptEvent,
}

struct RecordedCheck {
   at_mono: Duration,
   at_wall: SystemTime,
   channel: UpdateChannel,
}

struct FakeDriver {
   scheduler:          UpdateScheduler,
   wall:               SystemTime,
   mono:               Duration,
   stop_mono:          Duration,
   jitters:            VecDeque<Duration>,
   responses:          VecDeque<CheckResponseFn>,
   events:             VecDeque<ScheduledEvent>,
   waits:              Vec<Duration>,
   parks:              usize,
   checks:             Vec<RecordedCheck>,
   published_banners:  Vec<UpdateBannerState>,
   ui_refresh_count:   usize,
   prompts_shown:      Vec<(UpdateChannel, Option<String>, PhoenixCompatStatus)>,
   live_banner:        UpdateBannerState,
   channel_for_checks: UpdateChannel,
   repo_for_checks:    String,
   notify_for_checks:  bool,
}

impl FakeDriver {
   fn new(auto_check: bool, channel: UpdateChannel, max_wait_slice: Option<Duration>) -> Self {
      let repo = "aerosstube/phencord".to_owned();
      Self {
         scheduler:          UpdateScheduler::new(
            auto_check.then_some(6 * HOUR),
            channel,
            repo.clone(),
            Duration::ZERO,
            max_wait_slice,
         ),
         wall:               t0(),
         mono:               Duration::ZERO,
         stop_mono:          Duration::from_secs(48 * 3600),
         jitters:            VecDeque::new(),
         responses:          VecDeque::new(),
         events:             VecDeque::new(),
         waits:              Vec::new(),
         parks:              0,
         checks:             Vec::new(),
         published_banners:  Vec::new(),
         ui_refresh_count:   0,
         prompts_shown:      Vec::new(),
         live_banner:        UpdateBannerState::default(),
         channel_for_checks: channel,
         repo_for_checks:    repo,
         notify_for_checks:  true,
      }
   }

   fn push_response(&mut self, banner: UpdateBannerState) {
      self.responses.push_back(Box::new(move |d| {
         Some(AutoCheckOutcome {
            channel:          d.channel_for_checks,
            github_repo:      d.repo_for_checks.clone(),
            banner:           banner.clone(),
            notify_on_update: d.notify_for_checks,
         })
      }));
   }

   fn push_response_fn(&mut self, f: impl FnMut(&mut Self) -> Option<AutoCheckOutcome> + 'static) {
      self.responses.push_back(Box::new(f));
   }

   fn push_event(&mut self, at_mono: Duration, event: ScriptEvent) {
      self.events.push_back(ScheduledEvent { at_mono, event });
   }

   fn pop_jitter(&mut self) -> Duration {
      self.jitters.pop_front().unwrap_or(Duration::ZERO)
   }

   fn apply_event(&mut self, ev: ScriptEvent) {
      match ev {
         ScriptEvent::Config {
            auto_check,
            channel,
            github_repo,
         } => {
            self.channel_for_checks = channel;
            self.repo_for_checks = github_repo.clone();
            let _ = self.scheduler.on_config_changed(
               auto_check.then_some(6 * HOUR),
               channel,
               github_repo,
            );
         },
         ScriptEvent::Wake { sleep_wall } => {
            self.wall += sleep_wall;
            let _ = self.scheduler.on_system_wake(self.wall, self.mono);
         },
         ScriptEvent::Dismiss(target) => {
            if let Some(key) = NotificationKey::from_dismiss_target(&target) {
               self.scheduler.record_dismissal(key);
            }
         },
         ScriptEvent::ManualCheck {
            channel,
            banner,
            prompt_shown,
         } => {
            let banner = *banner;
            let shown_key = prompt_shown
               .then(|| notification_key_for_banner(&banner, channel, true))
               .flatten();
            self.live_banner = banner.clone();
            self.published_banners.push(banner);
            self.ui_refresh_count += 1;
            let jitter = self.pop_jitter();
            self
               .scheduler
               .on_manual_check_finished(self.wall, self.mono, jitter, channel, shown_key);
         },
      }
   }
}

impl SchedulerDriver for FakeDriver {
   fn next_or_wait(&mut self) -> Option<u64> {
      loop {
         while self.events.front().is_some_and(|e| e.at_mono <= self.mono) {
            let ev = self.events.pop_front().unwrap();
            self.apply_event(ev.event);
         }

         match self.scheduler.next_action(self.wall, self.mono) {
            SchedulerAction::RunCheck => {
               if self.responses.is_empty() {
                  return None;
               }
               return Some(self.scheduler.config_gen());
            },
            SchedulerAction::Park => {
               self.parks += 1;
               let next_ev = self.events.pop_front()?;
               if next_ev.at_mono > self.stop_mono {
                  return None;
               }
               let dt = next_ev.at_mono.saturating_sub(self.mono);
               self.mono = next_ev.at_mono;
               self.wall += dt;
               self.apply_event(next_ev.event);
            },
            SchedulerAction::Wait(dur) => {
               self.waits.push(dur);
               let target_mono = self.mono + dur;
               if let Some(ev) = self
                  .events
                  .pop_front_if(|front| front.at_mono <= target_mono)
               {
                  if ev.at_mono > self.stop_mono {
                     return None;
                  }
                  let dt = ev.at_mono.saturating_sub(self.mono);
                  self.mono = ev.at_mono;
                  self.wall += dt;
                  self.apply_event(ev.event);
                  continue;
               }
               if target_mono > self.stop_mono {
                  return None;
               }
               self.mono = target_mono;
               self.wall += dur;
            },
         }
      }
   }

   fn run_check(&mut self) -> Option<AutoCheckOutcome> {
      let mut f = self.responses.pop_front()?;
      let res = f(self);
      if let Some(ref outcome) = res {
         self.checks.push(RecordedCheck {
            at_mono: self.mono,
            at_wall: self.wall,
            channel: outcome.channel,
         });
      }
      res
   }

   fn finish_check(&mut self, started_gen: u64, outcome: Option<AutoCheckOutcome>) {
      let Some(outcome) = outcome else {
         self.scheduler.mark_auto_check_disabled(started_gen);
         return;
      };
      let jitter = self.pop_jitter();
      let decision =
         self
            .scheduler
            .complete_auto_check(started_gen, self.wall, self.mono, jitter, &outcome);
      if let CheckDecision::Apply {
         publish_banner,
         show_prompt,
      } = decision
      {
         if publish_banner {
            self.live_banner = outcome.banner.clone();
            self.published_banners.push(outcome.banner.clone());
            self.ui_refresh_count += 1;
         }
         if show_prompt {
            self.prompts_shown.push((
               outcome.channel,
               outcome.banner.latest_version.clone(),
               outcome.banner.phoenix.status,
            ));
         }
      }
   }
}

#[test]
fn startup_check_runs_after_2s_then_waits_6h_plus_jitter_and_repeats() {
   let mut d = FakeDriver::new(true, UpdateChannel::Beta, None);
   let j1 = 7 * MIN + 13 * SEC;
   let j2 = 14 * MIN;
   d.jitters.extend([j1, j2, Duration::ZERO]);
   d.push_response(mk_uptodate_banner(UpdateChannel::Beta));
   d.push_response(mk_uptodate_banner(UpdateChannel::Beta));
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   d.stop_mono = 13 * HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 3);
   assert_eq!(d.checks[0].at_mono, STARTUP_DELAY);
   assert_eq!(d.checks[1].at_mono, STARTUP_DELAY + 6 * HOUR + j1);
   assert_eq!(
      d.checks[2].at_mono,
      STARTUP_DELAY + 6 * HOUR + j1 + 6 * HOUR + j2
   );
   // Single long waits between checks (no polling loop), including the sleep
   // scheduled after the third check.
   assert_eq!(d.waits, vec![
      STARTUP_DELAY,
      6 * HOUR + j1,
      6 * HOUR + j2,
      6 * HOUR,
   ]);
   assert_eq!(d.ui_refresh_count, 3);
   assert_eq!(d.live_banner.latest_version.as_deref(), Some("0.3.9"));
   assert_eq!(d.prompts_shown.len(), 1);
}

#[test]
fn jitter_from_u64_spans_zero_to_15_minutes_and_never_exceeds_cap() {
   let max_ms = MAX_JITTER.as_millis() as u64;
   assert_eq!(jitter_from_u64(0), Duration::ZERO);
   assert_eq!(jitter_from_u64(max_ms), MAX_JITTER);
   assert_eq!(jitter_from_u64(max_ms + 1), Duration::ZERO);
   for sample in [1u64, 42, 60_000, max_ms - 1, max_ms, u64::MAX / 2, u64::MAX] {
      assert!(jitter_from_u64(sample) <= MAX_JITTER);
   }
   // Complete-check also clamps any oversized jitter.
   let mut s = UpdateScheduler::new(
      Some(6 * HOUR),
      UpdateChannel::Beta,
      "aerosstube/phencord".to_owned(),
      Duration::ZERO,
      None,
   );
   let outcome = AutoCheckOutcome {
      channel:          UpdateChannel::Beta,
      github_repo:      "aerosstube/phencord".to_owned(),
      banner:           mk_uptodate_banner(UpdateChannel::Beta),
      notify_on_update: true,
   };
   let _ = s.complete_auto_check(1, t0(), 2 * SEC, 2 * HOUR, &outcome);
   assert_eq!(
      s.next_action(t0(), 2 * SEC),
      SchedulerAction::Wait(6 * HOUR + MAX_JITTER)
   );
}

#[test]
fn system_wake_after_6h_triggers_check_even_when_monotonic_clock_paused() {
   let mut d = FakeDriver::new(true, UpdateChannel::Beta, None);
   // Large jitter (14m) verifies wake triggers at >6h even before 6h+jitter.
   d.jitters.extend([14 * MIN, 5 * MIN]);
   d.push_response(mk_uptodate_banner(UpdateChannel::Beta));
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   // Laptop sleeps 6h05m right after startup; monotonic only advanced 10s.
   d.push_event(STARTUP_DELAY + 10 * SEC, ScriptEvent::Wake {
      sleep_wall: 6 * HOUR + 5 * MIN,
   });
   // Duplicate OS wake notification 1s later must NOT defer or duplicate check.
   d.push_event(STARTUP_DELAY + 11 * SEC, ScriptEvent::Wake {
      sleep_wall: Duration::ZERO,
   });
   d.stop_mono = HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 2);
   assert_eq!(d.checks[0].at_mono, STARTUP_DELAY);
   assert_eq!(
      d.checks[1].at_mono,
      STARTUP_DELAY + 10 * SEC + WAKE_GRACE_DELAY
   );
   assert_eq!(
      d.checks[1].at_wall,
      t0() + STARTUP_DELAY + 10 * SEC + 6 * HOUR + 5 * MIN + WAKE_GRACE_DELAY
   );
   assert_eq!(d.prompts_shown.len(), 1);
   assert_eq!(d.ui_refresh_count, 2);
}

#[test]
fn system_wake_before_6h_does_not_check_and_shortens_remaining_wait() {
   let mut d = FakeDriver::new(true, UpdateChannel::Beta, None);
   let jitter = 10 * MIN;
   d.jitters.extend([jitter, Duration::ZERO]);
   d.push_response(mk_uptodate_banner(UpdateChannel::Beta));
   d.push_response(mk_uptodate_banner(UpdateChannel::Beta));
   // Sleeps 4 hours (under 6h): monotonic only moved 1m.
   d.push_event(STARTUP_DELAY + MIN, ScriptEvent::Wake {
      sleep_wall: 4 * HOUR,
   });
   d.stop_mono = 3 * HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 2);
   // Remaining wait after waking at wall=4h01m should be 2h09m (6h10m - 4h01m).
   let expected_remaining = (6 * HOUR + jitter) - (4 * HOUR + MIN);
   assert_eq!(d.waits[0], STARTUP_DELAY);
   assert_eq!(d.waits[1], 6 * HOUR + jitter);
   assert_eq!(d.waits[2], expected_remaining);
   assert_eq!(
      d.checks[1].at_mono,
      STARTUP_DELAY + MIN + expected_remaining
   );
}

#[test]
fn backward_wall_clock_jump_falls_back_to_monotonic_clock() {
   let mut s = UpdateScheduler::new(
      Some(6 * HOUR),
      UpdateChannel::Beta,
      "aerosstube/phencord".to_owned(),
      Duration::ZERO,
      None,
   );
   let outcome = AutoCheckOutcome {
      channel:          UpdateChannel::Beta,
      github_repo:      "aerosstube/phencord".to_owned(),
      banner:           mk_uptodate_banner(UpdateChannel::Beta),
      notify_on_update: true,
   };
   let check_wall = t0() + 10 * HOUR;
   let _ = s.complete_auto_check(1, check_wall, 2 * SEC, 5 * MIN, &outcome);

   // NTP moves wall clock backwards by 3 hours while monotonic reaches 6h05m.
   let jumped_back_wall = check_wall - 3 * HOUR;
   assert_eq!(
      s.next_action(jumped_back_wall, 2 * SEC + 6 * HOUR + 4 * MIN),
      SchedulerAction::Wait(MIN)
   );
   assert_eq!(
      s.next_action(jumped_back_wall, 2 * SEC + 6 * HOUR + 5 * MIN),
      SchedulerAction::RunCheck
   );
}

#[test]
fn auto_check_disabled_parks_with_zero_checks_and_enabling_checks_immediately() {
   let mut d = FakeDriver::new(false, UpdateChannel::Beta, None);
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   // Wake while disabled must NOT trigger any check.
   d.push_event(10 * MIN, ScriptEvent::Wake {
      sleep_wall: 8 * HOUR,
   });
   // Enabling auto_check triggers an immediate check at 20m (no 2s/6h wait).
   d.push_event(20 * MIN, ScriptEvent::Config {
      auto_check:  true,
      channel:     UpdateChannel::Beta,
      github_repo: "aerosstube/phencord".to_owned(),
   });
   // Disabling again parks instead of running periodic check.
   d.push_event(25 * MIN, ScriptEvent::Config {
      auto_check:  false,
      channel:     UpdateChannel::Beta,
      github_repo: "aerosstube/phencord".to_owned(),
   });
   d.stop_mono = 12 * HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 1);
   assert_eq!(d.checks[0].at_mono, 20 * MIN);
   assert!(d.parks >= 2);
   assert_eq!(d.prompts_shown.len(), 1);
}

#[test]
fn channel_change_checks_immediately_and_discards_stale_inflight_result() {
   let mut d = FakeDriver::new(true, UpdateChannel::Beta, None);
   d.jitters.extend([10 * MIN, 10 * MIN, 10 * MIN]);
   // First response simulates a channel switch Beta -> Nightly arriving while
   // the Beta HTTP request is still in flight.
   d.push_response_fn(|drv| {
      drv.mono += SEC;
      drv.wall += SEC;
      drv.channel_for_checks = UpdateChannel::Nightly;
      let _ = drv.scheduler.on_config_changed(
         Some(6 * HOUR),
         UpdateChannel::Nightly,
         "aerosstube/phencord".to_owned(),
      );
      Some(AutoCheckOutcome {
         channel:          UpdateChannel::Beta,
         github_repo:      "aerosstube/phencord".to_owned(),
         banner:           mk_release_banner("0.3.9", UpdateChannel::Beta),
         notify_on_update: true,
      })
   });
   // Immediate follow-up check runs for Nightly.
   d.push_response(mk_release_banner(
      "0.3.9-nightly.20261225.1",
      UpdateChannel::Nightly,
   ));
   // Later at 1h (long before 6h), switching back to Beta checks immediately.
   d.push_event(HOUR, ScriptEvent::Config {
      auto_check:  true,
      channel:     UpdateChannel::Beta,
      github_repo: "aerosstube/phencord".to_owned(),
   });
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   d.stop_mono = 2 * HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 3);
   assert_eq!(d.checks[0].channel, UpdateChannel::Beta);
   assert_eq!(d.checks[1].channel, UpdateChannel::Nightly);
   assert_eq!(d.checks[1].at_mono, STARTUP_DELAY + SEC);
   assert_eq!(d.checks[2].channel, UpdateChannel::Beta);
   assert_eq!(d.checks[2].at_mono, HOUR);
   // Stale Beta result from check #0 was discarded, so only 2 banners/prompts
   // were published (Nightly then Beta).
   assert_eq!(d.published_banners.len(), 2);
   assert_eq!(
      d.published_banners[0].latest_version.as_deref(),
      Some("0.3.9-nightly.20261225.1")
   );
   assert_eq!(
      d.published_banners[1].latest_version.as_deref(),
      Some("0.3.9")
   );
   assert_eq!(d.prompts_shown.len(), 2);
}

#[test]
fn same_version_notifies_once_per_run_and_newer_version_notifies_again() {
   let mut d = FakeDriver::new(true, UpdateChannel::Beta, None);
   d.jitters
      .extend([Duration::ZERO, Duration::ZERO, Duration::ZERO]);
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   d.push_response(mk_release_banner("0.3.10", UpdateChannel::Beta));
   d.stop_mono = 13 * HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 3);
   assert_eq!(d.ui_refresh_count, 3);
   assert_eq!(d.prompts_shown.len(), 2);
   assert_eq!(d.prompts_shown[0].1.as_deref(), Some("0.3.9"));
   assert_eq!(d.prompts_shown[1].1.as_deref(), Some("0.3.10"));
}

#[test]
fn dismissed_notification_never_returns_automatically_in_same_run() {
   let mut d = FakeDriver::new(true, UpdateChannel::Beta, None);
   d.jitters
      .extend([Duration::ZERO, Duration::ZERO, Duration::ZERO]);
   // Startup is up-to-date.
   d.push_response(mk_uptodate_banner(UpdateChannel::Beta));
   // At 1h user closes a manually-opened toast for 0.3.9 (`×`, Close).
   d.push_event(
      HOUR,
      ScriptEvent::Dismiss(DismissTarget::PhencordVersion("v0.3.9".to_owned())),
   );
   // 6h periodic check finds 0.3.9 -> must NOT pop toast again, still updates
   // Updater page banner.
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   // Wake at 12h05m still sees 0.3.9 -> still silent.
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   d.stop_mono = 13 * HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 3);
   assert!(
      d.prompts_shown.is_empty(),
      "dismissed version must never self-return in the same run"
   );
   assert_eq!(d.live_banner.latest_version.as_deref(), Some("0.3.9"));
   assert_eq!(d.ui_refresh_count, 3);

   // Dismissing UpstreamWaitForPatch must not block a later UpstreamPatchReady
   // for a new Phencord version.
   let mut s = UpdateScheduler::new(
      Some(6 * HOUR),
      UpdateChannel::Beta,
      "aerosstube/phencord".to_owned(),
      Duration::ZERO,
      None,
   );
   s.record_dismissal(
      NotificationKey::from_dismiss_target(&DismissTarget::PhoenixUpstreamVersion(
         "2.0.102100".to_owned(),
      ))
      .unwrap(),
   );
   let mut patch_rel = mk_release("0.3.10", UpdateChannel::Beta);
   patch_rel.supported_phoenix_version = Some("2.0.102100".to_owned());
   let mut patch_banner = compute_banner_for_channel(
      "0.3.8",
      "1111111",
      "beta",
      UpdateChannel::Beta,
      Some(&patch_rel),
      Vec::new(),
      None,
      None,
   );
   patch_banner.phoenix = evaluate_phoenix_compat(&PhoenixCompatInput {
      current_phencord_version:  "0.3.8",
      current_commit:            "1111111",
      current_build_channel:     "beta",
      built_for_phoenix_version: "2.0.102043",
      channel:                   UpdateChannel::Beta,
      release:                   Some(&patch_rel),
      installed_phoenix_version: Some("2.0.102043"),
      installed_phoenix_channel: Some("development"),
      installed_phoenix_sha:     Some("sha-old"),
      last_phoenix_sha:          Some("sha-old"),
      upstream_phoenix_version:  Some("2.0.102100"),
      degraded_subsystems:       &[],
      active_hooks:              7,
      total_hooks:               7,
      dismissed_phoenix_sha:     None,
      dismissed_phoenix_version: Some("2.0.102100"),
   });
   assert_eq!(
      patch_banner.phoenix.status,
      PhoenixCompatStatus::UpstreamPatchReady
   );
   let outcome = AutoCheckOutcome {
      channel:          UpdateChannel::Beta,
      github_repo:      "aerosstube/phencord".to_owned(),
      banner:           patch_banner,
      notify_on_update: true,
   };
   assert_eq!(
      s.complete_auto_check(1, t0(), 2 * SEC, Duration::ZERO, &outcome),
      CheckDecision::Apply {
         publish_banner: true,
         show_prompt:    true,
      }
   );
}

#[test]
fn offline_check_waits_silently_without_clobbering_banner_or_prompting() {
   let mut d = FakeDriver::new(true, UpdateChannel::Beta, None);
   d.jitters.extend([5 * MIN, 5 * MIN, 5 * MIN]);
   // Startup offline -> silent, does not overwrite initial empty banner.
   d.push_response(mk_offline_banner(UpdateChannel::Beta));
   // 6h check online -> finds 0.3.9, refreshes UI and notifies once.
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   // 12h check offline -> silent, preserves existing 0.3.9 banner, no prompt.
   d.push_response(mk_offline_banner(UpdateChannel::Beta));
   d.stop_mono = 13 * HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 3);
   assert_eq!(d.published_banners.len(), 1);
   assert_eq!(d.ui_refresh_count, 1);
   assert_eq!(d.live_banner.kind, UpdateKind::NewRelease);
   assert_eq!(d.live_banner.latest_version.as_deref(), Some("0.3.9"));
   assert_eq!(d.prompts_shown.len(), 1);
   // Still waited the full 6h+jitter after each offline error (no tight retry
   // loop).
   assert_eq!(d.waits, vec![
      STARTUP_DELAY,
      6 * HOUR + 5 * MIN,
      6 * HOUR + 5 * MIN,
      6 * HOUR + 5 * MIN,
   ]);

   // Switching channel while offline clears the stale banner from the old
   // channel so Nightly does not keep showing a Beta release.
   assert!(should_publish_auto_banner(
      Some(UpdateChannel::Beta),
      UpdateChannel::Nightly,
      &mk_offline_banner(UpdateChannel::Nightly),
   ));
   assert!(!should_publish_auto_banner(
      Some(UpdateChannel::Beta),
      UpdateChannel::Beta,
      &mk_offline_banner(UpdateChannel::Beta),
   ));
}

#[test]
fn manual_check_resets_periodic_timer_and_prevents_duplicate_auto_prompt() {
   let mut d = FakeDriver::new(true, UpdateChannel::Beta, None);
   d.jitters.extend([Duration::ZERO, 5 * MIN, Duration::ZERO]);
   d.push_response(mk_uptodate_banner(UpdateChannel::Beta));
   // At 5h user runs manual check which finds and shows 0.3.9.
   d.push_event(5 * HOUR, ScriptEvent::ManualCheck {
      channel:      UpdateChannel::Beta,
      banner:       Box::new(mk_release_banner("0.3.9", UpdateChannel::Beta)),
      prompt_shown: true,
   });
   // Next automatic check should run at 5h + 6h05m = 11h05m, NOT at 6h.
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   d.stop_mono = 12 * HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 2);
   assert_eq!(d.checks[0].at_mono, STARTUP_DELAY);
   assert_eq!(d.checks[1].at_mono, 11 * HOUR + 5 * MIN);
   assert!(
      d.prompts_shown.is_empty(),
      "version already shown by manual check must not trigger duplicate auto toast"
   );
}

#[test]
fn max_wait_slice_caps_sleep_chunks_without_running_early() {
   let slice = 15 * MIN;
   let mut d = FakeDriver::new(true, UpdateChannel::Beta, Some(slice));
   d.jitters.extend([10 * MIN, Duration::ZERO]);
   d.push_response(mk_uptodate_banner(UpdateChannel::Beta));
   d.push_response(mk_uptodate_banner(UpdateChannel::Beta));
   d.stop_mono = 7 * HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 2);
   assert_eq!(d.checks[1].at_mono, STARTUP_DELAY + 6 * HOUR + 10 * MIN);
   assert!(d.waits.iter().all(|&w| w <= slice));
   assert!(d.waits.contains(&slice));
   assert!(d.waits.contains(&(10 * MIN)));
}

#[test]
fn single_line_error_collapses_multiline_errors() {
   let err = anyhow::anyhow!("connect failed:\n  dns timeout\r\n  offline\tnow");
   let line = single_line_error(&err);
   assert!(!line.contains('\n'));
   assert!(!line.contains('\r'));
   assert_eq!(line, "connect failed: dns timeout offline now");
}

#[test]
fn notify_disabled_updates_page_without_claiming_notification_key() {
   let mut d = FakeDriver::new(true, UpdateChannel::Beta, None);
   d.notify_for_checks = false;
   d.jitters.extend([Duration::ZERO, Duration::ZERO]);
   d.push_response(mk_release_banner("0.3.9", UpdateChannel::Beta));
   d.push_response_fn(|drv| {
      drv.notify_for_checks = true;
      Some(AutoCheckOutcome {
         channel:          UpdateChannel::Beta,
         github_repo:      "aerosstube/phencord".to_owned(),
         banner:           mk_release_banner("0.3.9", UpdateChannel::Beta),
         notify_on_update: true,
      })
   });
   d.stop_mono = 7 * HOUR;

   run_scheduler_loop(&mut d);

   assert_eq!(d.checks.len(), 2);
   assert_eq!(d.ui_refresh_count, 2);
   assert_eq!(d.prompts_shown.len(), 1);
   assert_eq!(d.prompts_shown[0].1.as_deref(), Some("0.3.9"));
}

#[test]
fn ui_channel_switch_suppresses_duplicate_config_reload_trigger() {
   let mut s = UpdateScheduler::new(
      Some(6 * HOUR),
      UpdateChannel::Beta,
      "aerosstube/phencord".to_owned(),
      Duration::ZERO,
      None,
   );
   let outcome = AutoCheckOutcome {
      channel:          UpdateChannel::Beta,
      github_repo:      "aerosstube/phencord".to_owned(),
      banner:           mk_uptodate_banner(UpdateChannel::Beta),
      notify_on_update: true,
   };
   let _ = s.complete_auto_check(1, t0(), 2 * SEC, 5 * MIN, &outcome);

   s.sync_channel_for_manual_check(UpdateChannel::Nightly);
   // Subsequent config reload with Nightly must NOT ask for a second check.
   assert!(!s.on_config_changed(
      Some(6 * HOUR),
      UpdateChannel::Nightly,
      "aerosstube/phencord".to_owned(),
   ));
   assert_eq!(
      s.next_action(t0(), 2 * SEC),
      SchedulerAction::Wait(6 * HOUR + 5 * MIN)
   );
}

#[test]
fn initialize_preserves_early_session_dismissals_and_manual_check_time() {
   let mut s = UpdateScheduler::new(
      None,
      UpdateChannel::Beta,
      String::new(),
      Duration::ZERO,
      None,
   );
   let early_banner = mk_release_banner("0.3.9", UpdateChannel::Beta);
   let key = notification_key_for_banner(&early_banner, UpdateChannel::Beta, true);
   s.on_manual_check_finished(t0(), SEC, 5 * MIN, UpdateChannel::Beta, key);
   s.initialize(
      Some(6 * HOUR),
      UpdateChannel::Beta,
      "aerosstube/phencord".to_owned(),
      2 * SEC,
   );
   // Still waits full 6h+5m from the early manual check rather than running
   // another check 2s after startup.
   assert_eq!(
      s.next_action(t0() + SEC, 2 * SEC),
      SchedulerAction::Wait(6 * HOUR + 5 * MIN - SEC)
   );
   // Early shown version remains suppressed for this run.
   let outcome = AutoCheckOutcome {
      channel:          UpdateChannel::Beta,
      github_repo:      "aerosstube/phencord".to_owned(),
      banner:           early_banner,
      notify_on_update: true,
   };
   assert_eq!(
      s.complete_auto_check(
         s.config_gen(),
         t0() + 7 * HOUR,
         7 * HOUR,
         Duration::ZERO,
         &outcome,
      ),
      CheckDecision::Apply {
         publish_banner: true,
         show_prompt:    false,
      }
   );
}

fn checked(every: Duration, at: Duration, jitter: Duration) -> UpdateScheduler {
   let channel = UpdateChannel::Beta;
   let mut s = UpdateScheduler::new(
      Some(every),
      channel,
      "aerosstube/phencord".to_owned(),
      Duration::ZERO,
      None,
   );
   let outcome = AutoCheckOutcome {
      channel,
      github_repo: "aerosstube/phencord".to_owned(),
      banner: mk_uptodate_banner(channel),
      notify_on_update: true,
   };
   let _ = s.complete_auto_check(1, t0() + at, at, jitter, &outcome);
   s
}

fn wants(s: &mut UpdateScheduler, every: Option<Duration>) -> bool {
   s.on_config_changed(every, UpdateChannel::Beta, "aerosstube/phencord".to_owned())
}

#[test]
fn checks_come_as_often_as_the_user_wants() {
   for (every, times) in [(HOUR, 24), (6 * HOUR, 4), (24 * HOUR, 1)] {
      let mut drv = FakeDriver::new(true, UpdateChannel::Beta, None);
      let _ = wants(&mut drv.scheduler, Some(every));
      drv.stop_mono = 24 * HOUR;
      for _ in 0..40 {
         drv.push_response(mk_uptodate_banner(UpdateChannel::Beta));
      }
      run_scheduler_loop(&mut drv);
      assert_eq!(drv.checks.len(), times, "{every:?}");
      let gaps: Vec<_> = drv
         .checks
         .windows(2)
         .map(|pair| pair[1].at_mono - pair[0].at_mono)
         .collect();
      assert!(gaps.iter().all(|gap| *gap == every), "{gaps:?}");
   }
}

#[test]
fn hourly_checks_are_late_by_five_minutes_at_most() {
   for (every, late) in [
      (HOUR, 5 * MIN),
      (2 * HOUR, 10 * MIN),
      (6 * HOUR, 15 * MIN),
      (24 * HOUR, 15 * MIN),
   ] {
      let s = checked(every, Duration::ZERO, MAX_JITTER);
      assert_eq!(
         s.next_action(t0(), Duration::ZERO),
         SchedulerAction::Wait(every + late)
      );
   }
   // The part is taken from the whole, so checks still spread out.
   let s = checked(HOUR, Duration::ZERO, 6 * MIN);
   assert_eq!(
      s.next_action(t0(), Duration::ZERO),
      SchedulerAction::Wait(HOUR + 2 * MIN)
   );
}

#[test]
fn another_interval_counts_from_the_last_check() {
   let mut s = checked(6 * HOUR, Duration::ZERO, Duration::ZERO);
   let now = 2 * HOUR;
   assert_eq!(
      s.next_action(t0() + now, now),
      SchedulerAction::Wait(4 * HOUR)
   );

   assert!(wants(&mut s, Some(24 * HOUR)), "the sleeper has to wake up");
   assert_eq!(
      s.next_action(t0() + now, now),
      SchedulerAction::Wait(22 * HOUR)
   );

   assert!(wants(&mut s, Some(HOUR)));
   assert_eq!(s.next_action(t0() + now, now), SchedulerAction::RunCheck);

   assert!(!wants(&mut s, Some(HOUR)), "nothing has changed");
   assert!(wants(&mut s, None));
   assert_eq!(s.next_action(t0() + now, now), SchedulerAction::Park);
}

#[test]
fn waking_up_asks_by_the_chosen_interval() {
   for (every, overdue) in [(HOUR, true), (6 * HOUR, false)] {
      let mut s = checked(every, Duration::ZERO, Duration::ZERO);
      // Two hours of sleep, the monotonic clock stood still.
      assert!(s.on_system_wake(t0() + 2 * HOUR, MIN));
      let expected = if overdue {
         SchedulerAction::Wait(WAKE_GRACE_DELAY)
      } else {
         SchedulerAction::Wait(4 * HOUR)
      };
      assert_eq!(s.next_action(t0() + 2 * HOUR, MIN), expected, "{every:?}");
   }
}

#[test]
fn lengthening_interval_during_wake_grace_cancels_stale_overdue_check() {
   let mut s = checked(HOUR, Duration::ZERO, Duration::ZERO);
   // Laptop slept 2 hours: overdue for 1h interval, sets 5s wake grace timer.
   assert!(s.on_system_wake(t0() + 2 * HOUR, MIN));
   assert_eq!(
      s.next_action(t0() + 2 * HOUR, MIN),
      SchedulerAction::Wait(WAKE_GRACE_DELAY)
   );
   // User changes interval to 24h before wake grace fires -> no longer overdue.
   assert!(wants(&mut s, Some(24 * HOUR)));
   assert_eq!(
      s.next_action(t0() + 2 * HOUR, MIN + WAKE_GRACE_DELAY),
      SchedulerAction::Wait(22 * HOUR)
   );
}

#[test]
fn checks_that_were_switched_on_again_meanwhile_stay_on() {
   let mut s = checked(HOUR, SEC, Duration::ZERO);
   let started_gen = s.config_gen();
   let _ = wants(&mut s, None);
   let _ = wants(&mut s, Some(HOUR));
   s.mark_auto_check_disabled(started_gen);
   assert_ne!(s.next_action(t0(), SEC), SchedulerAction::Park);

   let started_gen = s.config_gen();
   s.mark_auto_check_disabled(started_gen);
   assert_eq!(s.next_action(t0(), SEC), SchedulerAction::Park);
}

#[test]
fn changing_interval_while_check_inflight_keeps_result_and_uses_new_interval() {
   let mut s = UpdateScheduler::new(
      Some(6 * HOUR),
      UpdateChannel::Beta,
      "aerosstube/phencord".to_owned(),
      Duration::ZERO,
      None,
   );
   let started_gen = s.config_gen();
   assert!(wants(&mut s, Some(HOUR)));
   let outcome = AutoCheckOutcome {
      channel:          UpdateChannel::Beta,
      github_repo:      "aerosstube/phencord".to_owned(),
      banner:           mk_uptodate_banner(UpdateChannel::Beta),
      notify_on_update: true,
   };
   assert_eq!(
      s.complete_auto_check(started_gen, t0(), 2 * SEC, Duration::ZERO, &outcome),
      CheckDecision::Apply {
         publish_banner: true,
         show_prompt:    false,
      }
   );
   assert_eq!(s.next_action(t0(), 2 * SEC), SchedulerAction::Wait(HOUR));
}
