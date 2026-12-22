//! Settings schema for `AutoRing`.

#![forbid(unsafe_code)]

use phencord_sdk::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Settings)]
pub struct AutoRingSettings {
   #[setting(
      key = "keepOwnCallsRinging",
      label = "Keep My Calls Ringing",
      description = "Turn Auto Ring on by itself for everyone being rung while you are the only one in a call",
      default = false
   )]
   pub keep_own_calls_ringing: bool,
   #[setting(
      key = "minGap",
      label = "Minimum Gap",
      description = "Shortest time between two rings to the same person",
      default = 10.0,
      min = 10.0,
      max = 120.0,
      step = 1.0,
      unit = "s"
   )]
   pub min_gap:                f64,
   #[setting(
      key = "maxDuration",
      label = "Give Up After",
      description = "How long to keep ringing somebody who does not join",
      default = 10.0,
      min = 1.0,
      max = 30.0,
      step = 1.0,
      unit = "min"
   )]
   pub max_duration:           f64,
   #[setting(
      key = "notify",
      label = "Show Toasts",
      description = "Show a toast when Auto Ring starts or stops",
      default = true
   )]
   pub notify:                 bool,
}

impl AutoRingSettings {
   pub fn min_gap_ms(&self) -> u64 {
      (self.min_gap.clamp(10.0, 120.0) * 1_000.0) as u64
   }

   pub fn max_duration_ms(&self) -> u64 {
      (self.max_duration.clamp(1.0, 30.0) * 60_000.0) as u64
   }
}
