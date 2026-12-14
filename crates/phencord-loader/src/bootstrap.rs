//! Loader bootstrap lifecycle: host process gating, sigscan caching, hook installation,
//! config application, and background update checks.

use std::env;
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use phencord_common::health::{self, HookState};
use phencord_common::paths::file_sha256;
use phencord_common::{logging, PhencordConfig, PhencordPaths};
use phencord_runtime::PluginRuntime;
use phencord_sigscan::{locate_all, BinaryImage, ScanReport, SCAN_SCHEMA_VERSION};
use phencord_themes::ThemeEngine;
use phencord_updater::{
    check_release, compute_banner, set_banner, UpdateChannel, UpdateKind, CURRENT_VERSION,
};

use crate::{
    boot_gate, fakenitro, gpui, native_input, plugin_bus, plugins, settings, theme_hook, watcher,
};

static BOOTSTRAPPED: AtomicBool = AtomicBool::new(false);
static EFFECTIVE_BG_ENABLED: AtomicBool = AtomicBool::new(false);
static EFFECTIVE_BG_OPACITY_BITS: AtomicU32 = AtomicU32::new(0x3f80_0000);
static BACKDROP_SYNC_LOCK: Mutex<()> = Mutex::new(());

/// Serializes backdrop drawn/config state into `ThemeEngine`, `theme_hook`, and health status
/// so concurrent config reloads and async backdrop callbacks never publish stale transparency.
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
        health::set_subsystem(
            "backdrop",
            if enabled {
                HookState::Active
            } else {
                HookState::Skipped
            },
            if enabled {
                format!("enabled (drawn={drawn})")
            } else {
                "disabled in config".to_owned()
            },
        );
    }
    if refresh_ui {
        native_input::schedule_ui_refresh();
    }
}

/// Re-notifies `theme_hook` using the last merged config + live backdrop drawn state so
/// lightweight plugin setting edits do not clobber `--phencord-bg-*` transparency.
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

