//! Loader bootstrap lifecycle: host process gating, sigscan caching, hook
//! installation, config application, and background update checks.

use std::{
   env,
   fs,
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU32,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_common::{
   BackdropConfig,
   PhencordConfig,
   PhencordPaths,
   health::{
      self,
      HookState,
   },
   logging,
   paths::file_sha256,
};
use phencord_sigscan::{
   BinaryImage,
   SCAN_SCHEMA_VERSION,
   ScanReport,
   locate_all,
};
use phencord_themes::ThemeEngine;

use crate::{
   actions,
   boot_gate,
   fakenitro,
   gpui,
   menus,
   native_input,
   plugin_bus,
   plugins,
   rest_intercept,
   self_update,
   settings,
   theme_hook,
   watcher,
};

static BOOTSTRAPPED: AtomicBool = AtomicBool::new(false);
static EFFECTIVE_BG_ENABLED: AtomicBool = AtomicBool::new(false);
static EFFECTIVE_BG_OPACITY_BITS: AtomicU32 = AtomicU32::new(0x3F80_0000);
static BACKDROP_SYNC_LOCK: Mutex<()> = Mutex::new(());
static LAST_BACKDROP_STATE: Mutex<Option<(PhencordPaths, BackdropConfig, Option<BackdropConfig>)>> =
   Mutex::new(None);
static APPLY_USER_CONFIG_LOCK: Mutex<()> = Mutex::new(());

/// Serializes backdrop drawn/config state into `ThemeEngine`, `theme_hook`, and
/// health status so concurrent config reloads and async backdrop callbacks
/// never publish stale transparency.
fn sync_backdrop_theme_state(refresh_ui: bool) {
   {
      let _guard = BACKDROP_SYNC_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let enabled = EFFECTIVE_BG_ENABLED.load(Ordering::Acquire);
      let opacity = f32::from_bits(EFFECTIVE_BG_OPACITY_BITS.load(Ordering::Acquire));
      let drawn = phencord_backdrop::is_drawn();
      let active_transparent = enabled && drawn;
      ThemeEngine::global().set_backdrop_drawn(active_transparent);
      theme_hook::notify_config_changed(active_transparent, opacity);
      let (state, detail) = if enabled {
         (HookState::Active, format!("enabled (drawn={drawn})"))
      } else {
         (HookState::Skipped, "disabled in config".to_owned())
      };
      health::set_subsystem("backdrop", state, detail);
   }
   if refresh_ui {
      native_input::schedule_ui_refresh();
   }
}

/// Re-notifies `theme_hook` using the last merged config + live backdrop drawn
/// state so lightweight plugin setting edits do not clobber `--phencord-bg-*`
/// transparency.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn notify_effective_backdrop_to_theme_hook() {
   let _guard = BACKDROP_SYNC_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let enabled = EFFECTIVE_BG_ENABLED.load(Ordering::Acquire);
   let opacity = f32::from_bits(EFFECTIVE_BG_OPACITY_BITS.load(Ordering::Acquire));
   let drawn = phencord_backdrop::is_drawn();
   theme_hook::notify_config_changed(enabled && drawn, opacity);
}

fn on_backdrop_drawn_changed(_drawn: bool) {
   sync_backdrop_theme_state(true);
}

/// Runs the plugin bootstrap sequence: publishes `report`, configures and
/// installs or skips `FakeNitro` (updating health), and lazily activates all
/// enabled working native plugins.
pub(crate) fn run_plugin_boot<F>(
   report: &ScanReport,
   cfg: &PhencordConfig,
   install_fakenitro: F,
) -> plugins::BootSummary
where
   F: FnOnce(&phencord_sigscan::FakeNitroSigs) -> Result<String, String>,
{
   plugins::set_runtime_scan(report);
   fakenitro::apply_config(&cfg.fake_nitro);

   let fakenitro_installed = if !cfg.fake_nitro.enabled {
      log::info!(
         "fakenitro: disabled in config — skipping native hook installation (0 hooks attached)"
      );
      health::set_subsystem(
         "fakenitro",
         HookState::Skipped,
         "disabled in config (0 hooks)",
      );
      false
   } else if let Some(fn_sigs) = report
      .fake_nitro
      .as_ref()
      .ok()
      .filter(|_| plugins::fakenitro_should_install(cfg))
   {
      match install_fakenitro(fn_sigs) {
         Ok(summary) => {
            health::set_subsystem("fakenitro", HookState::Active, summary);
            true
         },
         Err(e) => {
            log::warn!("fakenitro: hook install failed: {e}");
            health::set_subsystem("fakenitro", HookState::Failed, e);
            false
         },
      }
   } else {
      let reason = match &report.fake_nitro {
         Err(e) => e.clone(),
         Ok(_) => {
            plugins::plugin_support(plugins::FAKENITRO_SPEC.id)
               .unavailable_reason()
               .unwrap_or("Nitro capability hooks not found")
               .to_owned()
         },
      };
      log::warn!("fakenitro: {reason}");
      health::set_subsystem("fakenitro", HookState::Failed, reason);
      false
   };

   // Runs after FakeNitro installation so boot bus caps and active count
   // reflect install state.
   plugins::init_at_boot_with_fakenitro(cfg, fakenitro_installed)
}

