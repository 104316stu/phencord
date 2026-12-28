use std::{
   fs,
   io::ErrorKind,
   path::{
      Path,
      PathBuf,
   },
   process::Command,
};

#[cfg(target_os = "macos")] use anyhow::bail;
use anyhow::{
   Context,
   Result,
};
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_sigscan::{
   Arch,
   BinaryFormat,
   BinaryImage,
   ScanReport,
   locate_all,
   patcher,
   prewarm_executable,
   prewarm_sig_cache,
   read_sig_cache,
   resolve_scan_executable,
};
#[cfg(target_os = "windows")]
use phencord_updater::CURRENT_VERSION;
use phencord_updater::{
   current_discord_arch,
   current_discord_platform,
   download_and_install_phoenix_with_progress,
   fetch_phoenix_manifest,
};

use super::{
   InstalledBuild,
   ScanSummary,
   launcher_name,
   loader_name,
   payload::resolve_bundled_binary,
   target::{
      ValidatedPhoenixTarget,
      find_all_phoenix_installs,
      validate_phoenix_target,
   },
   wasm_payload::sync_bundled_wasm_plugins,
};

/// What the scanner finds in this Discord, from the cache when it has looked at
/// it before.
fn scan_report(target: &ValidatedPhoenixTarget) -> Result<ScanReport> {
   let scan_exe = resolve_scan_executable(&target.canon_exe);
   let bytes =
      fs::read(&scan_exe).with_context(|| format!("Failed to read {}", scan_exe.display()))?;
   let img = BinaryImage::from_bytes(&bytes)?;
   let paths = PhencordPaths::resolve()?;
   if let Some(known) = read_sig_cache(&paths.sig_cache_path(&img.sig_cache_key()), &img) {
      return Ok(known);
   }
   let report = locate_all(&img);
   // An uninstall in the meantime has taken the folder away.
   if paths.cache_dir.exists() {
      prewarm_sig_cache(&paths, &img, &report);
   }
   Ok(report)
}

/// Without these three Discord starts, but Phencord cannot show its pages. In
/// Discord for Windows and Linux on ARM it never has any.
pub(super) fn fits(report: &ScanReport) -> bool {
   let has_pages = report.settings.is_ok() && report.gpui.is_ok();
   let never_has = report.arch == Arch::Arm64 && report.format != BinaryFormat::MachO;
   report.access_gate.is_ok() && (has_pages || never_has)
}

/// Looks whether this Phencord can work in this Discord. A new Discord moves
/// things around, and Phencord finds them only when it was made for that build.
pub fn scan_phoenix_binary(app_path: &Path) -> Result<ScanSummary> {
   let target = validate_phoenix_target(app_path)?;
   let r = scan_report(&target)?;
   let fits = fits(&r);
   let access = r
      .access_gate
      .map(|g| format!("{} evaluator(s)", g.evaluator_rvas.len()));
   let settings = r
      .settings
      .map(|s| format!("{} refs", s.desktop_phoenix_rvas.len()));
   let themes = r.mana_theme.and_then(|m| {
      match m.semantic_get_mut_rva {
         Some(rva) => {
            Ok(format!(
               "get_mut={rva:#x}, {} refs",
               m.mana_theme_ref_rvas.len()
            ))
         },
         None => Err("get_mut not found".to_owned()),
      }
   });
   let gateway = r.gateway.map(|g| {
      format!(
         "{} adopt, {} dispatch",
         g.socket_adopt_rvas.len(),
         g.dispatch_observer_rvas.len()
      )
   });

   let pages = r.gpui.map(|_| "all".to_owned());

   let mut detail = format!(
      "program:  {:?} / {:?}, {} functions",
      r.format, r.arch, r.function_count
   );
   for (name, part) in [
      ("access:  ", access),
      ("settings:", settings),
      ("pages:   ", pages),
      ("themes:  ", themes),
      ("gateway: ", gateway),
   ] {
      let (word, text) = match &part {
         Ok(text) => ("found", text),
         Err(text) => ("missing", text),
      };
      detail.push_str(&format!("\n{name} {word}, {text}"));
   }
   Ok(ScanSummary {
      fits,
      starts: patcher::is_startable(&target.canon_exe),
      detail,
   })
}

