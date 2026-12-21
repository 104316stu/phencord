//! Lazy bridge connecting `phencord-wasm-host` to `phencord-loader` with zero
//! idle overhead.
//!
//! When `<phencord_home>/plugins/` contains zero `*.wasm` files (or zero
//! enabled `*.wasm` plugins), Wasmtime's Pulley64 `Engine` is never constructed
//! and zero watchdog threads spawn.

mod dispatch;
mod expressions_bridge;
mod expressions_bridge_codec;
#[cfg(test)] mod expressions_bridge_tests;
mod host_impl;
mod host_ui;
mod mention_avatars_bridge;
mod registry;
mod settings_diff;
mod snapshot;
mod store;
mod toolbox;
mod v2_backend_policy;
mod v2_backend_wave3;
mod v2_dispatch;
mod v2_open_profile;
mod v2_overlay;
mod v2_policy_state;
mod v2_policy_wave3;
mod v2_spoiler_bridge;
mod v2_timers;
mod v2_wave4_bridge;
pub(crate) mod voice_hooks;
mod worker;

#[cfg(test)] mod tests;
#[cfg(test)] mod tests_fixes;
#[cfg(test)] mod tests_store;
#[cfg(test)] mod tests_ui;
#[cfg(test)] mod v2_policy_tests;
#[cfg(test)] mod v2_wave3_tests;
#[cfg(test)] mod v2_wave4_bridge_tests;

use std::{
   collections::{
      BTreeSet,
      HashSet,
   },
   fs,
   sync::{
      Arc,
      Mutex,
      OnceLock,
      PoisonError,
      RwLock,
      atomic::Ordering,
   },
};