fn load_or_scan_sigs(
   paths: &PhencordPaths,
   image: &BinaryImage<'_>,
   sha: Option<&str>,
) -> ScanReport {
   if let Some(sha) = sha {
      let cache_path = paths.sig_cache_path(sha);
      if let Ok(raw) = fs::read_to_string(&cache_path) {
         if let Ok(cached) = serde_json::from_str::<ScanReport>(&raw) {
            if cached.schema_version == SCAN_SCHEMA_VERSION
               && cached.format == image.format
               && cached.arch == image.arch
            {
               log::info!("sigscan: loaded cached signatures v{SCAN_SCHEMA_VERSION} for {sha}");
               return cached;
            }
            log::info!(
               "sigscan: cached schema/target mismatch (v{}, {:?}/{:?}) != (v{SCAN_SCHEMA_VERSION}, {:?}/{:?}), rescanning",
               cached.schema_version,
               cached.format,
               cached.arch,
               image.format,
               image.arch,
            );
         }
      }
   }

   let t0 = Instant::now();
   let report = locate_all(image);
   log::info!(
      "sigscan: scanned {:.1} MiB ({} funcs) in {:.1} ms",
      report.text_size as f64 / (1024.0 * 1024.0),
      report.function_count,
      t0.elapsed().as_secs_f64() * 1000.0
   );

   if let Some(sha) = sha {
      let cache_path = paths.sig_cache_path(sha);
      if let Ok(json) = serde_json::to_string_pretty(&report) {
         let tmp_path = cache_path.with_extension(format!("json.tmp.{}", std::process::id()));
         if fs::write(&tmp_path, json).is_ok() && fs::rename(&tmp_path, &cache_path).is_err() {
            let _ = fs::remove_file(&tmp_path);
         }
      }
   }
   report
}

pub(crate) fn apply_all_user_config(paths: &PhencordPaths) {
   apply_all_user_config_scoped(paths, watcher::ReloadScope::ALL);
}

/// Applies user configuration changes limited to `scope`.
///
/// Theme and QuickCSS edits (`ASSETS` only) skip native plugin reconciliation
/// and never rescan `.wasm` files; `PLUGINS` and `CONFIG` route WASM work
/// asynchronously through `phencord-wasm-worker`.
pub(crate) fn apply_all_user_config_scoped(paths: &PhencordPaths, scope: watcher::ReloadScope) {
   if scope.is_empty() {
      return;
   }
   let _apply_cfg_guard = APPLY_USER_CONFIG_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   gpui::invalidate_ui_caches();
   let load_gen = crate::wasm_bridge::next_config_gen();
   let cfg = match PhencordConfig::load_or_default(&paths.config_file) {
      Ok(c) => c,
      Err(e) => {
         log::error!("config: reload failed: {e}");
         return;
      },
   };

   if scope.contains(watcher::ReloadScope::CONFIG) {
      fakenitro::apply_config(&cfg.fake_nitro);
      plugins::apply_native_config(&cfg);
   }

   let cfg_arc = std::sync::Arc::new(cfg);
   if scope.contains(watcher::ReloadScope::PLUGINS) {
      crate::wasm_bridge::enqueue_rescan(
         paths.clone(),
         Some((load_gen, std::sync::Arc::clone(&cfg_arc))),
      );
   } else if scope.contains(watcher::ReloadScope::CONFIG) {
      crate::wasm_bridge::enqueue_sync_config(load_gen, std::sync::Arc::clone(&cfg_arc));
   }

   if scope.contains(watcher::ReloadScope::CONFIG) || scope.contains(watcher::ReloadScope::ASSETS) {
      if let Err(e) = ThemeEngine::global().reload_from_config(paths, &cfg_arc) {
         log::error!("themes: reload failed: {e}");
      }
      crate::ui_tap::sync_theme();
      let _fonts_changed = crate::theme_fonts::sync(paths);
      apply_backdrop_for_active_mode(paths, &cfg_arc.backdrop, false, true);
      crate::ui_tap::request_theme_repaint();
   }
}

