mod launch;

use std::{
   path::{
      Path,
      PathBuf,
   },
   process::Command,
};

use anyhow::{
   Result,
   bail,
};
pub use launch::launch_with_loader;
use phencord_common::PhencordPaths;

pub fn loader_filename() -> &'static str {
   #[cfg(target_os = "macos")]
   {
      "libphencord.dylib"
   }
   #[cfg(target_os = "windows")]
   {
      "phencord.dll"
   }
   #[cfg(all(unix, not(target_os = "macos")))]
   {
      "libphencord.so"
   }
}

pub fn find_phoenix_app(explicit: Option<PathBuf>) -> Result<PathBuf> {
   if let Some(p) = explicit {
      if p.exists() {
         return Ok(p);
      }
      bail!("specified Phoenix app path does not exist: {}", p.display());
   }

   if let Ok(paths) = PhencordPaths::resolve() {
      let managed = paths.root.join("phoenix");
      if resolve_executable(&managed).is_ok() {
         #[cfg(target_os = "macos")]
         {
            let inner_app = managed.join("Discord Development.app");
            if inner_app.exists() {
               return Ok(inner_app);
            }
         }
         return Ok(managed);
      }
   }

   #[cfg(target_os = "macos")]
   {
      let mut candidates = vec![
         PathBuf::from("/Applications/Discord Development.app"),
         PathBuf::from("/Applications/Discord Phoenix.app"),
      ];
      if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
         let home = PathBuf::from(home);
         candidates.push(home.join("Applications/Discord Development.app"));
         candidates.push(home.join("Applications/Discord Phoenix.app"));
      }
      for c in candidates {
         if c.exists() {
            return Ok(c);
         }
      }
      bail!(
         "Discord Development.app not found; run `phencord download-phoenix` or pass --app <path>"
      );
   }

   #[cfg(target_os = "windows")]
   {
      if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|l| !l.is_empty()) {
         let local = PathBuf::from(local);
         let dev_dir = local.join("DiscordDevelopment");
         let mut candidates = vec![dev_dir.join("DiscordDevelopment.exe")];
         if let Ok(rd) = std::fs::read_dir(&dev_dir) {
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
               candidates.push(dir.join("DiscordDevelopment.exe"));
            }
         }
         candidates.push(local.join("DiscordPhoenix/DiscordDevelopment.exe"));
         for c in candidates {
            if c.exists() {
               return Ok(c);
            }
         }
      }
      bail!(
         "DiscordDevelopment.exe not found; run `phencord download-phoenix` or pass --app <path>"
      );
   }

   #[cfg(all(unix, not(target_os = "macos")))]
   {
      let mut candidates = Vec::new();
      if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
         let opt = PathBuf::from(home).join(".local/opt/discord-phoenix");
         candidates.push(opt.join("bin/discord-phoenix"));
         candidates.push(opt.join("bin/DiscordDevelopment"));
      }
      candidates.push(PathBuf::from(
         "/opt/discord-development/bin/discord-phoenix",
      ));
      candidates.push(PathBuf::from("/opt/discord-development/DiscordDevelopment"));
      candidates.push(PathBuf::from("/usr/bin/discord-development"));
      for c in candidates {
         if c.exists() {
            return Ok(c);
         }
      }
      bail!(
         "DiscordDevelopment binary not found; run `phencord download-phoenix` or pass --app <path>"
      );
   }
}

pub fn resolve_executable(app_path: &Path) -> Result<PathBuf> {
   phencord_sigscan::patcher::resolve_executable(app_path)
}

/// Starts Discord as a double click on it does.
#[cfg(target_os = "macos")]
pub fn open_discord(exe: &Path) -> Result<()> {
   let bundle = exe
      .ancestors()
      .find(|dir| dir.extension().is_some_and(|e| e == "app"));
   // It is done as soon as Discord starts, or when macOS refuses to start it.
   let opened = Command::new("/usr/bin/open")
      .arg("--")
      .arg(bundle.unwrap_or(exe))
      .output()?;
   if !opened.status.success() {
      let said = String::from_utf8_lossy(&opened.stderr);
      bail!("macOS did not start Discord: {}", said.trim());
   }
   Ok(())
}

/// Starts Discord as a double click on it does.
#[cfg(not(target_os = "macos"))]
pub fn open_discord(exe: &Path) -> Result<()> {
   let mut start = Command::new(phencord_common::windows_shell::strip_verbatim_prefix(exe));
   // Discord stays when the terminal goes.
   #[cfg(unix)]
   std::os::unix::process::CommandExt::process_group(&mut start, 0);
   start
      .stdin(std::process::Stdio::null())
      .stdout(std::process::Stdio::null())
      .stderr(std::process::Stdio::null())
      .spawn()?;
   Ok(())
}

