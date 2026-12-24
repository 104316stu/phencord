//! Loader bootstrap lifecycle: host process gating, sigscan caching, hook
//! installation, config application, and background update checks.

use std::{
   env,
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
};
use phencord_sigscan::{
   BinaryImage,
   SCAN_SCHEMA_VERSION,
   ScanReport,
   Tables,
   locate_all,
   read_sig_cache,
   write_sig_cache_atomic,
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
   key: Option<&str>,
   scan: impl FnOnce() -> ScanReport,
) -> ScanReport {
   let cache_path = key.map(|key| paths.sig_cache_path(key));
   if let Some(cached) = cache_path
      .as_deref()
      .and_then(|path| read_sig_cache(path, image))
   {
      log::info!(
         "sigscan: loaded cached signatures v{SCAN_SCHEMA_VERSION} for {}",
         key.unwrap_or_default()
      );
      return cached;
   }

   let t0 = Instant::now();
   let report = scan();
   log::info!(
      "sigscan: scanned {:.1} MiB ({} funcs) in {:.1} ms",
      report.text_size as f64 / (1024.0 * 1024.0),
      report.function_count,
      t0.elapsed().as_secs_f64() * 1000.0
   );

   // Without the function table the scan finds nothing worth keeping.
   if let Some(path) = cache_path.filter(|_| report.function_count > 0) {
      if let Err(e) = write_sig_cache_atomic(&path, &report) {
         log::warn!("sigscan: signatures not cached: {e:#}");
      }
   }
   report
}

/// Takes over the report that Phencord up to 0.3.3 stored, so that the first
/// start after its update needs no scan.
fn old_report_or_scan(paths: &PhencordPaths, image: &BinaryImage<'_>) -> ScanReport {
   let old = read_sig_cache(&paths.sig_cache_path(&image.old_sig_cache_key()), image);
   if old.is_some() {
      log::info!("sigscan: taking over the signatures an older Phencord cached");
   }
   old.unwrap_or_else(|| locate_all(image))
}

pub(crate) fn apply_all_user_config(paths: &PhencordPaths) {
   apply_all_user_config_scoped(paths, watcher::ReloadScope::ALL);
}

/// Applies the theme, fonts and backdrop once Discord runs.
///
/// `run_plugin_boot` applied everything about plugins before that. Doing it
/// again here would scan the `.wasm` files a second time and hold the bridge
/// lock while Discord draws its first frames.
pub(crate) fn apply_initial_user_config(paths: &PhencordPaths, booted: &PhencordConfig) {
   let edited = PhencordConfig::load_or_default(&paths.config_file).is_ok_and(|cfg| cfg != *booted);
   let scope = if edited {
      watcher::ReloadScope::ALL
   } else {
      watcher::ReloadScope::ASSETS
   };
   apply_all_user_config_scoped(paths, scope);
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
   !cfg.safe_mode && no_track_blocks_crash_reports(cfg)
}