/// Re-evaluates `--phencord-bg-*` overrides for the active Dark/Light mode
/// after Discord switches appearance mode, applying changes only when the
/// merged backdrop config differs from the last applied one.
pub(crate) fn reapply_backdrop_for_active_mode() {
   let snapshot = {
      let guard = LAST_BACKDROP_STATE
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      guard.as_ref().map(|(p, base, _)| (p.clone(), base.clone()))
   };
   if let Some((paths, base_bg)) = snapshot {
      if crate::theme_fonts::sync(&paths) {
         crate::ui_tap::request_theme_repaint();
      }
      apply_backdrop_for_active_mode(&paths, &base_bg, true, false);
   }
}

fn apply_backdrop_for_active_mode(
   paths: &PhencordPaths,
   base_bg: &BackdropConfig,
   refresh_ui: bool,
   force_apply: bool,
) {
   // Merge active-mode `--phencord-bg-*` overrides with explicit `config.json`
   // backdrop settings.
   let mut effective_bg = base_bg.clone();
   if let Some(bg) = ThemeEngine::global().active_backdrop() {
      if effective_bg.image.is_none() {
         if let Some(ref img) = bg.image {
            let trimmed = img.trim();
            if !trimmed.is_empty() && paths.resolve_contained(trimmed).is_some() {
               effective_bg.image = Some(trimmed.to_owned());
               effective_bg.enabled = true;
            } else if !trimmed.is_empty() {
               log::warn!(
                  "backdrop: ignored theme --phencord-bg-image outside Phencord root: {trimmed}"
               );
            }
         }
      }
      if let Some(blur) = bg.blur {
         if effective_bg.blur == 0.0 {
            effective_bg.blur = blur;
         }
      }
      if let Some(dim) = bg.dim {
         effective_bg.dim = dim;
      }
      if let Some(op) = bg.opacity {
         effective_bg.surface_opacity = op;
      }
      if let Some(fit) = bg.fit {
         effective_bg.fit = fit;
      }
   }

   {
      let mut state = LAST_BACKDROP_STATE
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let unchanged = !force_apply
         && state
            .as_ref()
            .and_then(|(_, _, last)| last.as_ref())
            .is_some_and(|last| last == &effective_bg);
      *state = Some((paths.clone(), base_bg.clone(), Some(effective_bg.clone())));
      if unchanged {
         return;
      }
   }

   {
      let _guard = BACKDROP_SYNC_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      EFFECTIVE_BG_ENABLED.store(effective_bg.enabled, Ordering::Release);
      EFFECTIVE_BG_OPACITY_BITS.store(effective_bg.surface_opacity.to_bits(), Ordering::Release);
   }
   match phencord_backdrop::apply(paths, &effective_bg) {
      Ok(()) => sync_backdrop_theme_state(refresh_ui),
      Err(e) => {
         log::warn!("backdrop: apply failed: {e}");
         let _guard = BACKDROP_SYNC_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
         EFFECTIVE_BG_ENABLED.store(false, Ordering::Release);
         ThemeEngine::global().set_backdrop_drawn(false);
         theme_hook::notify_config_changed(false, effective_bg.surface_opacity);
         health::set_subsystem("backdrop", HookState::Failed, e.to_string());
      },
   }
}

/// Evaluates synchronously at boot whether `DISCORD_DESKTOP_CRASH_REPORTS=0`
/// should be applied before Discord spawns background threads.
pub(crate) fn should_block_crash_reports_at_boot(cfg: &PhencordConfig) -> bool {
   if cfg.safe_mode {
      return false;
   }
   let no_track_enabled = std::iter::once("noTrack")
      .chain(plugins::legacy_aliases("noTrack").iter().copied())
      .find_map(|id| cfg.plugins.get(id).copied())
      .unwrap_or(true);
   if !no_track_enabled {
      return false;
   }
   !cfg.plugin_setting_bool("noTrack", "enableSentry", false)
}