/// Every Discord Phoenix the installer knows.
pub fn every_discord() -> Vec<ValidatedPhoenixTarget> {
   find_all_phoenix_installs(None)
      .iter()
      .filter_map(|install| validate_phoenix_target(Path::new(&install.path)).ok())
      .collect()
}

fn ensure_starter_home() -> Result<PhencordPaths> {
   let paths = PhencordPaths::resolve()?;
   paths.ensure_dirs()?;
   if !paths.config_file.exists() {
      PhencordConfig::default().save(&paths.config_file)?;
   }
   if let Some(launcher) = resolve_bundled_binary(launcher_name()) {
      let _ = Command::new(launcher).arg("init").output();
   }
   Ok(paths)
}

/// Scans the executable now, so that the first Discord start after the install
/// finds the signatures in the cache instead of scanning before its window
/// opens. An executable that cannot be scanned here is left to that start.
pub(super) fn prewarm_signatures(paths: &PhencordPaths, exe: &Path) -> bool {
   prewarm_executable(paths, exe)
}

pub fn install_phencord(phoenix_app: &Path, repair: bool) -> Result<String> {
   let target = validate_phoenix_target(phoenix_app)?;
   let paths = ensure_starter_home()?;
   if repair && paths.cache_dir.exists() {
      let _ = fs::remove_dir_all(&paths.cache_dir);
      let _ = fs::create_dir_all(&paths.cache_dir);
   }
   let _ = sync_bundled_wasm_plugins(&paths, repair)?;
   let loader = resolve_bundled_binary(loader_name())
      .context("Phencord loader library was not found next to the installer")?;
   // Before patching: on Linux the patch puts a script in place of the
   // executable (`prewarm_executable` follows `<exe>.phencord-orig` on Repair).
   prewarm_signatures(&paths, &target.canon_exe);
   #[cfg(target_os = "macos")]
   {
      patcher::patch_install(&target.macos_bundle, &loader)
   }
   #[cfg(target_os = "windows")]
   {
      let mut msg = patcher::patch_install(&target.canon_app, &loader)?;
      let launcher = resolve_bundled_binary(launcher_name());
      if let Err(e) = phencord_common::windows_shell::register_windows_installation(
         &target.canon_exe,
         &paths,
         CURRENT_VERSION,
         launcher.as_deref(),
      ) {
         msg.push_str(&format!(" (Windows shell registration skipped: {e})"));
      } else {
         msg.push_str(" (added to Control Panel & Start Menu)");
      }
      Ok(msg)
   }
   #[cfg(all(unix, not(target_os = "macos")))]
   {
      patcher::patch_install(&target.canon_app, &loader)
   }
}

pub(super) fn cleanup_managed_dirs(paths: &PhencordPaths) -> Result<()> {
   let remove = |dir: &Path| {
      match fs::remove_dir_all(dir) {
         Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(e).with_context(|| format!("failed to remove {}", dir.display()))
         },
         _ => Ok(()),
      }
   };
   // What is in the way of one does not keep the others.
   let plugins = phencord_updater::remove_builtin_plugins(paths).map(drop);
   let shadow = remove(&paths.shadow_dir);
   let cache = remove(&paths.cache_dir);
   plugins.and(shadow).and(cache)
}

/// Discord comes first. When Phencord cannot be taken out of it, it needs its
/// files. They are the same for all Discords, so they stay as long as another
/// one has Phencord. Files that stay afterwards do no harm, so they are only
/// told.
pub(super) fn uninstall_with(
   unpatch: impl FnOnce() -> Result<String>,
   is_last: impl FnOnce() -> bool,
   clean_up: impl FnOnce() -> Result<()>,
) -> Result<String> {
   let mut msg = unpatch()?;
   if !is_last() {
      return Ok(msg);
   }
   if let Err(e) = clean_up() {
      msg.push_str(&format!(" (some files of Phencord are still there: {e:#})"));
   }
   Ok(msg)
}

