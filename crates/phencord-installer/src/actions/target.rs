use std::{
   env,
   fs,
   io::Read as _,
   path::{
      Component,
      Path,
      PathBuf,
   },
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::{
   PhencordPaths,
   discord::{
      DISCORD_CHANNEL,
      DISCORD_COPY_NAME,
      channel_name,
   },
};
use phencord_sigscan::patcher;
use phencord_updater::{
   BUILD_STAMP,
   BuiltinPluginsCheck,
   CURRENT_VERSION,
   check_builtin_plugins,
   find_build_stamp,
   is_newer_semver,
   stamp_version,
};

use super::{
   DetectedInstall,
   EnvSnapshot,
   InstalledBuild,
   loader_name,
   wasm_payload::has_wasm_bundle,
};

#[derive(Clone, Debug)]
pub struct ValidatedPhoenixTarget {
   #[cfg(not(target_os = "macos"))]
   pub canon_app:    PathBuf,
   pub canon_exe:    PathBuf,
   #[cfg(target_os = "macos")]
   pub macos_bundle: PathBuf,
}

fn read_magic(path: &Path) -> Result<[u8; 4]> {
   let mut f =
      fs::File::open(path).with_context(|| format!("Failed to open file {}", path.display()))?;
   let mut magic = [0u8; 4];
   let n = f.read(&mut magic)?;
   if n < 4 {
      bail!(
         "File {} is too small to be a valid executable",
         path.display()
      );
   }
   Ok(magic)
}

#[cfg(target_os = "macos")]
fn is_macho_magic(magic: [u8; 4]) -> bool {
   let le = u32::from_le_bytes(magic);
   matches!(le, 0xFEED_FACF | 0xCFFA_EDFE | 0xCAFE_BABE | 0xBEBA_FECA)
}

/// Strictly validates that `app_path` refers to a genuine Discord Phoenix /
/// Discord Development bundle or executable, blocking arbitrary binaries,
/// scripts, and symlink tricks.
pub fn validate_phoenix_target(app_path: &Path) -> Result<ValidatedPhoenixTarget> {
   if app_path.as_os_str().is_empty() {
      bail!("Discord Phoenix path is empty");
   }
   if app_path.to_string_lossy().contains('\0') {
      bail!("Invalid Discord Phoenix path");
   }
   for comp in app_path.components() {
      if matches!(comp, Component::ParentDir) {
         bail!(
            "Discord Phoenix path cannot contain '..': {}",
            app_path.display()
         );
      }
   }

   let canon_app = fs::canonicalize(app_path)
      .with_context(|| format!("Discord Phoenix path not found: {}", app_path.display()))?;
   let exe = match patcher::resolve_executable(&canon_app) {
      Ok(exe) => exe,
      Err(err) => {
         patcher::refuse_usual_discord(&canon_app)?;
         return Err(err);
      },
   };
   let canon_exe =
      fs::canonicalize(&exe).with_context(|| format!("Executable not found: {}", exe.display()))?;

   if !canon_exe.is_file() {
      bail!("Target path is not a regular file: {}", canon_exe.display());
   }
   // Before v0.3.6 Phencord went into it, and there it can still be removed.
   if !patcher::is_patched(&canon_exe) {
      patcher::refuse_usual_discord(&canon_exe)?;
   }
   if canon_app.is_dir() {
      if !canon_exe.starts_with(&canon_app) {
         bail!(
            "Executable {} escapes target directory {}",
            canon_exe.display(),
            canon_app.display()
         );
      }
   } else if canon_exe != canon_app
      && !canon_app
         .parent()
         .is_some_and(|dir| canon_exe.starts_with(dir))
   {
      bail!(
         "Executable {} escapes target root {}",
         canon_exe.display(),
         canon_app.display()
      );
   }

   let exe_name = canon_exe
      .file_name()
      .and_then(|n| n.to_str())
      .context("Invalid executable filename")?;

   #[cfg(target_os = "macos")]
   {
      if !matches!(exe_name, "Discord" | "Discord Development") {
         bail!("Only Discord Phoenix apps are allowed (got '{}')", exe_name);
      }
      let macos_dir = canon_exe
         .parent()
         .filter(|p| p.file_name().and_then(|n| n.to_str()) == Some("MacOS"))
         .context("Executable must reside inside Contents/MacOS of a .app bundle")?;
      let contents_dir = macos_dir
         .parent()
         .filter(|p| p.file_name().and_then(|n| n.to_str()) == Some("Contents"))
         .context("Invalid .app bundle structure (missing Contents)")?;
      let bundle_dir = contents_dir
         .parent()
         .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
         .context("Executable must reside inside a .app bundle")?;
      let bundle_name = bundle_dir
         .file_name()
         .and_then(|n| n.to_str())
         .unwrap_or_default()
         .to_ascii_lowercase();
      if !bundle_name.starts_with("discord") {
         bail!(
            "Only Discord*.app bundles are allowed (got '{}')",
            bundle_dir.display()
         );
      }
      if !contents_dir.join("Info.plist").is_file() {
         bail!("Missing Contents/Info.plist in {}", bundle_dir.display());
      }
      let magic = read_magic(&canon_exe)?;
      if !is_macho_magic(magic) {
         bail!(
            "File {} is not a valid Mach-O executable",
            canon_exe.display()
         );
      }
      let macos_bundle = bundle_dir.to_path_buf();
      Ok(ValidatedPhoenixTarget {
         canon_exe,
         macos_bundle,
      })
   }

   #[cfg(target_os = "windows")]
   {
      if !exe_name.eq_ignore_ascii_case("Discord.exe")
         && !exe_name.eq_ignore_ascii_case("DiscordDevelopment.exe")
         && !exe_name.eq_ignore_ascii_case("DiscordPhoenix.exe")
      {
         bail!(
            "Only Discord.exe / DiscordDevelopment.exe / DiscordPhoenix.exe is allowed (got '{}')",
            exe_name
         );
      }
      let magic = read_magic(&canon_exe)?;
      if &magic[..2] != b"MZ" {
         bail!("File {} is not a valid PE executable", canon_exe.display());
      }
      Ok(ValidatedPhoenixTarget {
         canon_app,
         canon_exe,
      })
   }

   #[cfg(all(unix, not(target_os = "macos")))]
   {
      if !matches!(
         exe_name,
         "discord-phoenix" | "Discord" | "DiscordDevelopment" | "DiscordPhoenix"
      ) {
         bail!(
            "Only discord-phoenix / Discord / DiscordDevelopment / DiscordPhoenix is allowed (got '{}')",
            exe_name
         );
      }
      let magic = read_magic(&canon_exe)?;
      let is_elf = &magic == b"\x7fELF";
      let is_phencord_wrapper = if !is_elf {
         let mut orig_os = canon_exe.as_os_str().to_os_string();
         orig_os.push(".phencord-orig");
         let orig = PathBuf::from(orig_os);
         orig.is_file()
            && read_magic(&orig).is_ok_and(|m| &m == b"\x7fELF")
            && fs::read_to_string(&canon_exe)
               .is_ok_and(|s| s.starts_with("#!/bin/sh\n") && s.contains("libphencord.so"))
      } else {
         false
      };
      if !is_elf && !is_phencord_wrapper {
         bail!(
            "File {} is not a valid Discord Phoenix ELF binary",
            canon_exe.display()
         );
      }
      Ok(ValidatedPhoenixTarget {
         canon_app,
         canon_exe,
      })
   }
}

pub(super) fn push_install_if_unique(
   found: &mut Vec<DetectedInstall>,
   seen: &mut std::collections::HashSet<PathBuf>,
   label: &str,
   path: PathBuf,
) {
   if !path.exists() {
      return;
   }
   let Ok(validated) = validate_phoenix_target(&path) else {
      return;
   };
   if seen.insert(validated.canon_exe.clone()) {
      let (phencord, phencord_version) = installed_build(&path, &validated.canon_exe);
      found.push(DetectedInstall {
         label: label.to_owned(),
         path: path.display().to_string(),
         phencord,
         phencord_version,
         is_usual: patcher::refuse_usual_discord(&validated.canon_exe).is_err(),
         old_build: old_build(&validated.canon_exe),
         trouble: None,
      });
   }
}

pub(super) fn old_build(exe: &Path) -> Option<String> {
   let (_, channel) = phencord_updater::installed_build(exe);
   channel
      .filter(|channel| channel != DISCORD_CHANNEL)
      .map(|channel| channel_name(&channel).to_owned())
}

fn installed_build(app: &Path, exe: &Path) -> (InstalledBuild, Option<String>) {
   if !patcher::is_patched(app) {
      return (InstalledBuild::None, None);
   }
   let library = fs::read(exe.with_file_name(loader_name())).unwrap_or_default();
   compare_build(BUILD_STAMP, find_build_stamp(&library))
}

/// Compares the stamp of an installed library with `own`, the one of this
/// installer. Libraries before v0.3.6 have none. Another commit of the same
/// version counts as older, so that an installer always brings its own build.
pub(super) fn compare_build(own: &str, stamp: Option<&str>) -> (InstalledBuild, Option<String>) {
   let version = stamp.and_then(stamp_version);
   let is_newer = |there| stamp_version(own).is_some_and(|here| is_newer_semver(here, there));
   let build = if stamp == Some(own) {
      InstalledBuild::Current
   } else if version.is_some_and(is_newer) {
      InstalledBuild::Newer
   } else {
      InstalledBuild::Older
   };
   (build, version.map(str::to_owned))
}

/// What to tell about the built-in plugins, `None` when they are complete.
pub(super) fn plugin_trouble(check: Option<BuiltinPluginsCheck>) -> Option<String> {
   match check {
      Some(BuiltinPluginsCheck { bad: 0, .. }) => None,
      Some(BuiltinPluginsCheck { bad, all }) if bad < all => {
         Some(format!(
            "{bad} of {all} plugin files are missing or damaged."
         ))
      },
      _ => Some("The plugin files are missing.".to_owned()),
   }
}

/// `chosen` is looked at too when none of the usual places holds it.
pub fn find_all_phoenix_installs(chosen: Option<&Path>) -> Vec<DetectedInstall> {
   let managed = PhencordPaths::resolve()
      .ok()
      .map(|paths| paths.root.join("phoenix"));
   #[cfg(target_os = "macos")]
   {
      let mut apps_dirs = vec![PathBuf::from("/Applications")];
      if let Some(home) = env::var_os("HOME").filter(|h| !h.is_empty()) {
         apps_dirs.push(PathBuf::from(home).join("Applications"));
      }
      find_macos_phoenix_installs_in(managed.as_deref(), &apps_dirs, chosen)
   }
   #[cfg(not(target_os = "macos"))]
   {
      find_non_macos_phoenix_installs(managed.as_deref(), chosen)
   }
}

#[cfg(target_os = "macos")]
pub(super) fn find_macos_phoenix_installs_in(
   managed: Option<&Path>,
   apps_dirs: &[PathBuf],
   chosen: Option<&Path>,
) -> Vec<DetectedInstall> {
   let mut found = Vec::new();
   let mut seen = std::collections::HashSet::new();
   let mut push_if_valid = |label: &str, path: PathBuf| {
      push_install_if_unique(&mut found, &mut seen, label, path);
   };
   let copy_bundle = format!("{DISCORD_COPY_NAME}.app");

   // New Stable (`Discord Phoenix.app`) copies come first.
   if let Some(managed) = managed {
      let inner_phoenix = managed.join(&copy_bundle);
      if inner_phoenix.exists() {
         push_if_valid("Downloaded with Phencord", inner_phoenix);
      }
   }
   for dir in apps_dirs {
      push_if_valid(DISCORD_COPY_NAME, dir.join(&copy_bundle));
   }

   // Legacy Development copies follow so existing installs are still found,
   // updated, and removable.
   if let Some(managed) = managed {
      let inner_dev = managed.join("Discord Development.app");
      if inner_dev.exists() {
         push_if_valid("Downloaded with Phencord", inner_dev);
      } else {
         push_if_valid("Downloaded with Phencord", managed.to_path_buf());
      }
   }
   for dir in apps_dirs {
      push_if_valid("Discord Development", dir.join("Discord Development.app"));
   }

   if let Some(path) = chosen {
      push_if_valid("Chosen by you", path.to_path_buf());
   }
   found
}

#[cfg(not(target_os = "macos"))]
fn find_non_macos_phoenix_installs(
   managed: Option<&Path>,
   chosen: Option<&Path>,
) -> Vec<DetectedInstall> {
   let mut found = Vec::new();
   let mut seen = std::collections::HashSet::new();

   let mut push_if_valid = |label: &str, path: PathBuf| {
      push_install_if_unique(&mut found, &mut seen, label, path);
   };

   if let Some(managed) = managed {
      push_if_valid("Downloaded with Phencord", managed.to_path_buf());
   }

   #[cfg(target_os = "windows")]
   {
      if let Some(local) = env::var_os("LOCALAPPDATA").filter(|l| !l.is_empty()) {
         let local = PathBuf::from(local);
         // New copies first, legacy Development copies after them. Never probe
         // `%LOCALAPPDATA%\Discord` (regular Discord).
         push_if_valid(DISCORD_COPY_NAME, local.join("DiscordPhoenix/Discord.exe"));
         push_if_valid(
            DISCORD_COPY_NAME,
            local.join("DiscordPhoenix/DiscordDevelopment.exe"),
         );
         let dev_dir = local.join("DiscordDevelopment");
         push_if_valid("Discord Development", dev_dir.join("Discord.exe"));
         push_if_valid(
            "Discord Development",
            dev_dir.join("DiscordDevelopment.exe"),
         );
         if let Ok(rd) = fs::read_dir(&dev_dir) {
            let mut app_dirs: Vec<PathBuf> = rd
               .flatten()
               .map(|e| e.path())
               .filter(|p| {
                  p.is_dir()
                     && p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("app-"))
               })
               .collect();
            app_dirs.sort();
            app_dirs.reverse();
            for dir in app_dirs {
               push_if_valid("Discord Development", dir.join("Discord.exe"));
               push_if_valid("Discord Development", dir.join("DiscordDevelopment.exe"));
            }
         }
      }
   }

   #[cfg(all(unix, not(target_os = "macos")))]
   {
      if let Some(home) = env::var_os("HOME").filter(|h| !h.is_empty()) {
         let opt = PathBuf::from(home).join(".local/opt/discord-phoenix");
         push_if_valid(DISCORD_COPY_NAME, opt.join("bin/discord-phoenix"));
         push_if_valid(DISCORD_COPY_NAME, opt.join("Discord"));
         push_if_valid(DISCORD_COPY_NAME, opt.join("bin/DiscordDevelopment"));
      }
      push_if_valid(
         DISCORD_COPY_NAME,
         PathBuf::from("/opt/discord-phoenix/bin/discord-phoenix"),
      );
      push_if_valid(
         "Discord Development",
         PathBuf::from("/opt/discord-development/bin/discord-phoenix"),
      );
      push_if_valid(
         "Discord Development",
         PathBuf::from("/opt/discord-development/Discord"),
      );
      push_if_valid(
         "Discord Development",
         PathBuf::from("/opt/discord-development/DiscordDevelopment"),
      );
   }

   if let Some(path) = chosen {
      push_if_valid("Chosen by you", path.to_path_buf());
   }

   found
}