pub(crate) fn bootstrap_entry() {
   if !boot_gate::is_host_process() {
      return;
   }
   if BOOTSTRAPPED.swap(true, Ordering::AcqRel) {
      return;
   }
   let _ = crate::startup_timings::record_startup_timing("loader:entry");

   let Ok(paths) = PhencordPaths::resolve() else {
      return;
   };
   let _ = paths.ensure_dirs();
   self_update::cleanup_stale_update_artifacts(&paths);
   logging::init_file_logger(&paths.log_file, false);

   let mut cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default();
   let safe_mode = boot_gate::is_safe_start(&mut cfg, &paths.config_file);

   let exe_sha = env::current_exe().ok().and_then(|p| file_sha256(&p).ok());
   let _ = crate::startup_timings::record_startup_timing("exe_hash:done");
   health::set_binary_info(exe_sha.clone(), safe_mode);

   // Apply Discord's crash-report env switch synchronously while
   // single-threaded, before Discord spawns background threads or
   // `phencord-bootstrap` starts.
   if !safe_mode {
      plugin_bus::telemetry::apply_crash_reports_at_boot(should_block_crash_reports_at_boot(&cfg));
   }

   log::info!(
      "phencord loader initialized (os={}, arch={}, safe_mode={}, sha={})",
      env::consts::OS,
      env::consts::ARCH,
      safe_mode,
      exe_sha.as_deref().unwrap_or("unknown")
   );

   // Phase 1: Live Mach-O/PE/ELF image parse + synchronous access-gate patch in
   // RAM. SAFETY: Inspects the running process's own main executable image
   // during loader init.
   let image = match unsafe { BinaryImage::current_process() } {
      Ok(img) => img,
      Err(e) => {
         log::error!("sigscan: failed to inspect current process image: {e}");
         health::set_subsystem("sigscan", HookState::Failed, e.to_string());
         return;
      },
   };
   let base_live = image.base_va as usize;
   let report = load_or_scan_sigs(&paths, &image, exe_sha.as_deref());
   let _ = crate::startup_timings::record_startup_timing("sigscan:done");
   health::set_subsystem(
      "sigscan",
      HookState::Active,
      format!(
         "{:?}/{:?}, {} funcs",
         report.format, report.arch, report.function_count
      ),
   );

   match &report.access_gate {
      Ok(gate) => {
         let mut patched = 0usize;
         for &rva in &gate.evaluator_rvas {
            let addr = image.rva_to_live(rva);
            // SAFETY: `addr` is a validated access-gate evaluator entry in the
            // live image.
            match unsafe { phencord_hook::patch_return_true(addr) } {
               Ok(_) => patched += 1,
               Err(e) => log::error!("access_gate: failed to patch {rva:#x} ({addr:#x}): {e}"),
            }
         }
         health::set_subsystem(
            "access_gate",
            if patched == gate.evaluator_rvas.len() {
               HookState::Active
            } else {
               HookState::Failed
            },
            format!("{patched}/{} evaluators patched", gate.evaluator_rvas.len()),
         );
         log::info!(
            "access_gate: patched {patched}/{} evaluators in RAM",
            gate.evaluator_rvas.len()
         );
      },
      Err(e) => {
         log::warn!("access_gate: {e}");
         health::set_subsystem("access_gate", HookState::Failed, e.clone());
      },
   }
   let _ = crate::startup_timings::record_startup_timing("access_gate:done");

   if safe_mode {
      log::info!("safe mode active - skipping themes, backdrop, plugins, and settings UI");
      health::set_subsystem("settings", HookState::Skipped, "safe mode");
      health::set_subsystem("mana_theme", HookState::Skipped, "safe mode");
      health::set_subsystem("fakenitro", HookState::Skipped, "safe mode");
      health::set_subsystem("backdrop", HookState::Skipped, "safe mode");
      health::set_subsystem("wasm_plugins", HookState::Skipped, "safe mode");
      return;
   }

   // Phase 2 (synchronous, before Discord spawns UI threads): install native
   // User Settings & live ManaTheme hooks.
   match &report.settings {
      // SAFETY: `base_live`, `s`, and `report.gpui` were verified against the
      // live image.
      Ok(s) => {
         match unsafe { settings::install(base_live, s, report.gpui.as_ref().ok()) } {
            Ok(summary) => health::set_subsystem("settings", HookState::Active, summary),
            Err(e) => {
               log::warn!("settings: hook install failed: {e}");
               health::set_subsystem("settings", HookState::Failed, e);
            },
         }
      },
      Err(e) => {
         log::warn!("settings: {e}");
         health::set_subsystem("settings", HookState::Failed, e.clone());
      },
   }

   match &report.mana_theme {
      // SAFETY: `base_live` and `m` were verified against the live Discord
      // Phoenix image.
      Ok(m) => {
         match unsafe { theme_hook::install(base_live, m) } {
            Ok(summary) => health::set_subsystem("mana_theme", HookState::Active, summary),
            Err(e) => {
               log::warn!("mana_theme: hook install failed: {e}");
               health::set_subsystem("mana_theme", HookState::Failed, e);
            },
         }
      },
      Err(e) => {
         log::warn!("mana_theme: {e}");
         health::set_subsystem("mana_theme", HookState::Failed, e.clone());
      },
   }
   let _ = crate::startup_timings::record_startup_timing("settings_theme:hooked");

   // Record shared message JSON pipeline & native plugin RVAs WITHOUT attaching
   // any hooks yet (strictly lazy).
   if let Ok(fn_sigs) = &report.fake_nitro {
      // SAFETY: `base_live` and `fn_sigs` were verified against the live
      // Discord Phoenix process image.
      unsafe { plugin_bus::init(base_live, fn_sigs) };
   }
   if let Ok(gpui_sigs) = &report.gpui {
      if let Some(tap) = &gpui_sigs.ui_tap {
         // SAFETY: `tap.alloc_rva` and `tap.dealloc_rva` are Discord's verified
         // `__rust_alloc`/`__rust_dealloc`.
         unsafe {
            plugin_bus::set_discord_allocator(
               base_live.wrapping_add(tap.alloc_rva as usize),
               base_live.wrapping_add(tap.dealloc_rva as usize),
            );
         }
      }
      if let Some(ref p2) = gpui_sigs.theme_p2 {
         if let Some(id_stack_off) = gpui_sigs
            .ui_tap
            .as_ref()
            .and_then(|t| t.window_id_stack_off)
         {
            crate::theme_paint::init(base_live, &p2.paint, id_stack_off);
         }
         if let (Some(ref node), Some(ref tap)) = (&p2.node, &gpui_sigs.ui_tap) {
            crate::theme_node::init(base_live, node, tap, gpui_sigs.style);
         }
         crate::theme_fonts::init(base_live, &p2.fonts);
      }
   }
   if let Ok(ph_sigs) = &report.plugin_hooks {
      // SAFETY: `base_live` and `ph_sigs` were verified against the live
      // Discord Phoenix process image.
      unsafe {
         plugin_bus::init_plugin_hooks(base_live, ph_sigs);
         actions::init_profile(
            base_live,
            ph_sigs.wave3.open_user_profile_rva,
            ph_sigs.wave3.open_user_profile_drop_rva,
         );
         actions::init_wave4(base_live, &ph_sigs.wave3);
      }
      crate::open_in_app::init(base_live, ph_sigs);
      crate::system_badge::init(base_live, ph_sigs);
   }
   if let Ok(act_sigs) = &report.actions {
      // SAFETY: `base_live` and `act_sigs` were verified against the live
      // Discord Phoenix process image.
      unsafe { actions::init(base_live, act_sigs) };
      rest_intercept::init(base_live, &act_sigs.rest);
   }
   if let Ok(menu_sigs) = &report.menus {
      // SAFETY: `base_live` and `menu_sigs` were verified against the live
      // Discord Phoenix image.
      unsafe { menus::init(base_live, menu_sigs) };
   }

   // Zero-Wasmtime manifest pre-scan so shadowed native plugins never activate
   // at cold boot.
   crate::wasm_bridge::pre_scan_for_boot(&paths);
   // SAFETY: `base_live` and `fn_sigs` were verified against the live Discord
   // Phoenix image.
   let _ = run_plugin_boot(&report, &cfg, |fn_sigs| unsafe {
      fakenitro::install(base_live, fn_sigs)
   });
   let _ = crate::startup_timings::record_startup_timing("plugins:boot_done");

   // Defer UI/runtime startup to a background thread so dyld/OS loader returns
   // immediately.
   let gw_sigs = report.gateway.clone();
   let upd_cfg = cfg.updates.clone();
   let _ = std::thread::Builder::new()
      .name("phencord-bootstrap".to_owned())
      .spawn(move || {
         // Brief wait so Discord's main() initializes NSApplication / GPUI
         // cleanly.
         std::thread::sleep(Duration::from_millis(400));

         native_input::install();
         phencord_backdrop::set_drawn_callback(on_backdrop_drawn_changed);

         match &gw_sigs {
            Ok(gw) => {
               health::set_subsystem(
                  "gateway",
                  HookState::Active,
                  format!(
                     "{} adopt, {} dispatch anchors located",
                     gw.socket_adopt_rvas.len(),
                     gw.dispatch_observer_rvas.len()
                  ),
               )
            },
            Err(e) => health::set_subsystem("gateway", HookState::Failed, e.clone()),
         }

         apply_all_user_config(&paths);
         watcher::spawn_file_watcher(paths.clone());
         let _ = crate::startup_timings::record_startup_timing("bootstrap:ready");

         // Background update check -> drives Discord-style interactive update
         // popup.
         if upd_cfg.auto_check {
            self_update::spawn_startup_update_check(paths, upd_cfg);
         }
      });
}

