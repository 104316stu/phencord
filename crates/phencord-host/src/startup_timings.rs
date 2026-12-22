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

/// Logs all marks recorded so far on one line.
pub(crate) fn log_startup_timings() {
   log::info!(
      "startup_timings: {}",
      format_marks(&startup_timings_snapshot())
   );
}

/// `last after 12.3 ms (first +0.1, second +12.2)`, in milliseconds.
fn format_marks(marks: &[StartupTimingMark]) -> String {
   let steps = marks
      .iter()
      .skip(1)
      .map(|m| format!("{} +{:.1}", m.label, m.delta_us as f64 / 1000.0))
      .collect::<Vec<_>>()
      .join(", ");
   marks.last().map_or_else(String::new, |last| {
      format!(
         "{} after {:.1} ms ({steps})",
         last.label,
         last.since_boot_us as f64 / 1000.0
      )
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn marks_are_formatted_as_one_line_of_milliseconds() {
      let mark = |label: &str, since_boot_us, delta_us| {
         StartupTimingMark {
            label: label.to_owned(),
            since_boot_us,
            delta_us,
         }
      };
      assert_eq!(format_marks(&[]), "");
      assert_eq!(
         format_marks(&[
            mark("boot:clock_init", 0, 0),
            mark("loader:entry", 40, 40),
            mark("image:open", 35_260, 35_220),
            mark("plugins:boot_done", 61_000, 25_740),
         ]),
         "plugins:boot_done after 61.0 ms (loader:entry +0.0, image:open +35.2, \
          plugins:boot_done +25.7)"
      );
   }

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