#[cfg(target_os = "macos")]
fn macos_uninstall_targets(home: Option<std::ffi::OsString>) -> Vec<PathBuf> {
   let mut targets = vec![PathBuf::from("/Applications/Phencord.app")];
   if let Some(home) = home.filter(|h| !h.is_empty()) {
      targets.push(PathBuf::from(home).join("Applications/Phencord.app"));
   }
   targets
}

pub fn uninstall(paths: &PhencordPaths) -> Result<()> {
   use std::fs;

   let _ = crate::wasm_sync::remove_builtin_plugins_on_uninstall(paths)?;
   if paths.shadow_dir.exists() {
      let _ = fs::remove_dir_all(&paths.shadow_dir);
   }
   if paths.cache_dir.exists() {
      let _ = fs::remove_dir_all(&paths.cache_dir);
   }

   #[cfg(target_os = "macos")]
   {
      for p in macos_uninstall_targets(std::env::var_os("HOME")) {
         if p.exists() {
            let _ = fs::remove_dir_all(p);
         }
      }
   }

   #[cfg(all(unix, not(target_os = "macos")))]
   {
      if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
         let home = PathBuf::from(home);
         let _ = fs::remove_dir_all(home.join(".local/opt/phencord"));
         let _ = fs::remove_file(home.join(".local/share/applications/phencord.desktop"));
      }
   }

   #[cfg(target_os = "windows")]
   {
      phencord_common::windows_shell::unregister_windows_installation();
      let _ = fs::remove_dir_all(paths.root.join("bin"));
   }

   Ok(())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
   use super::*;

   #[test]
   fn uninstall_skips_home_path_when_home_unset_or_empty() {
      assert_eq!(macos_uninstall_targets(None), vec![PathBuf::from(
         "/Applications/Phencord.app"
      )]);
      assert_eq!(
         macos_uninstall_targets(Some(std::ffi::OsString::new())),
         vec![PathBuf::from("/Applications/Phencord.app")]
      );
      assert_eq!(
         macos_uninstall_targets(Some(std::ffi::OsString::from("/Users/alice"))),
         vec![
            PathBuf::from("/Applications/Phencord.app"),
            PathBuf::from("/Users/alice/Applications/Phencord.app"),
         ]
      );
   }

   #[test]
   fn launch_with_loader_requires_directory_app_bundle() {
      let root =
         std::env::temp_dir().join(format!("phencord-platform-test-{}", std::process::id()));
      let _ = std::fs::remove_dir_all(&root);
      std::fs::create_dir_all(&root).unwrap();
      let file = root.join("not-a-dir");
      std::fs::write(&file, b"hi").unwrap();

      let paths = PhencordPaths::from_root(root.clone());
      let err = launch_with_loader(&paths, &file, &file, false).unwrap_err();
      assert!(err.to_string().contains(".app bundle directory"));

      let _ = std::fs::remove_dir_all(&root);
   }

   #[test]
   fn uninstall_removes_builtin_preserves_user_plugins_and_refuses_symlink() {
      let root = std::env::temp_dir().join(format!(
         "phencord-platform-uninstall-test-{}",
         std::process::id()
      ));
      let _ = std::fs::remove_dir_all(&root);
      let paths = PhencordPaths::from_root(root.join("home"));
      paths.ensure_dirs().unwrap();
      std::fs::create_dir_all(paths.builtin_plugins_dir()).unwrap();
      std::fs::write(paths.builtin_plugins_dir().join("builtin.wasm"), b"B").unwrap();
      std::fs::write(paths.plugins_dir.join("user.wasm"), b"U").unwrap();
      let pdata = paths.root.join("plugin-data");
      std::fs::create_dir_all(&pdata).unwrap();
      std::fs::write(pdata.join("user.json"), b"{\"ok\":true}").unwrap();

      // Test the exact helper called by uninstall() without touching system
      // /Applications/Phencord.app on the host machine.
      assert!(crate::wasm_sync::remove_builtin_plugins_on_uninstall(&paths).unwrap());
      assert!(!paths.builtin_plugins_dir().exists());
      assert_eq!(
         std::fs::read(paths.plugins_dir.join("user.wasm")).unwrap(),
         b"U"
      );
      assert_eq!(
         std::fs::read(pdata.join("user.json")).unwrap(),
         b"{\"ok\":true}"
      );

      let outside = root.join("outside");
      std::fs::create_dir_all(&outside).unwrap();
      std::fs::write(outside.join("keep.txt"), b"SAFE").unwrap();
      std::os::unix::fs::symlink(&outside, paths.builtin_plugins_dir()).unwrap();
      assert!(crate::wasm_sync::remove_builtin_plugins_on_uninstall(&paths).is_err());
      assert_eq!(std::fs::read(outside.join("keep.txt")).unwrap(), b"SAFE");

      let _ = std::fs::remove_dir_all(&root);
   }
}