/// Publishes `report` for runtime per-platform/scan availability checks and decides whether
/// `FakeNitro` should install its native hooks for `cfg`.
pub(crate) fn prepare_plugin_boot(report: &ScanReport, cfg: &PhencordConfig) -> bool {
    plugins::set_runtime_scan(report);
    plugins::fakenitro_should_install(cfg)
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
                    log::info!(
                        "sigscan: loaded cached signatures v{SCAN_SCHEMA_VERSION} for {sha}"
                    );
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
    gpui::invalidate_ui_caches();
    let cfg = match PhencordConfig::load_or_default(&paths.config_file) {
        Ok(c) => c,
        Err(e) => {
            log::error!("config: reload failed: {e}");
            return;
        }
    };

    fakenitro::apply_config(&cfg.fake_nitro);
    plugins::apply_config(&cfg);

    let parsed_theme = match ThemeEngine::global().reload_from_config(paths, &cfg) {
        Ok(t) => t,
        Err(e) => {
            log::error!("themes: reload failed: {e}");
            None
        }
    };

    // Merge theme `--phencord-bg-*` overrides with explicit `config.json` backdrop settings.
    let mut effective_bg = cfg.backdrop.clone();
    if let Some(ref t) = parsed_theme {
        if effective_bg.image.is_none() {
            if let Some(ref img) = t.backdrop.image {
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
        if let Some(blur) = t.backdrop.blur {
            if effective_bg.blur == 0.0 {
                effective_bg.blur = blur;
            }
        }
        if let Some(dim) = t.backdrop.dim {
            effective_bg.dim = dim;
        }
        if let Some(op) = t.backdrop.opacity {
            effective_bg.surface_opacity = op;
        }
        if let Some(fit) = t.backdrop.fit {
            effective_bg.fit = fit;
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
        Ok(()) => sync_backdrop_theme_state(false),
        Err(e) => {
            log::warn!("backdrop: apply failed: {e}");
            let _guard = BACKDROP_SYNC_LOCK
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            EFFECTIVE_BG_ENABLED.store(false, Ordering::Release);
            ThemeEngine::global().set_backdrop_drawn(false);
            theme_hook::notify_config_changed(false, effective_bg.surface_opacity);
            health::set_subsystem("backdrop", HookState::Failed, e.to_string());
        }
    }

    match PluginRuntime::global().reload_from_disk(paths, &cfg) {
        Ok(statuses) => {
            let loaded = statuses.iter().filter(|s| s.loaded).count();
            let failed = statuses.iter().filter(|s| s.last_error.is_some()).count();
            health::set_subsystem(
                "runtime",
                if failed > 0 && loaded == 0 {
                    HookState::Failed
                } else {
                    HookState::Active
                },
                format!("{loaded} loaded, {failed} error(s), {} total", statuses.len()),
            );
        }
        Err(e) => {
            log::error!("runtime: reload failed: {e}");
            health::set_subsystem("runtime", HookState::Failed, e.to_string());
        }
    }
}

pub(crate) fn bootstrap_entry() {
    if !boot_gate::is_host_process() {
        return;
    }
    if BOOTSTRAPPED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = plugins::permissions_rpc_dev::record_startup_timing("loader:entry");

    let Ok(paths) = PhencordPaths::resolve() else {
        return;
    };
    let _ = paths.ensure_dirs();
    logging::init_file_logger(&paths.log_file, false);

    let mut cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default();
    let safe_mode = boot_gate::is_safe_start(&mut cfg, &paths.config_file);

    let exe_sha = env::current_exe()
        .ok()
        .and_then(|p| file_sha256(&p).ok());
    let _ = plugins::permissions_rpc_dev::record_startup_timing("exe_hash:done");
    health::set_binary_info(exe_sha.clone(), safe_mode);

    log::info!(
        "phencord loader initialized (os={}, arch={}, safe_mode={}, sha={})",
        env::consts::OS,
        env::consts::ARCH,
        safe_mode,
        exe_sha.as_deref().unwrap_or("unknown")
    );

    // Phase 1: Live Mach-O/PE/ELF image parse + synchronous access-gate patch in RAM.
    // SAFETY: Inspects the running process's own main executable image during loader init.
    let image = match unsafe { BinaryImage::current_process() } {
        Ok(img) => img,
        Err(e) => {
            log::error!("sigscan: failed to inspect current process image: {e}");
            health::set_subsystem("sigscan", HookState::Failed, e.to_string());
            return;
        }
    };
    let base_live = image.base_va as usize;
    let report = load_or_scan_sigs(&paths, &image, exe_sha.as_deref());
    let install_fakenitro = prepare_plugin_boot(&report, &cfg);
    let _ = plugins::permissions_rpc_dev::record_startup_timing("sigscan:done");
    health::set_subsystem(
        "sigscan",
        HookState::Active,
        format!("{:?}/{:?}, {} funcs", report.format, report.arch, report.function_count),
    );

    match &report.access_gate {
        Ok(gate) => {
            let mut patched = 0usize;
            for &rva in &gate.evaluator_rvas {
                let addr = image.rva_to_live(rva);
                // SAFETY: `addr` is a validated access-gate evaluator entry in the live image.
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
        }
        Err(e) => {
            log::warn!("access_gate: {e}");
            health::set_subsystem("access_gate", HookState::Failed, e.clone());
        }
    }
    let _ = plugins::permissions_rpc_dev::record_startup_timing("access_gate:done");

    if safe_mode {
        log::info!("safe mode active - skipping themes, backdrop, plugins, and settings UI");
        health::set_subsystem("settings", HookState::Skipped, "safe mode");
        health::set_subsystem("mana_theme", HookState::Skipped, "safe mode");
        health::set_subsystem("fakenitro", HookState::Skipped, "safe mode");
        health::set_subsystem("backdrop", HookState::Skipped, "safe mode");
        health::set_subsystem("runtime", HookState::Skipped, "safe mode");
        return;
    }

    // Phase 2 (synchronous, before Discord spawns UI threads): install native User Settings & live ManaTheme hooks.
    match &report.settings {
        // SAFETY: `base_live`, `s`, and `report.gpui` were verified against the live image.
        Ok(s) => match unsafe { settings::install(base_live, s, report.gpui.as_ref().ok()) } {
            Ok(summary) => health::set_subsystem("settings", HookState::Active, summary),
            Err(e) => {
                log::warn!("settings: hook install failed: {e}");
                health::set_subsystem("settings", HookState::Failed, e);
            }
        },
        Err(e) => {
            log::warn!("settings: {e}");
            health::set_subsystem("settings", HookState::Failed, e.clone());
        }
    }

    match &report.mana_theme {
        // SAFETY: `base_live` and `m` were verified against the live Discord Phoenix image.
        Ok(m) => match unsafe { theme_hook::install(base_live, m) } {
            Ok(summary) => health::set_subsystem("mana_theme", HookState::Active, summary),
            Err(e) => {
                log::warn!("mana_theme: hook install failed: {e}");
                health::set_subsystem("mana_theme", HookState::Failed, e);
            }
        },
        Err(e) => {
            log::warn!("mana_theme: {e}");
            health::set_subsystem("mana_theme", HookState::Failed, e.clone());
        }
    }
    let _ = plugins::permissions_rpc_dev::record_startup_timing("settings_theme:hooked");

    // Record shared message JSON pipeline & native plugin RVAs WITHOUT attaching any hooks yet (strictly lazy).
    if let Ok(fn_sigs) = &report.fake_nitro {
        // SAFETY: `base_live` and `fn_sigs` were verified against the live Discord Phoenix process image.
        unsafe { plugin_bus::init(base_live, fn_sigs) };
    }
    if let Ok(ph_sigs) = &report.plugin_hooks {
        // SAFETY: `base_live` and `ph_sigs` were verified against the live Discord Phoenix process image.
        unsafe { plugin_bus::init_plugin_hooks(base_live, ph_sigs) };
        crate::open_in_app::init(base_live, ph_sigs);
        crate::system_badge::init(base_live, ph_sigs);
    }

    fakenitro::apply_config(&cfg.fake_nitro);
    if install_fakenitro {
        match &report.fake_nitro {
            // SAFETY: `base_live` and `fn_sigs` were verified against the live Discord Phoenix image.
            Ok(fn_sigs) => match unsafe { fakenitro::install(base_live, fn_sigs) } {
                Ok(summary) => health::set_subsystem("fakenitro", HookState::Active, summary),
                Err(e) => {
                    log::warn!("fakenitro: hook install failed: {e}");
                    health::set_subsystem("fakenitro", HookState::Failed, e);
                }
            },
            Err(e) => {
                log::warn!("fakenitro: {e}");
                health::set_subsystem("fakenitro", HookState::Failed, e.clone());
            }
        }
    } else if cfg.fake_nitro.enabled {
        let fn_support = plugins::plugin_support(plugins::FAKENITRO_SPEC.id);
        let reason = fn_support
            .unavailable_reason()
            .unwrap_or("unavailable on this platform");
        log::warn!("fakenitro: skipping hook installation ({reason})");
        health::set_subsystem("fakenitro", HookState::Skipped, reason.to_owned());
    } else {
        log::info!(
            "fakenitro: disabled in config — skipping native hook installation (0 hooks attached)"
        );
        health::set_subsystem(
            "fakenitro",
            HookState::Skipped,
            "disabled in config (0 hooks)",
        );
    }

    // Boot-time lazy activation for all registered native plugins (only enabled/required working ones).
    // Runs after FakeNitro installation so boot bus caps and active count reflect actual install state.
    plugins::init_at_boot(&cfg);
    let _ = plugins::permissions_rpc_dev::record_startup_timing("plugins:boot_done");

    // Defer UI/runtime startup to a background thread so dyld/OS loader returns immediately.
    let gw_sigs = report.gateway.clone();
    let upd_cfg = cfg.updates.clone();
    let _ = std::thread::Builder::new()
        .name("phencord-bootstrap".to_owned())
        .spawn(move || {
            // Brief wait so Discord's main() initializes NSApplication / GPUI cleanly.
            std::thread::sleep(Duration::from_millis(400));

            native_input::install();
            phencord_backdrop::set_drawn_callback(on_backdrop_drawn_changed);

            match &gw_sigs {
                Ok(gw) => health::set_subsystem(
                    "gateway",
                    HookState::Active,
                    format!(
                        "{} adopt, {} dispatch anchors located",
                        gw.socket_adopt_rvas.len(),
                        gw.dispatch_observer_rvas.len()
                    ),
                ),
                Err(e) => health::set_subsystem("gateway", HookState::Failed, e.clone()),
            }

            apply_all_user_config(&paths);
            watcher::spawn_file_watcher(paths.clone());
            let _ = plugins::permissions_rpc_dev::record_startup_timing("bootstrap:ready");

            // Background update check -> drives Vencord-style bottom-right toast in Discord.
            if upd_cfg.auto_check {
                let _ = std::thread::Builder::new()
                    .name("phencord-updater".to_owned())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_secs(2));
                        let degraded: Vec<String> = health::snapshot()
                            .subsystems
                            .into_iter()
                            .filter(|(_, s)| s.state == HookState::Failed)
                            .map(|(k, _)| k)
                            .collect();
                        let channel = UpdateChannel::parse(&upd_cfg.channel);
                        let banner = match check_release(&upd_cfg.github_repo, channel) {
                            Ok(rel) => compute_banner(
                                CURRENT_VERSION,
                                Some(&rel),
                                degraded,
                                upd_cfg.dismissed_version.as_deref(),
                                None,
                            ),
                            Err(e) => compute_banner(
                                CURRENT_VERSION,
                                None,
                                degraded,
                                upd_cfg.dismissed_version.as_deref(),
                                Some(e.to_string()),
                            ),
                        };
                        let should_toast = upd_cfg.notify_on_update
                            && banner.kind != UpdateKind::UpToDate
                            && !banner.dismissed;
                        let title = banner
                            .title
                            .clone()
                            .unwrap_or_else(|| "Phencord Update".to_owned());
                        let msg = banner.message.clone().unwrap_or_default();
                        set_banner(banner);
                        if should_toast {
                            let body = format!("{msg} Open Settings > Phencord > Updater.");
                            phencord_backdrop::toast::show_update_toast(&title, &body);
                        }
                    });
            }
        });
}
