//! What only a restart of Discord changes for WASM plugins.

#![forbid(unsafe_code)]

use phencord_common::PhencordConfig;

use super::live;

/// Whether WASM plugins can be switched on while Discord runs.
pub(crate) fn may_start_plugins() -> bool {
   live::get().is_some()
}

/// Whether a plugin works as `cfg` says only after a restart. The
/// `requires_restart` of a manifest is no sign of it: many plugins have it from
/// Vencord and change at once here.
pub(crate) fn needs_restart(cfg: &PhencordConfig) -> bool {
   live::get().is_some_and(|plugins| plugins.misses_ready()) || crash_reports_change(cfg)
}

/// Discord asks once, while it starts, whether to send crash reports.
fn crash_reports_change(cfg: &PhencordConfig) -> bool {
   crate::plugin_bus::telemetry::crash_reports_block_asked()
      .is_some_and(|blocked| blocked != crate::bootstrap::should_block_crash_reports_at_boot(cfg))
}
