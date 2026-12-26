#![cfg_attr(not(target_os = "windows"), forbid(unsafe_code))]

mod apply_phoenix;
mod apply_update;
mod check;
mod check_actions;
mod download_phoenix;
mod platform;
mod wasm_sync;

use std::{
   env,
   fs,
   path::{
      Path,
      PathBuf,
   },
};

use anyhow::{
   Result,
   bail,
};
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_processes::close_discord;
use phencord_sigscan::patcher;
use phencord_updater::{
   BUILD_CHANNEL,
   BUILD_COMMIT,
   CURRENT_VERSION,
   UpdateChannel,
   check_release,
   is_update_available,
};

const SAMPLE_GLASS_THEME: &str = include_str!("../../../themes/phencord-glass.theme.css");

fn print_usage() {
   println!(
      "Phencord v{CURRENT_VERSION} - cross-platform Desktop mod loader for Discord Phoenix\n\
         \n\
         Usage:\n\
           phencord install [--app <path>] [--dylib <path>]\n\
           phencord uninstall [--app <path>]\n\
           phencord run [--app <path>] [--safe] [--dylib <path>]\n\
           phencord safe [--app <path>] [--dylib <path>]\n\
           phencord check [--app <path>] [--json]\n\
           phencord download-phoenix [--out <dir>] [--platform <osx|win|linux>] [--arch <arm64|x64>] [--channel <development|canary|ptb|stable> | --url <https://...> --sha256 <64-hex> --size <bytes>]\n\
           phencord update [--channel <beta|nightly>]\n\
           phencord apply-update --pid <pid> --src <lib> --dst <lib> --relaunch <target> [--wasm-bundle <tar.gz> [--wasm-manifest <json>] [--wasm-sha256 <64-hex>]]\n\
           phencord apply-phoenix-update --pid <pid> --staged <dir> --target <dir> --relaunch <target> [--wasm-bundle <tar.gz> [--wasm-manifest <json>] [--wasm-sha256 <64-hex>]]\n\
           phencord init"
   );
}

pub(crate) fn ensure_starter_assets(paths: &PhencordPaths) -> Result<()> {
   paths.ensure_dirs()?;
   if !paths.config_file.exists() {
      PhencordConfig::default().save(&paths.config_file)?;
   }
   let glass_path = paths.themes_dir.join("phencord-glass.theme.css");
   if !glass_path.exists() {
      fs::write(&glass_path, SAMPLE_GLASS_THEME)?;
   }
   let _ = wasm_sync::sync_sibling_wasm_plugins(paths, false)?;
   Ok(())
}

fn resolve_loader_library(explicit: Option<PathBuf>) -> Result<PathBuf> {
   if let Some(p) = explicit {
      if p.exists() {
         return Ok(p);
      }
      bail!("loader library not found at {}", p.display());
   }
   let lib_name = platform::loader_filename();
   if let Ok(exe) = env::current_exe() {
      if let Some(dir) = exe.parent() {
         let beside = dir.join(lib_name);
         if beside.exists() {
            return Ok(beside);
         }
         let deps = dir.join("deps").join(lib_name);
         if deps.exists() {
            return Ok(deps);
         }
      }
   }
   bail!(
      "could not locate {lib_name} beside phencord binary; build workspace first or pass --dylib <path>"
   )
}

/// Changes a closed Discord and starts it again when it was open.
fn change_closed(app_path: &Path, change: impl FnOnce() -> Result<String>) -> Result<String> {
   let exe = platform::resolve_executable(app_path)?;
   let was_open = close_discord(&exe, || println!("Closing Discord"))?;
   let changed = change();
   if !was_open {
      return changed;
   }
   start_again(&exe, changed, platform::open_discord)
}

/// A change that failed on the way can leave a Discord that macOS would only
/// report as damaged.
fn start_again(
   exe: &Path,
   changed: Result<String>,
   open: impl FnOnce(&Path) -> Result<()>,
) -> Result<String> {
   if changed.is_err() && !patcher::is_startable(exe) {
      println!("Discord stays closed, macOS does not start it until this command works");
      return changed;
   }
   println!("Starting Discord again");
   let started = open(exe);
   changed.and_then(|msg| started.map(|()| msg))
}

fn cmd_run(app_arg: Option<PathBuf>, dylib_arg: Option<PathBuf>, safe_mode: bool) -> Result<()> {
   let paths = PhencordPaths::resolve()?;
   ensure_starter_assets(&paths)?;
   let app_path = platform::find_phoenix_app(app_arg)?;
   let loader_lib = resolve_loader_library(dylib_arg)?;

   println!("Phencord home: {}", paths.root.display());
   println!("Phoenix app:   {}", app_path.display());
   println!("Loader lib:    {}", loader_lib.display());
   if safe_mode {
      println!("Mode:          SAFE MODE (access gate only)");
   }

   platform::launch_with_loader(&paths, &app_path, &loader_lib, safe_mode)
}