#[cfg(test)]
mod tests {
   use serde_json::json;

   use super::*;

   #[test]
   fn should_block_crash_reports_at_boot_respects_defaults_aliases_sentry_and_safe_mode() {
      // Default config (`no-telemetry: true`, `enableSentry` unset) blocks.
      assert!(should_block_crash_reports_at_boot(
         &PhencordConfig::default()
      ));

      // Missing plugin entry honors `default_enabled = true`.
      let mut empty = PhencordConfig::default();
      empty.plugins.clear();
      assert!(should_block_crash_reports_at_boot(&empty));

      // Canonical `noTrack: false` wins over legacy true aliases.
      let mut canonical_off = PhencordConfig::default();
      canonical_off.plugins.insert("noTrack".to_owned(), false);
      canonical_off
         .plugins
         .insert("_core/noTrack".to_owned(), true);
      canonical_off
         .plugins
         .insert("no-telemetry".to_owned(), true);
      assert!(!should_block_crash_reports_at_boot(&canonical_off));

      // Legacy `_core/noTrack: false` wins over default `no-telemetry: true`.
      let mut legacy_core_off = PhencordConfig::default();
      legacy_core_off
         .plugins
         .insert("_core/noTrack".to_owned(), false);
      assert!(!should_block_crash_reports_at_boot(&legacy_core_off));

      // Legacy `no-telemetry: false` disables crash-report blocking when others
      // are absent.
      let mut legacy_telemetry_off = PhencordConfig::default();
      legacy_telemetry_off.plugins.clear();
      legacy_telemetry_off
         .plugins
         .insert("no-telemetry".to_owned(), false);
      assert!(!should_block_crash_reports_at_boot(&legacy_telemetry_off));

      // Explicit `enableSentry: true` (canonical or legacy) allows crash
      // reports.
      for id in ["noTrack", "_core/noTrack", "no-telemetry"] {
         let mut cfg = PhencordConfig::default();
         cfg.set_plugin_setting(id, "enableSentry", json!(true));
         assert!(
            !should_block_crash_reports_at_boot(&cfg),
            "enableSentry=true under {id} must allow crash reports"
         );
      }

      // Canonical `enableSentry: false` overrides legacy `_core/noTrack: true`.
      let mut canonical_sentry_off = PhencordConfig::default();
      canonical_sentry_off.set_plugin_setting("_core/noTrack", "enableSentry", json!(true));
      canonical_sentry_off.set_plugin_setting("noTrack", "enableSentry", json!(false));
      assert!(should_block_crash_reports_at_boot(&canonical_sentry_off));

      // Safe mode never blocks crash reports.
      let safe_cfg = PhencordConfig {
         safe_mode: true,
         ..PhencordConfig::default()
      };
      assert!(!should_block_crash_reports_at_boot(&safe_cfg));
   }
}
