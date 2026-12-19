//! Host-resident `StartupTimings` plugin (real monotonic boot/enable timings).

use std::{
   sync::{
      LazyLock,
      RwLock,
   },
   time::Instant,
};

use crate::plugins::api::{
   HookCaps,
   NativePlugin,
   PluginContext,
   PluginSpec,
};

const STARTUP_TIMINGS_SPEC: PluginSpec = PluginSpec {
   id:               "startupTimings",
   name:             "StartupTimings",
   description:      "Shows how long Phencord's own loading steps took, on the Phencord settings page",
   authors:          &["aerosstube"],
   tags:             &["Developers"],
   required:         false,
   hidden:           false,
   requires_restart: false,
   default_enabled:  false,
   dependencies:     &[],
   capabilities:     HookCaps::NONE,
   settings:         &[],
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupTimingMark {
   pub label:         String,
   pub since_boot_us: u64,
   pub delta_us:      u64,
}

static PROCESS_BOOT_INSTANT: LazyLock<Instant> = LazyLock::new(Instant::now);

static STARTUP_TIMING_MARKS: LazyLock<RwLock<Vec<StartupTimingMark>>> = LazyLock::new(|| {
   let _ = *PROCESS_BOOT_INSTANT;
   RwLock::new(vec![StartupTimingMark {
      label:         "boot:clock_init".to_owned(),
      since_boot_us: 0,
      delta_us:      0,
   }])
});

/// Records a real monotonic startup/lifecycle timing mark relative to process
/// boot.
pub fn record_startup_timing(label: &str) -> StartupTimingMark {
   let since_boot_us = PROCESS_BOOT_INSTANT.elapsed().as_micros() as u64;
   let clean_label = label.trim();
   let label_str = if clean_label.is_empty() {
      "mark".to_owned()
   } else {
      clean_label.to_owned()
   };

   if let Ok(mut marks) = STARTUP_TIMING_MARKS.write() {
      let prev_us = marks.last().map(|m| m.since_boot_us).unwrap_or(0);
      let since_boot_us = since_boot_us.max(prev_us);
      let mark = StartupTimingMark {
         label: label_str,
         since_boot_us,
         delta_us: since_boot_us.saturating_sub(prev_us),
      };
      if marks.len() >= 256 {
         marks.remove(1);
      }
      marks.push(mark.clone());
      mark
   } else {
      StartupTimingMark {
         label: label_str,
         since_boot_us,
         delta_us: 0,
      }
   }
}

/// Returns all recorded monotonic startup timing marks in chronological order.
pub fn startup_timings_snapshot() -> Vec<StartupTimingMark> {
   STARTUP_TIMING_MARKS
      .read()
      .map(|v| v.clone())
      .unwrap_or_default()
}

pub(super) struct StartupTimingsPlugin;

impl NativePlugin for StartupTimingsPlugin {
   fn spec(&self) -> &'static PluginSpec {
      &STARTUP_TIMINGS_SPEC
   }

   fn on_enable(&self, _ctx: &PluginContext<'_>) {
      let mark = record_startup_timing("plugin:startupTimings:enabled");
      log::info!(
         "startupTimings: enabled at {:.3}ms (+{:.3}ms)",
         mark.since_boot_us as f64 / 1000.0,
         mark.delta_us as f64 / 1000.0,
      );
   }

   fn on_disable(&self, _ctx: &PluginContext<'_>) {
      let _ = record_startup_timing("plugin:startupTimings:disabled");
   }
}

pub(super) fn plugins() -> Vec<Box<dyn NativePlugin>> {
   vec![Box::new(StartupTimingsPlugin)]
}