fn cmd_update(channel_override: Option<&str>) -> Result<()> {
   let paths = PhencordPaths::resolve()?;
   let cfg = PhencordConfig::load_or_default(&paths.config_file)?;
   let channel = UpdateChannel::parse(channel_override.unwrap_or(&cfg.updates.channel));
   println!(
      "Current Phencord build: v{CURRENT_VERSION} (channel={BUILD_CHANNEL}, commit={})",
      if BUILD_COMMIT.is_empty() {
         "unknown"
      } else {
         BUILD_COMMIT
      }
   );
   println!(
      "Checking GitHub {} releases ({})...",
      channel.label(),
      cfg.updates.github_repo
   );
   match check_release(&cfg.updates.github_repo, channel) {
      Ok(rel) => {
         if is_update_available(CURRENT_VERSION, BUILD_COMMIT, BUILD_CHANNEL, channel, &rel) {
            println!("New {} release available: {}", channel.label(), rel.version);
            println!("Release page: {}", rel.html_url);
            if let Some(asset) = rel.archive_asset_url.or(rel.platform_asset_url) {
               println!("Platform package: {asset}");
            }
         } else {
            println!(
               "Phencord is up to date (latest {}: {}).",
               channel.label(),
               rel.version
            );
         }
      },
      Err(e) => println!("Could not check GitHub releases: {e}"),
   }
   Ok(())
}

fn cmd_install(
   paths: &PhencordPaths,
   app_arg: Option<PathBuf>,
   dylib_arg: Option<PathBuf>,
) -> Result<()> {
   let _lock = paths.lock_for_changes()?;
   ensure_starter_assets(paths)?;
   let app_path = platform::find_phoenix_app(app_arg)?;
   patcher::refuse_usual_discord(&app_path)?;
   let loader_lib = resolve_loader_library(dylib_arg)?;
   // Pre-warm before patching so a patched Linux wrapper never hides
   // the ELF binary and the first Discord launch skips a cold scan.
   if let Ok(exe_path) = platform::resolve_executable(&app_path) {
      phencord_sigscan::prewarm_executable(paths, &exe_path);
   }
   let msg = change_closed(&app_path, || patcher::patch_install(&app_path, &loader_lib))?;
   #[cfg(target_os = "windows")]
   if let Ok(exe_path) = platform::resolve_executable(&app_path) {
      let self_exe = env::current_exe().ok();
      if let Err(e) = phencord_common::windows_shell::register_windows_installation(
         &exe_path,
         paths,
         CURRENT_VERSION,
         self_exe.as_deref(),
      ) {
         eprintln!("Warning: Windows Control Panel/Start Menu registration skipped: {e}");
      }
   }
   println!("{msg}");
   Ok(())
}

/// Before v0.3.6 Phencord went into the usual Discord too, and there it can
/// still be removed. One without Phencord is not even closed.
fn remove_from(app_path: &Path, remove: impl FnOnce(&Path) -> Result<String>) -> Result<String> {
   if !patcher::is_patched(app_path) {
      patcher::refuse_usual_discord(app_path)?;
   }
   remove(app_path)
}

fn cmd_uninstall(paths: &PhencordPaths, app_arg: Option<PathBuf>) -> Result<()> {
   let _lock = paths.lock_for_changes()?;
   let msg = match platform::find_phoenix_app(app_arg) {
      Ok(app_path) => {
         remove_from(&app_path, |app_path| {
            change_closed(app_path, || patcher::unpatch_install(app_path))
         })?
      },
      Err(_) => {
         "Discord Phoenix binary already removed; cleaned up Phencord registration".to_owned()
      },
   };
   platform::uninstall(paths)?;
   println!("{msg}");
   Ok(())
}

