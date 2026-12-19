//! Settings schema and constants for `BetterSessions`.

#![forbid(unsafe_code)]

use phencord_sdk::Settings;

/// Hard rate-limit floor: never poll `GET /auth/sessions` faster than every 5 minutes.
pub const BETTER_SESSIONS_MIN_POLL_MINUTES: u64 = 5;
pub const BETTER_SESSIONS_MIN_POLL_MS: u64 = BETTER_SESSIONS_MIN_POLL_MINUTES * 60_000;

pub(crate) const BETTER_SESSIONS_CSS: &str = "/* Phencord: BetterSessions */\n\
     [class*=\"sessionInfoRow\"] [class*=\"sessionMoreButton\"] { opacity: 0.9; }\n\
     .vc-betterSessions-timestamp { font-variant-numeric: tabular-nums; opacity: 0.85; }\n\
     .vc-betterSessions-rename-btn { margin-left: 6px; cursor: pointer; }\n";

#[derive(Clone, Copy, Debug, PartialEq, Settings)]
pub struct BetterSessionsSettings {
    #[setting(
        key = "backgroundCheck",
        label = "Background Check",
        description = "Check for new sessions in the background, and display notifications when they are detected",
        default = true
    )]
    pub background_check: bool,
    #[setting(
        key = "checkInterval",
        label = "Check Interval",
        description = "How often to check for new sessions in the background (minimum 5 minutes)",
        default = 20.0,
        min = 5.0,
        max = 1440.0,
        step = 1.0,
        unit = "min"
    )]
    pub check_interval: f64,
}

impl BetterSessionsSettings {
    pub fn check_interval_ms(&self) -> u64 {
        (self.check_interval.round().max(0.0) as u64)
            .max(BETTER_SESSIONS_MIN_POLL_MINUTES)
            .saturating_mul(60_000)
    }
}