use dispatch::dispatch_voice_event;
#[cfg(test)]
use dispatch::{
   MAX_MODIFIED_PAYLOAD_BYTES,
   apply_modified_json,
};
#[allow(unused_imports)]
pub(crate) use dispatch::{
   OutgoingDispatchOutcome,
   dispatch_edit_message,
   dispatch_gateway_event,
   dispatch_incoming_message,
   dispatch_outgoing_message_outcome,
   dispatch_timer,
   evaluate_open_url,
};
use host_impl::LoaderHostBackend;
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   health::{
      self,
      HookState,
   },
};
use phencord_sdk::types::{
   Grant,
   SettingDef,
};
use phencord_wasm_host::{
   GrantSet,
   PluginHealth,
   WasmPluginHost,
};
#[cfg(test)] use registry::WASM_ACTIVE_GRANTS;
use registry::{
   WASM_SHADOWED_COUNT,
   publish_active_snapshot,
   set_shadowed_snapshot,
};
#[allow(unused_imports)]
pub(crate) use registry::{
   active_hook_caps,
   has_active_grant,
   has_active_grant_v2,
   is_plugin_active,
   is_shadow_forbidden,
   shadowed_ids_snapshot,
};
#[cfg(test)]
pub(crate) use registry::{
   grants_to_hook_caps,
   is_shadowed,
   set_active_grants_for_tests,
   shadowed_count,
};
#[cfg(test)]
pub(crate) use snapshot::{
   MAX_REASON_BYTES,
   set_ui_snapshot_for_tests,
};
pub(crate) use snapshot::{
   RejectedWasmFile,
   SettingValueMeta,
   WasmUiSnapshot,
   find_setting_meta,
   find_wasm_plugin,
   is_wasm_enabled,
   truncate_reason,
   truncate_reason_to,
   ui_snapshot,
};
use snapshot::{
   build_ui_snapshot,
   clear_ui_snapshot,
   format_scan_rejections,
   host_dynamic_theme_fingerprint,
   publish_ui_snapshot,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use v2_backend_policy::{
   flush_deferred_policy_side_effects,
   revoke_plugin_v2_resources,
   set_auto_dnd_policy,
   set_client_ui_policy,
   set_custom_idle_policy,
   set_experiments_enabled,
   set_input_policy,
   set_message_alert_mute,
   set_system_badge_suppressed,
   set_telemetry_policy,
   set_typing_suppression,
};
#[allow(unused_imports)]
pub(crate) use v2_policy_state::{
   active_custom_idle_timeout_ms,
   active_loading_quote_static,
   all_panel_snapshots,
   auto_dnd_on_presence_game,
   auto_dnd_status_override,
   get_panel_snapshot,
   is_always_expand_roles_active,
   is_experiments_enabled,
   is_gateway_event_observed,
   is_message_alert_active,
   is_motion_fade_disabled,
   is_no_f1_active,
   is_no_masked_url_paste_active,
   is_no_middle_click_paste_active,
   is_no_mosaic_active,
   is_no_unblock_to_jump_active,
   is_typing_animation_disabled,
   message_alert_policy_for,
   quick_reaction_count,
   search_query_policy,
   should_filter_outbound_activity,
   should_mute_message_alert,
   should_skip_url_confirm,
   should_suppress_system_badge,
   should_suppress_typing,
   show_all_message_buttons_policy,
   super_reaction_policy,
};
#[allow(unused_imports)]
pub(crate) use v2_policy_wave3::client_ui_policy_snapshot;
#[cfg(test)]
pub(crate) use v2_policy_wave3::take_flushed_oneko_for_tests;
#[cfg(test)] pub(crate) use worker::drain_worker_for_tests;
pub(crate) use worker::{
   enqueue_rescan,
   enqueue_sync_config,
   next_config_gen,
   request_reset,
};

static BRIDGE: OnceLock<Mutex<WasmBridgeState>> = OnceLock::new();

pub(super) struct WasmBridgeState {
   pub(super) host:       Option<WasmPluginHost>,
   backend:               Option<Arc<LoaderHostBackend>>,
   config:                Arc<RwLock<Arc<PhencordConfig>>>,
   last_config_gen:       u64,
   last_rejected:         usize,
   last_forbidden:        usize,
   last_scan_rejected:    Vec<RejectedWasmFile>,
   last_state_revision:   Option<u64>,
   last_dynamic_theme_fp: u64,
}

impl WasmBridgeState {
   fn new() -> Self {
      Self {
         host:                  None,
         backend:               None,
         config:                Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))),
         last_config_gen:       0,
         last_rejected:         0,
         last_forbidden:        0,
         last_scan_rejected:    Vec::new(),
         last_state_revision:   None,
         last_dynamic_theme_fp: 0,
      }
   }

   fn swap_config(&self, cfg: &PhencordConfig) -> Arc<PhencordConfig> {
      v2_backend_policy::set_fakenitro_msg_caps(
         cfg.fake_nitro.enabled && crate::fakenitro::was_hooked_at_boot(),
      );
      let next = Arc::new(cfg.clone());
      match self.config.write() {
         Ok(mut guard) => std::mem::replace(&mut *guard, next),
         Err(poison) => {
            let mut guard = poison.into_inner();
            std::mem::replace(&mut *guard, next)
         },
      }
   }

   fn ensure_host(&mut self) -> (&mut WasmPluginHost, Arc<LoaderHostBackend>) {
      let created_backend = self.backend.is_none();
      let backend = self
         .backend
         .get_or_insert_with(|| Arc::new(LoaderHostBackend::new(Arc::clone(&self.config))))
         .clone();
      let host = self
         .host
         .get_or_insert_with(|| WasmPluginHost::new(Arc::clone(&backend) as Arc<_>));
      if created_backend {
         v2_dispatch::register_io_callbacks();
      }
      (host, backend)
   }

   pub(super) fn publish_atomics(&self) {
      let mut active_set = HashSet::new();
      let mut ui_mouse_ids = HashSet::new();
      let mut rest_write_ids = HashSet::new();
      let mut message_actions_ids = HashSet::new();
      let mut gw_events = BTreeSet::new();
      let grants = self.host.as_ref().map_or(GrantSet::EMPTY, |host| {
         let mut combined = host.active_grants();
         for m in host.discovered_manifests() {
            if is_shadow_forbidden(&m.id) {
               continue;
            }
            let is_active = host.is_active(&m.id);
            let needs_restart = matches!(host.plugin_health(&m.id), PluginHealth::NeedsRestart);
            if is_active {
               active_set.insert(crate::plugins::canonical_plugin_id(&m.id).to_owned());
            }
            // Preserve grants/caps while a plugin awaits lazy auto-restart
            // after a transient trap.
            if is_active || needs_restart {
               combined |= GrantSet::from_grants(&m.needs);
               if let Some(m2) = host.manifest_v2(&m.id) {
                  combined |= GrantSet::from_grants_v2(&m2.needs_v2);
                  if m2
                     .needs_v2
                     .contains(&phencord_sdk::types_v2::GrantV2::UiTapMouse)
                  {
                     ui_mouse_ids.insert(m.id.clone());
                  }
                  if m2
                     .needs_v2
                     .contains(&phencord_sdk::types_v2::GrantV2::DiscordRestWrite)
                  {
                     rest_write_ids.insert(m.id.clone());
                  }
                  if m2
                     .needs_v2
                     .contains(&phencord_sdk::types_v2::GrantV2::MessageActions)
                  {
                     message_actions_ids.insert(m.id.clone());
                  }
                  if m.needs.contains(&Grant::Gateway) {
                     gw_events.extend(m2.gateway_events.iter().cloned());
                  }
               }
            }
         }
         combined
      });
      v2_policy_state::set_active_gateway_events_mask(
         v2_policy_state::compute_gateway_events_mask(&gw_events),
      );
      let track_channel = grants.contains(Grant::OutgoingMessage)
         || grants.contains(Grant::EditMessage)
         || grants.contains(Grant::IncomingMessage)
         || grants.contains_v2(phencord_sdk::types_v2::GrantV2::Keybind)
         || grants.contains_v2(phencord_sdk::types_v2::GrantV2::Navigation);
      crate::actions::set_active_channel_tracking(track_channel);
      registry::publish_message_actions_grant_ids(message_actions_ids);
      publish_active_snapshot(active_set, ui_mouse_ids, rest_write_ids, grants);
   }

   /// Rebuilds `WasmUiSnapshot` from current host state and returns
   /// `(snapshot_changed, dynamic_theme_changed)`.
   fn refresh_ui_snapshot(&mut self, shadowed: &HashSet<String>) -> (bool, bool) {
      let Some(host) = self.host.as_ref() else {
         let dt_changed = self.last_dynamic_theme_fp != 0;
         self.last_state_revision = None;
         self.last_dynamic_theme_fp = 0;
         let had_any = !ui_snapshot().plugins.is_empty()
            || !ui_snapshot().rejected.is_empty()
            || !ui_snapshot().shadowed.is_empty();
         if self.last_scan_rejected.is_empty() {
            clear_ui_snapshot();
            return (had_any, dt_changed);
         }
         let snap = snapshot::WasmUiSnapshot {
            plugins:       Vec::new(),
            rejected:      self.last_scan_rejected.clone(),
            shadowed:      HashSet::new(),
            engine_active: false,
         };
         return (publish_ui_snapshot(snap), dt_changed);
      };
      let rev = host.state_revision();
      let theme_fp = host_dynamic_theme_fingerprint(host);
      let dt_changed = theme_fp != self.last_dynamic_theme_fp;
      self.last_state_revision = Some(rev);
      self.last_dynamic_theme_fp = theme_fp;
      let snap = build_ui_snapshot(host, &self.last_scan_rejected, shadowed);
      (publish_ui_snapshot(snap), dt_changed)
   }

   /// Zero-allocation check after hook dispatches: rebuilds `WasmUiSnapshot`
   /// and reports subsystem health only when `WasmPluginHost::state_revision`
   /// changed (slot change, active/breaker flip, or permission denial).
   pub(super) fn refresh_snapshot_on_health_change(&mut self) -> Option<(HookState, String, bool)> {
      let cur_rev = self.host.as_ref().map(WasmPluginHost::state_revision);
      if cur_rev == self.last_state_revision {
         return None;
      }
      let shadowed = shadowed_ids_snapshot();
      let (_, dt_changed) = self.refresh_ui_snapshot(&shadowed);
      let (_, _, _, _, _, state, detail) = self.summary_and_health();
      Some((state, detail, dt_changed))
   }

   fn summary_and_health(&self) -> (usize, usize, usize, usize, bool, HookState, String) {
      let shadowed = WASM_SHADOWED_COUNT.load(Ordering::Acquire);
      let rejected = self.last_rejected + self.last_forbidden;
      let Some(host) = self.host.as_ref() else {
         let (state, detail) = if rejected > 0 {
            (
               HookState::Failed,
               format!("0 discovered, {rejected} rejected"),
            )
         } else {
            (
               HookState::Skipped,
               "no .wasm plugins found (0 engine bytes)".to_owned(),
            )
         };
         return (0, shadowed, 0, rejected, false, state, detail);
      };
      let discovered = host
         .discovered_manifests()
         .into_iter()
         .filter(|m| !is_shadow_forbidden(&m.id))
         .count();
      let active = host
         .discovered_manifests()
         .into_iter()
         .filter(|m| !is_shadow_forbidden(&m.id) && host.is_active(&m.id))
         .count();
      let engine_up = host.has_engine();
      let (state, detail) = if discovered == 0 && rejected == 0 {
         (
            HookState::Skipped,
            "no .wasm plugins found (0 engine bytes)".to_owned(),
         )
      } else if rejected > 0 && active == 0 && discovered == 0 {
         (
            HookState::Failed,
            format!("0 discovered, {rejected} rejected"),
         )
      } else {
         (
            HookState::Active,
            format!("{active}/{discovered} active, {rejected} rejected, engine={engine_up}"),
         )
      };
      (
         discovered, shadowed, active, rejected, engine_up, state, detail,
      )
   }
}