static LOOKS: AtomicU64 = AtomicU64::new(1);

/// What is installed on this computer. `chosen` is the Discord Phoenix the
/// window works on, an error says why it cannot be one.
pub fn collect_snapshot(chosen: Option<&Path>) -> Result<EnvSnapshot> {
   collect_snapshot_in(&PhencordPaths::resolve()?, chosen)
}

pub(super) fn collect_snapshot_in(
   paths: &PhencordPaths,
   chosen: Option<&Path>,
) -> Result<EnvSnapshot> {
   let chosen_exe = chosen
      .map(validate_phoenix_target)
      .transpose()?
      .map(|target| target.canon_exe);
   let mut installs = find_all_phoenix_installs(chosen);
   // All of them use the plugins in the folder of Phencord. An older Phencord
   // gets everything new with the update.
   let current = |install: &&mut DetectedInstall| install.phencord == InstalledBuild::Current;
   if has_wasm_bundle() && installs.iter_mut().any(|i| current(&i)) {
      let trouble = plugin_trouble(check_builtin_plugins(paths));
      for install in installs.iter_mut().filter(current) {
         install.trouble.clone_from(&trouble);
      }
   }
   // Without a word from the person the one that has Phencord comes first.
   let chosen = match chosen_exe {
      Some(exe) => {
         installs.iter().find(|install| {
            validate_phoenix_target(Path::new(&install.path)).is_ok_and(|t| t.canon_exe == exe)
         })
      },
      None => {
         installs
            .iter()
            .find(|install| install.phencord != InstalledBuild::None)
            .or_else(|| installs.first())
      },
   }
   .map(|install| install.path.clone());
   Ok(EnvSnapshot {
      number: LOOKS.fetch_add(1, Ordering::Relaxed),
      version: CURRENT_VERSION.to_owned(),
      os: env::consts::OS.to_owned(),
      arch: env::consts::ARCH.to_owned(),
      // Only Phencord inside Discord writes it. The settings are there earlier,
      // the installation scripts make them.
      was_here: paths.log_file.exists(),
      installs,
      chosen,
   })
}
