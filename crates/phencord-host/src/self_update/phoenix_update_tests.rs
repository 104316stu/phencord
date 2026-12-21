use std::{
   fs,
   path::{
      Path,
      PathBuf,
   },
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
};

use super::*;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
   let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
   let dir = std::env::temp_dir().join(format!(
      "phencord-phx-upd-{label}-{}-{seq}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   dir
}

#[test]
fn detects_install_root_for_macos_windows_and_linux_layouts() {
   assert_eq!(
      detect_macos_install_root(Path::new(
         "/Applications/Discord Development.app/Contents/MacOS/Discord Development"
      ))
      .unwrap(),
      PathBuf::from("/Applications/Discord Development.app")
   );
   assert!(detect_macos_install_root(Path::new("/usr/local/bin/discord")).is_err());

   assert_eq!(
      detect_windows_install_root(Path::new(
         "/Users/dev/AppData/Local/DiscordDevelopment/DiscordDevelopment.exe"
      ))
      .unwrap(),
      PathBuf::from("/Users/dev/AppData/Local/DiscordDevelopment")
   );

   assert_eq!(
      detect_linux_install_root(Path::new(
         "/home/dev/.local/opt/discord-phoenix/bin/discord-phoenix.phencord-orig"
      ))
      .unwrap(),
      PathBuf::from("/home/dev/.local/opt/discord-phoenix")
   );
   assert_eq!(
      detect_linux_install_root(Path::new(
         "/opt/discord-development/DiscordDevelopment.phencord-orig"
      ))
      .unwrap(),
      PathBuf::from("/opt/discord-development")
   );
}

#[test]
fn compatibility_gate_fails_closed_on_up_to_date_or_unsupported_builds() {
   // Valid upgrade within supported ceiling.
   assert!(
      validate_discord_update_target(Some("2.0.101686"), "2.0.102043", Some("2.0.102043"), true)
         .is_ok()
   );
   assert!(
      validate_discord_update_target(Some("2.0.101686"), "2.0.102043", Some("2.0.102100"), true)
         .is_ok()
   );

   // Already up to date -> rejected.
   assert!(
      validate_discord_update_target(Some("2.0.102043"), "2.0.102043", Some("2.0.102043"), false)
         .is_err()
   );
   assert!(
      validate_discord_update_target(Some("2.0.102100"), "2.0.102043", Some("2.0.102100"), false)
         .is_err()
   );

   // Upstream ahead of supported ceiling -> rejected (fail closed).
   let err =
      validate_discord_update_target(Some("2.0.101686"), "2.0.102500", Some("2.0.102043"), false)
         .unwrap_err();
   assert!(format!("{err:#}").contains("higher") || format!("{err:#}").contains("newer"));

   // Combined update requires explicit supported version declaration.
   assert!(validate_discord_update_target(Some("2.0.101686"), "2.0.102043", None, true).is_err());
   assert!(validate_discord_update_target(Some("2.0.101686"), "2.0.102043", None, false).is_ok());
}

#[test]
fn preflight_writable_check_rejects_symlinks_and_missing_dirs() {
   let root = temp_dir("writable");
   let target = root.join("Discord Development.app");
   fs::create_dir_all(&target).unwrap();
   ensure_install_root_writable(&target).unwrap();

   assert!(ensure_install_root_writable(&root.join("missing.app")).is_err());

   #[cfg(unix)]
   {
      let link = root.join("link.app");
      std::os::unix::fs::symlink(&target, &link).unwrap();
      assert!(ensure_install_root_writable(&link).is_err());
   }

   let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn unix_fallback_swap_script_swaps_dir_cleans_backup_and_runs_relaunch() {
   use std::os::unix::fs::PermissionsExt;

   let root = temp_dir("unix-fallback");
   let target = root.join("Discord");
   let staged = root.join("staged-new");
   let backup = root.join("backup-old");
   let stage_root = root.join("stage-root");
   let marker = root.join("relaunched.txt");

   fs::create_dir_all(&target).unwrap();
   fs::write(target.join("ver.txt"), "old").unwrap();
   fs::create_dir_all(&staged).unwrap();
   fs::write(staged.join("ver.txt"), "new").unwrap();
   fs::create_dir_all(&stage_root).unwrap();

   let relaunch_script = root.join("relaunch.sh");
   fs::write(
      &relaunch_script,
      format!(
         "#!/bin/sh\ncat \"{}/ver.txt\" > \"{}\"\n",
         target.display(),
         marker.display()
      ),
   )
   .unwrap();
   fs::set_permissions(&relaunch_script, fs::Permissions::from_mode(0o755)).unwrap();

   // PID 99999999 does not exist so `kill -0` exits immediately.
   crate::self_update::phoenix_swap::spawn_unix_fallback_swap(
      99_999_999,
      &staged,
      &target,
      &backup,
      &relaunch_script,
      &stage_root,
   )
   .unwrap();

   let deadline = std::time::Instant::now() + Duration::from_secs(5);
   while !marker.exists() && std::time::Instant::now() < deadline {
      std::thread::sleep(Duration::from_millis(50));
   }

   assert_eq!(fs::read_to_string(&marker).unwrap().trim(), "new");
   assert_eq!(fs::read_to_string(target.join("ver.txt")).unwrap(), "new");
   assert!(!backup.exists());
   assert!(!stage_root.exists());

   let _ = fs::remove_dir_all(&root);
}