pub(super) fn bridge_get() -> Option<&'static Mutex<WasmBridgeState>> {
   BRIDGE.get()
}

fn bridge_lock() -> &'static Mutex<WasmBridgeState> {
   BRIDGE.get_or_init(|| Mutex::new(WasmBridgeState::new()))
}

pub(super) fn dir_has_wasm_file(dir: &std::path::Path) -> bool {
   let Ok(entries) = fs::read_dir(dir) else {
      return false;
   };
   entries.flatten().any(|entry| {
      entry
         .file_name()
         .to_str()
         .is_some_and(|n| n.ends_with(".wasm"))
   })
}

pub(super) fn paths_have_wasm_file(paths: &PhencordPaths) -> bool {
   dir_has_wasm_file(&paths.builtin_plugins_dir()) || dir_has_wasm_file(&paths.plugins_dir)
}

/// Computes explicitly enabled non-forbidden plugin IDs. Never trusts
/// `manifest.default_enabled`.
fn enabled_ids_for_host(host: &WasmPluginHost, cfg: &PhencordConfig) -> BTreeSet<String> {
   host
      .discovered_manifests()
      .into_iter()
      .filter(|manifest| !is_shadow_forbidden(&manifest.id))
      .filter(|manifest| is_wasm_enabled(cfg, &manifest.id))
      .map(|manifest| manifest.id.clone())
      .collect()
}