pub fn uninstall_phencord(phoenix_app: &Path) -> Result<String> {
   let target = validate_phoenix_target(phoenix_app)?;
   #[cfg(target_os = "macos")]
   let app = &target.macos_bundle;
   #[cfg(not(target_os = "macos"))]
   let app = &target.canon_app;
   uninstall_with(
      || patcher::unpatch_install(app),
      || {
         let installs = find_all_phoenix_installs(None);
         installs.iter().all(|i| i.phencord == InstalledBuild::None)
      },
      || {
         #[cfg(target_os = "windows")]
         phencord_common::windows_shell::unregister_windows_installation();
         cleanup_managed_dirs(&PhencordPaths::resolve()?)
      },
   )
}

pub fn launch_phencord(target: &ValidatedPhoenixTarget, safe_mode: bool) -> Result<()> {
   #[cfg(target_os = "macos")]
   if !safe_mode {
      let status = Command::new("/usr/bin/open")
         .arg("--")
         .arg(&target.macos_bundle)
         .status()
         .context("Failed to open application")?;
      if !status.success() {
         bail!("open exited with an error ({status})");
      }
      return Ok(());
   }
   #[cfg(target_os = "windows")]
   let exe = phencord_common::windows_shell::strip_verbatim_prefix(&target.canon_exe);
   #[cfg(not(target_os = "windows"))]
   let exe = &target.canon_exe;
   Command::new(exe)
      .env("PHENCORD_SAFE_MODE", if safe_mode { "1" } else { "0" })
      .spawn()
      .context("Failed to launch Discord Phoenix")?;
   Ok(())
}

/// Removes what a new Discord Phoenix with Phencord comes instead of. Only
/// macOS has a new name for it, the other systems keep the folder.
pub fn remove_replaced(installed: &Path) {
   #[cfg(target_os = "macos")]
   {
      let mut dirs = vec![PathBuf::from("/Applications")];
      if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
         dirs.push(PathBuf::from(home).join("Applications"));
      }
      if let Some(parent) = installed.parent() {
         if !dirs.iter().any(|d| d == parent) {
            dirs.push(parent.to_path_buf());
         }
      }
      remove_replaced_dev_bundles(installed, &dirs);
   }
   #[cfg(not(target_os = "macos"))]
   let _ = installed;
}

/// Removes legacy `Discord Development.app` copies that have Phencord, so the
/// user is not left with two. Unpatched bundles, the regular Discord
/// Development, symlinks, and Phencord's own settings folder are never touched.
#[cfg(target_os = "macos")]
pub(super) fn remove_replaced_dev_bundles(
   installed: &Path,
   search_dirs: &[PathBuf],
) -> Vec<PathBuf> {
   let canon_installed = fs::canonicalize(installed).ok();
   let mut removed = Vec::new();
   for dir in search_dirs {
      let candidate = dir.join("Discord Development.app");
      let Ok(meta) = fs::symlink_metadata(&candidate) else {
         continue;
      };
      if !meta.is_dir() || meta.file_type().is_symlink() {
         continue;
      }
      if canon_installed
         .as_ref()
         .is_some_and(|inst| fs::canonicalize(&candidate).ok().as_ref() == Some(inst))
      {
         continue;
      }
      if !patcher::is_patched(&candidate) || patcher::refuse_usual_discord(&candidate).is_err() {
         continue;
      }
      if fs::remove_dir_all(&candidate).is_ok() {
         removed.push(candidate);
      }
   }
   removed
}

/// Downloads the newest Discord Phoenix and returns where it is now.
/// `on_progress` gets its version, the bytes so far and all bytes. Discord can
/// stay open for all of the download, `before_swap` has to close it.
pub fn download_official_phoenix(
   mut on_progress: impl FnMut(&str, u64, Option<u64>),
   before_swap: impl FnOnce() -> Result<()>,
) -> Result<PathBuf> {
   let paths = PhencordPaths::resolve()?;
   paths.ensure_dirs()?;
   let plat = current_discord_platform();
   let arch = current_discord_arch();
   let manifest = fetch_phoenix_manifest(plat, arch)?;
   let managed = paths.root.join("phoenix");
   download_and_install_phoenix_with_progress(
      &manifest,
      &managed,
      |done, total| on_progress(&manifest.version, done, total),
      before_swap,
   )
}