pub(crate) fn no_track_blocks_crash_reports(cfg: &PhencordConfig) -> bool {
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
   logging::init_file_logger(&paths.log_file, false);

   let mut cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default();
   let safe_mode = boot_gate::is_safe_start(&mut cfg, &paths.config_file);

   // `phencord-bootstrap` adds the digest of the executable. Hashing 400 MiB
   // here would keep Discord from its `main()`.
   health::set_binary_info(None, safe_mode);

   // Apply Discord's crash-report env switch synchronously while
   // single-threaded, before Discord spawns background threads or
   // `phencord-bootstrap` starts.
   if !safe_mode {
      plugin_bus::telemetry::apply_crash_reports_at_boot(should_block_crash_reports_at_boot(&cfg));
   }

   log::info!(
      "phencord loader initialized (os={}, arch={}, safe_mode={safe_mode})",
      env::consts::OS,
      env::consts::ARCH,
   );

   // Phase 1: Live Mach-O/PE/ELF image parse + synchronous access-gate patch in
   // RAM. SAFETY: Inspects the running process's own main executable image
   // during loader init.
   let image = match unsafe { BinaryImage::current_process(Tables::Skip) } {
      Ok(img) => img,
      Err(e) => {
         log::error!("sigscan: failed to inspect current process image: {e}");
         health::set_subsystem("sigscan", HookState::Failed, e.to_string());
         return;
      },
   };
   let _ = crate::startup_timings::record_startup_timing("image:open");
   let base_live = image.base_va as usize;
   // Before the first hook, the key covers samples of the code.
   let sig_key = image.sig_cache_key();
   let report = load_or_scan_sigs(&paths, &image, Some(&sig_key), || {
      // SAFETY: As above.
      let with_tables = unsafe { BinaryImage::current_process(Tables::Read) };
      old_report_or_scan(&paths, with_tables.as_ref().unwrap_or(&image))
   });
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
         actions::init_profile_card(base_live, ph_sigs.wave3.profile_card_fn_rva);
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
   // SAFETY: `report.pages` was found in this image; Discord's `main()` waits.
   #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
   unsafe {
      let notify = report.actions.as_ref().ok().and_then(|a| a.app_notify_rva);
      crate::own_page::install(&image, &report.pages, notify);
   }
   if let Ok(menu_sigs) = &report.menus {
      // SAFETY: `base_live` and `menu_sigs` were verified against the live
      // Discord Phoenix image.
      unsafe { menus::init(base_live, menu_sigs) };
   }

   let _ = crate::startup_timings::record_startup_timing("hooks:done");

   // Zero-Wasmtime manifest pre-scan so shadowed native plugins never activate
   // at cold boot.
   crate::wasm_bridge::pre_scan_for_boot(&paths);
   let _ = crate::startup_timings::record_startup_timing("wasm:prescan");
   // SAFETY: `base_live` and `fn_sigs` were verified against the live Discord
   // Phoenix image.
   let _ = run_plugin_boot(&report, &cfg, |fn_sigs| unsafe {
      fakenitro::install(base_live, fn_sigs)
   });
   // Discord's `main()` waited until here.
   let _ = crate::startup_timings::record_startup_timing("plugins:boot_done");
   crate::startup_timings::log_startup_timings();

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

         apply_initial_user_config(&paths, &cfg);
         watcher::spawn_file_watcher(paths.clone());
         let _ = crate::startup_timings::record_startup_timing("bootstrap:ready");
         crate::startup_timings::log_startup_timings();

         // Slow file work nothing above waits for.
         self_update::cleanup_stale_update_artifacts(&paths);
         log::info!(
            "discord binary: sha256={}",
            self_update::running_binary_sha256(&paths)
               .as_deref()
               .unwrap_or("unknown")
         );

         // Background update check -> drives Discord-style interactive update
         // popup.
         if upd_cfg.auto_check {
            self_update::spawn_startup_update_check(paths, upd_cfg);
         }
      });
}

#[cfg(test)]
mod tests {
   use std::fs;

   use phencord_sigscan::{
      Arch,
      BinaryFormat,
      Section,
      image::PointerMode,
      prewarm_sig_cache,
   };
   use serde_json::json;

   use super::*;

   #[test]
   fn stored_signatures_replace_the_scan() {
      let root = env::temp_dir().join(format!("phencord-boot-sigs-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      let paths = PhencordPaths::from_root(root.clone());
      let code = [0u8; 64];
      let image = BinaryImage {
         format:          BinaryFormat::MachO,
         arch:            Arch::Arm64,
         base_va:         0x1_0000_0000,
         slide:           0,
         text:            Section {
            name:       "__text".to_owned(),
            va:         0x1_0000_4000,
            bytes:      &code,
            executable: true,
         },
         rodata:          Vec::new(),
         data:            Vec::new(),
         function_starts: vec![0x1_0000_4000],
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      let key = image.sig_cache_key();

      // A report of the installer, marked so that a scan would not return it.
      let mut stored = locate_all(&image);
      stored.function_count = 4242;
      assert!(prewarm_sig_cache(&paths, &image, &stored));
      let count = |key| {
         load_or_scan_sigs(&paths, &image, key, || old_report_or_scan(&paths, &image))
            .function_count
      };
      assert_eq!(count(Some(&key)), 4242);
      assert_eq!(count(None), 1);

      // One that cannot be used is scanned for and replaced.
      let path = paths.sig_cache_path(&key);
      stored.schema_version -= 1;
      write_sig_cache_atomic(&path, &stored).unwrap();
      assert_eq!(count(Some(&key)), 1);
      assert_eq!(read_sig_cache(&path, &image).unwrap().function_count, 1);

      // After an update from Phencord 0.3.3 only its report is there.
      let old_path = paths.sig_cache_path(&image.old_sig_cache_key());
      stored.schema_version += 1;
      write_sig_cache_atomic(&old_path, &stored).unwrap();
      fs::remove_file(&path).unwrap();
      assert_eq!(count(Some(&key)), 4242);
      assert_eq!(read_sig_cache(&path, &image).unwrap().function_count, 4242);

      // The table could not be read. The next start tries again.
      fs::remove_file(&path).unwrap();
      let without_table = BinaryImage {
         function_starts: Vec::new(),
         ..image
      };
      let scan = || locate_all(&without_table);
      load_or_scan_sigs(&paths, &without_table, Some(&key), scan);
      assert!(!path.exists());

      let _ = fs::remove_dir_all(&root);
   }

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