fn count_overrides(host: &WasmPluginHost) -> usize {
   host
      .discovered_plugins()
      .into_iter()
      .filter(|p| {
         !is_shadow_forbidden(&p.manifest.id)
            && p.source == phencord_wasm_host::PluginSource::UserOverride
      })
      .count()
}

fn collect_shadowed_and_count_forbidden(host: &WasmPluginHost) -> (HashSet<String>, usize) {
   let mut shadowed = HashSet::new();
   let mut forbidden = 0usize;
   for manifest in host.discovered_manifests() {
      if is_shadow_forbidden(&manifest.id) {
         forbidden += 1;
         log::warn!(
            "wasm_plugins: rejecting forbidden shadow plugin id `{}`",
            manifest.id
         );
         continue;
      }
      shadowed.insert(crate::plugins::canonical_plugin_id(&manifest.id).to_owned());
   }
   (shadowed, forbidden)
}

/// Scans `<root>/plugins/builtin/` and `<root>/plugins/` before native boot
/// without initializing Wasmtime or enabling plugins.
pub(crate) fn pre_scan_for_boot(paths: &PhencordPaths) {
   if !paths_have_wasm_file(paths) {
      clear_ui_snapshot();
      health::set_subsystem(
         "wasm_plugins",
         HookState::Skipped,
         "no .wasm plugins found (0 engine bytes)",
      );
      return;
   }
   let builtin_dir = paths.builtin_plugins_dir();
   let mut st = bridge_lock().lock().unwrap_or_else(PoisonError::into_inner);
   let (host, backend) = st.ensure_host();
   backend.set_paths(paths);
   match host.scan_dirs(&[&builtin_dir, &paths.plugins_dir]) {
      Ok(report) => {
         let (shadowed, forbidden) = collect_shadowed_and_count_forbidden(host);
         let discovered = shadowed.len();
         let rejected = report.rejected.len();
         let overrides = count_overrides(host);
         let engine_up = host.has_engine();
         st.last_rejected = rejected;
         st.last_forbidden = forbidden;
         st.last_scan_rejected = format_scan_rejections(&report.rejected);
         set_shadowed_snapshot(shadowed.clone());
         st.refresh_ui_snapshot(&shadowed);
         let shadowed_count = WASM_SHADOWED_COUNT.load(Ordering::Acquire);
         log::info!(
            "wasm_plugins: pre-scan complete (discovered={discovered}, shadowed={shadowed_count}, overrides={overrides}, active=0, rejected={}, engine_initialized={engine_up})",
            rejected + forbidden,
         );
      },
      Err(err) => {
         log::warn!("wasm_plugins: pre-scan failed: {err}");
         drop(st);
         health::set_subsystem("wasm_plugins", HookState::Failed, err.to_string());
      },
   }
}

