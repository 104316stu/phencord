//! What only a restart of Discord changes for WASM plugins.

#![forbid(unsafe_code)]

use std::sync::{
   PoisonError,
   RwLock,
};

use phencord_common::PhencordConfig;

use super::{
   is_wasm_enabled,
   live,
   settings_diff::setting_value,
   ui_snapshot,
};

/// The config Discord started with.
static BOOT_CONFIG: RwLock<Option<PhencordConfig>> = RwLock::new(None);

pub(super) fn note_boot(cfg: &PhencordConfig) {
   *BOOT_CONFIG.write().unwrap_or_else(PoisonError::into_inner) = Some(cfg.clone());
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   *BOOT_CONFIG.write().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Whether WASM plugins can be switched on while Discord runs.
pub(crate) fn may_start_plugins() -> bool {
   live::get().is_some()
}

/// Whether a plugin works as `cfg` says only after a restart.
pub(crate) fn needs_restart(cfg: &PhencordConfig) -> bool {
   live::get().is_some_and(|plugins| plugins.misses_ready())
      || crash_reports_change(cfg)
      || marked_change(cfg)
}

/// Discord asks once, while it starts, whether to send crash reports. Safe Mode
/// for the next start is no other choice.
fn crash_reports_change(cfg: &PhencordConfig) -> bool {
   crate::plugin_bus::telemetry::crash_reports_block_asked()
      .is_some_and(|blocked| blocked != crate::bootstrap::no_track_blocks_crash_reports(cfg))
}

/// Whether a plugin that says it needs a restart was switched, or a setting
/// that says so was changed. A restart changes nothing for a plugin that cannot
/// work here.
fn marked_change(cfg: &PhencordConfig) -> bool {
   let boot = BOOT_CONFIG.read().unwrap_or_else(PoisonError::into_inner);
   let Some(boot) = boot.as_ref() else {
      return false;
   };
   ui_snapshot().plugins.iter().any(|plugin| {
      let manifest = &plugin.manifest;
      if !crate::plugins::plugin_support(&manifest.id).is_working() {
         return false;
      }
      let [was_on, is_on] = [boot, cfg].map(|cfg| is_wasm_enabled(cfg, &manifest.id));
      if was_on != is_on {
         return manifest.requires_restart;
      }
      is_on
         && manifest
            .settings
            .iter()
            .filter(|setting| setting.requires_restart)
            .any(|setting| {
               let [was, is] = [boot, cfg].map(|cfg| setting_value(cfg, &manifest.id, setting));
               was != is
            })
   })
}