fn main() -> Result<()> {
   let args: Vec<String> = env::args().skip(1).collect();
   if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
      print_usage();
      return Ok(());
   }

   let cmd = args[0].as_str();
   if cmd == "apply-update" {
      return apply_update::cmd_apply_update(&args[1..]);
   }
   if cmd == "apply-phoenix-update" {
      return apply_phoenix::cmd_apply_phoenix_update(&args[1..]);
   }
   if cmd == "download-phoenix" {
      return download_phoenix::cmd_download_phoenix(&args[1..]);
   }

   let mut app_arg: Option<PathBuf> = None;
   let mut dylib_arg: Option<PathBuf> = None;
   let mut channel_arg: Option<String> = None;
   let mut safe_mode = cmd == "safe";
   let mut json_out = false;

   let mut i = 1;
   while i < args.len() {
      match args[i].as_str() {
         "--app" if i + 1 < args.len() => {
            app_arg = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--dylib" | "--loader" if i + 1 < args.len() => {
            dylib_arg = Some(PathBuf::from(&args[i + 1]));
            i += 2;
         },
         "--channel" if i + 1 < args.len() => {
            channel_arg = Some(args[i + 1].clone());
            i += 2;
         },
         "--safe" => {
            safe_mode = true;
            i += 1;
         },
         "--json" => {
            json_out = true;
            i += 1;
         },
         other => {
            bail!("unknown argument: {other}");
         },
      }
   }

   match cmd {
      "init" => {
         let paths = PhencordPaths::resolve()?;
         ensure_starter_assets(&paths)?;
         println!("Initialized Phencord home at {}", paths.root.display());
         Ok(())
      },
      "check" => check::cmd_check(app_arg, json_out),
      "run" | "safe" => cmd_run(app_arg, dylib_arg, safe_mode),
      "update" => cmd_update(channel_arg.as_deref()),
      "install" | "install-app" => cmd_install(&PhencordPaths::resolve()?, app_arg, dylib_arg),
      "uninstall" => cmd_uninstall(&PhencordPaths::resolve()?, app_arg),
      other => {
         bail!("unknown command '{other}'. Run `phencord --help`.");
      },
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn nothing_is_changed_while_another_installer_works() {
      let root = env::temp_dir().join(format!("phencord-two-installers-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      // Without a Discord in it neither command would get far.
      let app = root.join("app");
      fs::create_dir_all(&app).unwrap();
      let paths = PhencordPaths::from_root(root.join("home"));
      let first = paths.lock_for_changes().unwrap();
      assert!(first.is_some());
      for refused in [
         cmd_install(&paths, Some(app.clone()), None),
         cmd_uninstall(&paths, Some(app.clone())),
      ] {
         let said = refused.unwrap_err().to_string();
         assert!(said.contains("still working"), "{said}");
      }
      assert!(!paths.config_file.exists());

      drop(first);
      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn the_usual_discord_is_left_alone_until_phencord_is_in_it() {
      let root = env::temp_dir().join(format!("phencord-usual-uninstall-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      let (app, exe, resources) = if cfg!(target_os = "macos") {
         let app = root.join("Discord.app");
         let exe = app.join("Contents/MacOS/Discord");
         let resources = app.join("Contents/Resources");
         (app, exe, resources)
      } else {
         let exe = root.join("Discord.exe");
         (exe.clone(), exe, root.join("resources"))
      };
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      fs::create_dir_all(&resources).unwrap();
      let mut program = vec![0; 4096];
      program[..4].copy_from_slice(&0xFEED_FACFu32.to_le_bytes());
      fs::write(&exe, &program).unwrap();
      let asar = resources.join("app.asar");
      fs::write(&asar, b"").unwrap();
      // Discord is closed and changed in here, so nothing may get this far.
      let removal = || {
         let mut begun = false;
         let said = remove_from(&app, |path| {
            assert_eq!(path, app);
            begun = true;
            Ok("removed".to_owned())
         });
         (begun, said.map_err(|e| e.to_string()))
      };
      let (begun, said) = removal();
      assert!(!begun);
      let said = said.unwrap_err();
      assert!(said.starts_with("This is the usual Discord."), "{said}");

      // Phencord from before v0.3.6.
      #[cfg(unix)]
      {
         if cfg!(target_os = "macos") {
            patcher::macho_inject_load_dylib(&mut program, patcher::MACOS_DYLIB_LOAD_PATH).unwrap();
            fs::write(&exe, &program).unwrap();
            fs::write(exe.with_file_name("libphencord.dylib"), b"").unwrap();
         } else {
            fs::write(root.join("Discord.exe.phencord-orig"), b"").unwrap();
         }
         assert!(patcher::is_patched(&app));
         assert_eq!(removal(), (true, Ok("removed".to_owned())));
      }

      // Discord Phoenix, with Phencord in it or without.
      fs::remove_file(&asar).unwrap();
      assert_eq!(removal(), (true, Ok("removed".to_owned())));
      fs::write(&exe, vec![0; 4096]).unwrap();
      let _ = fs::remove_file(root.join("Discord.exe.phencord-orig"));
      assert!(!patcher::is_patched(&app));
      assert_eq!(removal(), (true, Ok("removed".to_owned())));

      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn a_discord_that_macos_refuses_stays_closed() {
      let root = env::temp_dir().join(format!("phencord-start-again-{}", std::process::id()));
      let exe = root.join("Discord Development.app/Contents/MacOS/Discord Development");
      let _ = fs::remove_dir_all(&root);
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      let mut program = if cfg!(target_os = "macos") {
         fs::read("/usr/bin/true").unwrap()
      } else {
         vec![0; 64]
      };
      fs::write(&exe, &program).unwrap();
      let opened = |changed: Result<String>| {
         let mut opened = false;
         let said = start_again(&exe, changed, |path| {
            assert_eq!(path, exe);
            opened = true;
            Ok(())
         });
         (opened, said.map_err(|e| e.to_string()))
      };
      let done = || Ok("done".to_owned());
      let failed = || Err(anyhow::anyhow!("no key"));
      assert_eq!(opened(done()), (true, Ok("done".to_owned())));
      assert_eq!(opened(failed()), (true, Err("no key".to_owned())));

      // It does not match its signature any more.
      program[40] ^= 1;
      fs::write(&exe, program).unwrap();
      let starts = cfg!(not(target_os = "macos"));
      assert_eq!(opened(failed()), (starts, Err("no key".to_owned())));

      let _ = fs::remove_dir_all(&root);
   }
}