/// Performs a disk rescan and updates `shadowed` and `UI_SNAPSHOT` without
/// calling `plugins::apply_config`. Returns `(shadowed_changed, dt_changed,
/// ok)`.
pub(super) fn rescan_disk_no_apply(paths: &PhencordPaths) -> (bool, bool, bool) {
   let has_files = paths_have_wasm_file(paths);
   if !has_files && BRIDGE.get().is_none() {
      clear_ui_snapshot();
      health::set_subsystem(
         "wasm_plugins",
         HookState::Skipped,
         "no .wasm plugins found (0 engine bytes)",
      );
      log::info!(
         "wasm_plugins: reload complete (discovered=0, shadowed=0, overrides=0, active=0, rejected=0, engine_initialized=false)"
      );
      return (false, false, false);
   }

   let (shadowed_changed, dt_changed, scan_err) = {
      let mut st = bridge_lock().lock().unwrap_or_else(PoisonError::into_inner);
      if !has_files {
         st.host = None;
         st.last_rejected = 0;
         st.last_forbidden = 0;
         st.last_scan_rejected.clear();
         if let Some(backend) = st.backend.as_ref() {
            backend.set_paths(paths);
         }
         let changed = set_shadowed_snapshot(HashSet::new());
         st.publish_atomics();
         let (_, dt_changed) = st.refresh_ui_snapshot(&HashSet::new());
         (changed, dt_changed, None)
      } else {
         let builtin_dir = paths.builtin_plugins_dir();
         let (host, backend) = st.ensure_host();
         backend.set_paths(paths);
         match host.scan_dirs(&[&builtin_dir, &paths.plugins_dir]) {
            Ok(report) => {
               let (next_shadowed, forbidden) = collect_shadowed_and_count_forbidden(host);
               let rejected = report.rejected.len();
               let discovered = next_shadowed.len();
               st.last_rejected = rejected;
               st.last_forbidden = forbidden;
               st.last_scan_rejected = format_scan_rejections(&report.rejected);
               if discovered == 0 && rejected == 0 && forbidden == 0 {
                  st.host = None;
               }
               let changed = set_shadowed_snapshot(next_shadowed.clone());
               st.publish_atomics();
               let (_, dt_changed) = st.refresh_ui_snapshot(&next_shadowed);
               (changed, dt_changed, None)
            },
            Err(err) => {
               log::warn!("wasm_plugins: scan failed: {err}");
               st.publish_atomics();
               let shadowed = shadowed_ids_snapshot();
               let (_, dt_changed) = st.refresh_ui_snapshot(&shadowed);
               (false, dt_changed, Some(err.to_string()))
            },
         }
      }
   };

   v2_backend_policy::flush_deferred_policy_side_effects();
   if let Some(err) = scan_err {
      health::set_subsystem("wasm_plugins", HookState::Failed, err);
      return (false, dt_changed, false);
   }
   (shadowed_changed, dt_changed, true)
}

