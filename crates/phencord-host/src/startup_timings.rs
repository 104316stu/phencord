//! Built-in monotonic startup timing recorder for Phencord's own loading steps.

use std::{
   sync::{
      LazyLock,
      RwLock,
   },
   time::Instant,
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

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn records_monotonic_marks_in_order() {
      let before = startup_timings_snapshot();
      let prev_us = before.last().map(|m| m.since_boot_us).unwrap_or(0);
      let mark = record_startup_timing("test:host_startup_timings");
      assert_eq!(mark.label, "test:host_startup_timings");
      assert!(mark.since_boot_us >= prev_us);
      let after = startup_timings_snapshot();
      assert!(after.len() >= before.len());
      assert!(after.iter().any(|m| m.label == "test:host_startup_timings"));
   }
}