/// Scans `paths.plugins_dir`, updates shadow snapshots first, tears down
/// shadowed native plugins before enabling WASM counterparts, and refreshes
/// `plugin_bus` capabilities on any change.
///
/// Returns `true` when `crate::plugins::apply_config(cfg)` was already invoked.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn reload_from_disk(paths: &PhencordPaths, cfg: &PhencordConfig) -> bool {
   let (_, _, ok) = rescan_disk_no_apply(paths);
   if !ok {
      return false;
   }
   // Reconciles shadowed native plugins, runs `sync_config(cfg)` once, and
   // refreshes `plugin_bus` caps (including FakeNitro's message caps) without a
   // redundant second sync.
   crate::plugins::apply_config(cfg);
   true
}

/// Synchronizes enabled state, preloads KV stores off hot hooks, dispatches
/// `on_setting_changed`, and refreshes `UI_SNAPSHOT` and health.
pub(crate) fn sync_config(cfg: &PhencordConfig) {
   let (snap_changed, dt_changed) = sync_config_inner(cfg, next_config_gen(), true);
   let _ = (snap_changed, dt_changed);
}

/// Resolves an incoming worker config against `last_config_gen`, returning
/// `(effective_cfg, should_sync)`. Stale snapshots are rejected in favor of
/// the currently applied config.
pub(super) fn resolve_batch_config(
   incoming: Option<(u64, Arc<PhencordConfig>)>,
) -> (Option<(u64, Arc<PhencordConfig>)>, bool) {
   let Some(lock) = BRIDGE.get() else {
      let has_incoming = incoming.is_some();
      return (incoming, has_incoming);
   };
   let st = lock.lock().unwrap_or_else(PoisonError::into_inner);
   let current = {
      let cfg = st
         .config
         .read()
         .unwrap_or_else(PoisonError::into_inner)
         .clone();
      (st.last_config_gen, cfg)
   };
   match incoming {
      Some((gen, _)) if st.last_config_gen > 0 && gen < st.last_config_gen => {
         log::debug!(
            "wasm_plugins: ignoring stale config snapshot (gen={gen} < {})",
            st.last_config_gen
         );
         (Some(current), false)
      },
      Some(stamped) => (Some(stamped), true),
      None => (Some(current), false),
   }
}

pub(super) fn sync_config_inner(
   cfg: &PhencordConfig,
   cfg_gen: u64,
   allow_ui_refresh: bool,
) -> (bool, bool) {
   let Some(lock) = BRIDGE.get() else {
      return (false, false);
   };
   let (
      discovered,
      shadowed,
      overrides,
      active,
      rejected,
      engine_up,
      health_state,
      health_detail,
      snap_changed,
      dt_changed,
   ) = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      if cfg_gen > 0 && st.last_config_gen > 0 && cfg_gen < st.last_config_gen {
         return (false, false);
      }
      if cfg_gen > st.last_config_gen {
         st.last_config_gen = cfg_gen;
      }
      let prev_cfg = st.swap_config(cfg);
      let backend = st.backend.clone();

      if let Some(host) = st.host.as_mut() {
         let enabled = enabled_ids_for_host(host, cfg);
         let was_active: BTreeSet<String> = host
            .discovered_manifests()
            .into_iter()
            .filter(|m| host.is_active(&m.id))
            .map(|m| m.id.clone())
            .collect();
         let store_ids: BTreeSet<String> = host
            .discovered_manifests()
            .into_iter()
            .filter(|m| enabled.contains(&m.id) && m.needs.contains(&Grant::LocalStore))
            .map(|m| m.id.clone())
            .collect();
         if let Some(ref b) = backend {
            b.preload_stores(&store_ids, &was_active);
         }

         host.sync_enabled(&enabled);

         // Dispatch live setting updates to plugins that stayed active across
         // `sync_enabled`.
         let setting_defs: Vec<(String, Vec<SettingDef>)> = host
            .discovered_manifests()
            .into_iter()
            .filter(|m| was_active.contains(&m.id) && host.is_active(&m.id))
            .map(|m| (m.id.clone(), m.settings.clone()))
            .collect();
         for (id, defs) in setting_defs {
            let changes = settings_diff::diff_plugin_settings(&prev_cfg, cfg, &id, &defs);
            for (key, val) in changes {
               host.dispatch_setting_changed(&id, &key, &val);
            }
         }
      }
      let shadowed_set = shadowed_ids_snapshot();
      let prev_caps = active_hook_caps();
      st.publish_atomics();
      if active_hook_caps() != prev_caps {
         v2_backend_policy::mark_bus_sync_dirty();
      }
      let (snap_changed, dt_changed) = st.refresh_ui_snapshot(&shadowed_set);
      let (d, sh, a, r, e, hs, hd) = st.summary_and_health();
      let ov = st.host.as_ref().map_or(0, count_overrides);
      (d, sh, ov, a, r, e, hs, hd, snap_changed, dt_changed)
   };

   v2_backend_policy::flush_deferred_policy_side_effects();
   health::set_subsystem("wasm_plugins", health_state, health_detail);
   log::info!(
      "wasm_plugins: sync complete (discovered={discovered}, shadowed={shadowed}, overrides={overrides}, active={active}, rejected={rejected}, engine_initialized={engine_up})"
   );
   if allow_ui_refresh {
      if dt_changed {
         crate::ui_tap::request_theme_repaint();
      }
      if snap_changed {
         crate::native_input::schedule_ui_refresh();
      }
   }
   (snap_changed, dt_changed)
}

/// Clears circuit breakers for `ids` without swapping config or re-enabling
/// plugins; the batch's single trailing `sync_config_inner` decides desired
/// active state.
pub(super) fn reset_breakers_only(ids: &[String]) {
   let Some(lock) = BRIDGE.get() else {
      return;
   };
   {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      if let Some(host) = st.host.as_mut() {
         for id in ids {
            host.reset_plugin(id);
         }
      }
   }
   v2_backend_policy::flush_deferred_policy_side_effects();
}

/// Clears all WASM host state, shadow markers, UI snapshot, atomics, and voice
/// hooks between unit tests.
#[cfg(test)]
pub(crate) fn reset_for_tests() {
   drain_worker_for_tests();
   if let Some(lock) = BRIDGE.get() {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      st.host = None;
      st.backend = None;
      st.last_config_gen = 0;
      st.last_rejected = 0;
      st.last_forbidden = 0;
      st.last_scan_rejected.clear();
      st.last_state_revision = None;
      st.last_dynamic_theme_fp = 0;
      st.swap_config(&PhencordConfig::default());
   }
   clear_ui_snapshot();
   registry::reset_snapshots_for_tests();
   host_impl::reset_theme_notify_count_for_tests();
   voice_hooks::reset_for_tests();
   v2_timers::reset_for_tests();
   v2_policy_state::reset_for_tests();
   v2_policy_wave3::reset_for_tests();
   v2_backend_wave3::reset_for_tests();
   v2_backend_policy::reset_for_tests();
   expressions_bridge::reset_for_tests();
   v2_wave4_bridge::reset_for_tests();
   v2_open_profile::reset_for_tests();
   crate::wasm_v2_io::reset_for_tests();
   crate::actions::set_active_channel_tracking(false);
}

#[cfg(test)]
pub(super) fn current_config_for_tests() -> Arc<PhencordConfig> {
   BRIDGE
      .get()
      .map(|lock| {
         lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .config
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
      })
      .unwrap_or_else(|| Arc::new(PhencordConfig::default()))
}

#[cfg(test)]
pub(super) fn has_engine_for_tests() -> bool {
   BRIDGE
      .get()
      .map(|lock| {
         lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .host
            .as_ref()
            .is_some_and(WasmPluginHost::has_engine)
      })
      .unwrap_or(false)
}
