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
   time::Duration,
};

use super::*;
use crate::self_update::{
   phoenix_swap,
   sweep_stale_phoenix_swap_siblings,
};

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
   assert!(
      validate_discord_update_target(Some("2.0.101686"), "2.0.102043", Some("2.0.102043"), true)
         .is_ok()
   );
   assert!(
      validate_discord_update_target(Some("2.0.101686"), "2.0.102043", Some("2.0.102100"), true)
         .is_ok()
   );

   assert!(
      validate_discord_update_target(Some("2.0.102043"), "2.0.102043", Some("2.0.102043"), true)
         .is_err()
   );
   assert!(
      validate_discord_update_target(Some("2.0.102100"), "2.0.102043", Some("2.0.102100"), true)
         .is_err()
   );

   let err =
      validate_discord_update_target(Some("2.0.101686"), "2.0.102500", Some("2.0.102043"), true)
         .unwrap_err();
   assert!(format!("{err:#}").contains("higher") || format!("{err:#}").contains("newer"));

   // Empty or missing supported version must fail closed when explicit support
   // is required (used by both Discord-only and combined updates).
   assert!(validate_discord_update_target(Some("2.0.101686"), "2.0.102043", None, true).is_err());
   assert!(
      validate_discord_update_target(Some("2.0.101686"), "2.0.102043", Some(""), true).is_err()
   );

   // Both Discord-only and combined updates fetch from DISCORD_CHANNEL
   // ("stable"), and a Canary newer than Stable is never downgraded.
   let mut requested_channel = String::new();
   let manifest = fetch_target_phoenix_manifest_with(|plat, arch, ch| {
      requested_channel = ch.to_owned();
      Ok(PhoenixManifest {
         version:  "2.0.102170".to_owned(),
         platform: plat.to_owned(),
         arch:     arch.to_owned(),
         url:      "https://dl.discordapp.net/distro/full.distro".to_owned(),
         sha256:   "ab".repeat(32),
         size:     1024,
      })
   })
   .unwrap();
   assert_eq!(requested_channel, DISCORD_CHANNEL);
   assert!(
      validate_discord_update_target(
         Some("2.0.102043"),
         &manifest.version,
         Some("2.0.102204"),
         true,
      )
      .is_ok()
   );
   assert!(
      validate_discord_update_target(
         Some("2.0.102500"),
         &manifest.version,
         Some("2.0.102204"),
         true,
      )
      .is_err()
   );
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

#[test]
fn relocates_helper_binary_when_inside_target_root() {
   let root = temp_dir("relocate-helper");
   let home = root.join("home");
   let paths = PhencordPaths::from_root(home);
   paths.ensure_dirs().unwrap();

   let target = root.join("DiscordDevelopment");
   fs::create_dir_all(&target).unwrap();
   let inside_helper = target.join("phencord.exe");
   fs::write(&inside_helper, b"MZ-helper").unwrap();

   let relocated =
      phoenix_swap::relocate_helper_if_inside_target(&inside_helper, &target, &paths).unwrap();
   assert_eq!(
      relocated,
      paths.cache_dir.join("phencord-phoenix-helper.exe")
   );
   assert_eq!(fs::read(&relocated).unwrap(), b"MZ-helper");

   let outside_helper = root.join("other/phencord.exe");
   fs::create_dir_all(outside_helper.parent().unwrap()).unwrap();
   fs::write(&outside_helper, b"MZ-out").unwrap();
   let kept =
      phoenix_swap::relocate_helper_if_inside_target(&outside_helper, &target, &paths).unwrap();
   assert_eq!(kept, outside_helper);

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn fallback_rejects_combined_wasm_update_without_touching_builtin_plugins() {
   let root = temp_dir("fallback-wasm-failclosed");
   let home = root.join("home");
   let paths = PhencordPaths::from_root(home);
   paths.ensure_dirs().unwrap();

   let builtin_dir = paths.builtin_plugins_dir();
   fs::create_dir_all(&builtin_dir).unwrap();
   fs::write(builtin_dir.join("keep.wasm"), b"existing-wasm").unwrap();

   let stage_root = paths.cache_dir.join("staged-phoenix");
   let staged_target = stage_root.join("run-1");
   let target_root = root.join("Discord");
   fs::create_dir_all(&staged_target).unwrap();
   fs::create_dir_all(&target_root).unwrap();
   fs::write(target_root.join("ver.txt"), "old").unwrap();

   let staged_phencord = StagedFiles {
      loader:        paths.cache_dir.join("staged-update/libphencord.dylib"),
      launcher:      None,
      wasm_bundle:   Some(
         paths
            .cache_dir
            .join("staged-update/phencord-plugins-wasm.tar.gz"),
      ),
      wasm_manifest: None,
      wasm_sha256:   None,
   };

   let err = phoenix_swap::fallback_apply_phoenix_and_schedule_relaunch(
      &paths,
      &stage_root,
      &staged_target,
      &target_root,
      &target_root,
      Some(&staged_phencord),
   )
   .unwrap_err();
   assert!(
      format!("{err:#}").contains("apply-phoenix-update"),
      "unexpected error: {err:#}"
   );
   assert_eq!(
      fs::read(builtin_dir.join("keep.wasm")).unwrap(),
      b"existing-wasm"
   );
   assert_eq!(
      fs::read_to_string(target_root.join("ver.txt")).unwrap(),
      "old"
   );

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn sweeps_stale_phoenix_swap_siblings_and_leaves_live_dirs_alone() {
   let root = temp_dir("sweep-siblings");
   let stale_new = root.join(".phencord-phoenix-new-123-0");
   let stale_old = root.join(".phencord-phoenix-old-123-0");
   let live_app = root.join("Discord Development.app");
   fs::create_dir_all(&stale_new).unwrap();
   fs::create_dir_all(&stale_old).unwrap();
   fs::create_dir_all(&live_app).unwrap();

   // With a 5-minute min_age, brand-new directories are preserved.
   sweep_stale_phoenix_swap_siblings(&root, Duration::from_secs(300));
   assert!(stale_new.exists() && stale_old.exists() && live_app.exists());

   // With zero min_age, stale swap dirs are removed while live_app stays.
   sweep_stale_phoenix_swap_siblings(&root, Duration::ZERO);
   assert!(!stale_new.exists());
   assert!(!stale_old.exists());
   assert!(live_app.exists());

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
   phoenix_swap::spawn_unix_fallback_swap(
      99_999_999,
      &staged,
      &target,
      &backup,
      &relaunch_script,
      &stage_root,
      &root,
   )
   .unwrap();

   let deadline = std::time::Instant::now() + Duration::from_secs(5);
   // The shell makes the file first and writes into it a moment later.
   let relaunched = || fs::read_to_string(&marker).is_ok_and(|text| !text.is_empty());
   while !relaunched() && std::time::Instant::now() < deadline {
      std::thread::sleep(Duration::from_millis(50));
   }

   assert_eq!(fs::read_to_string(&marker).unwrap().trim(), "new");
   assert_eq!(fs::read_to_string(target.join("ver.txt")).unwrap(), "new");
   assert!(!backup.exists());
   assert!(!stage_root.exists());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn resolve_post_swap_relaunch_follows_new_executable_and_preserves_app_bundle() {
   let root = temp_dir("post-swap-relaunch");

   // Windows Dev -> Stable rename.
   let staged_win = root.join("staged-win");
   let target_win = root.join("phoenix");
   fs::create_dir_all(&staged_win).unwrap();
   fs::write(staged_win.join("Discord.exe"), b"MZ-stable").unwrap();
   assert_eq!(
      phoenix_swap::resolve_post_swap_relaunch(
         &staged_win,
         &target_win,
         &target_win.join("DiscordDevelopment.exe"),
      ),
      target_win.join("Discord.exe")
   );

   // Linux bin/discord-phoenix layout.
   let staged_lin = root.join("staged-lin");
   let target_lin = root.join("discord-phoenix");
   fs::create_dir_all(staged_lin.join("bin")).unwrap();
   fs::write(staged_lin.join("bin/discord-phoenix"), b"ELF").unwrap();
   assert_eq!(
      phoenix_swap::resolve_post_swap_relaunch(
         &staged_lin,
         &target_lin,
         &target_lin.join("DiscordDevelopment"),
      ),
      target_lin.join("bin/discord-phoenix")
   );

   // macOS `.app` bundle target stays the `.app` bundle.
   let app_bundle = root.join("Discord Development.app");
   assert_eq!(
      phoenix_swap::resolve_post_swap_relaunch(&staged_win, &app_bundle, &app_bundle),
      app_bundle
   );

   // Unix fallback scripts switch to `$7` only after the swap succeeds.
   for (macos_app, macos_paths) in [(true, true), (false, true), (false, false)] {
      let script = phoenix_swap::unix_fallback_swap_script(macos_app, macos_paths);
      assert!(script.contains("launch=\"$5\""), "script={script}");
      assert!(
         script.contains("if [ -e \"$7\" ]; then launch=\"$7\"; fi;"),
         "script={script}"
      );
      assert!(script.contains("\"$launch\""), "script={script}");
   }

   let _ = fs::remove_dir_all(&root);
}

#[cfg(target_os = "windows")]
#[test]
fn windows_fallback_script_launches_new_exe_on_swap_and_old_exe_on_rollback() {
   use std::{
      os::windows::process::CommandExt,
      process::{
         Command,
         Stdio,
      },
   };

   const CREATE_NO_WINDOW: u32 = 0x0800_0000;
   let clean = phencord_common::windows_shell::strip_verbatim_prefix;

   let run_ps = |staged: &Path,
                 target: &Path,
                 backup: &Path,
                 old_relaunch: &Path,
                 new_relaunch: &Path,
                 stage_root: &Path,
                 out_file: &Path| {
      // Shadow `Start-Process` so the real production fallback script runs
      // end-to-end without ever spawning a window or child process.
      let wrapped = format!(
         "function Start-Process {{ param([string]$FilePath) Set-Content -LiteralPath $env:PHENCORD_TEST_LAUNCHED -Value $FilePath -NoNewline }}; {}",
         phoenix_swap::WINDOWS_FALLBACK_SWAP_SCRIPT
      );
      let status = Command::new("powershell.exe")
         .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &wrapped,
         ])
         .env("PHENCORD_WAIT_PID", "99999999")
         .env("PHENCORD_STAGED_DIR", clean(staged))
         .env("PHENCORD_TARGET_DIR", clean(target))
         .env("PHENCORD_BACKUP_DIR", clean(backup))
         .env("PHENCORD_RELAUNCH_EXE", clean(old_relaunch))
         .env("PHENCORD_NEW_RELAUNCH_EXE", clean(new_relaunch))
         .env("PHENCORD_STAGE_ROOT", clean(stage_root))
         .env("PHENCORD_TEST_LAUNCHED", clean(out_file))
         .stdin(Stdio::null())
         .stdout(Stdio::null())
         .stderr(Stdio::null())
         .creation_flags(CREATE_NO_WINDOW)
         .status()
         .unwrap();
      assert!(status.success(), "powershell exited with {status}");
      fs::read_to_string(out_file).unwrap()
   };

   // Case 1: successful Dev -> Stable swap launches `Discord.exe`.
   let root = temp_dir("win-fallback-ok");
   let target = root.join("phoenix");
   let staged = root.join(".phencord-phoenix-new-1");
   let backup = root.join(".phencord-phoenix-old-1");
   let stage_root = root.join("stage-root");
   let launched_out = root.join("launched.txt");
   fs::create_dir_all(&target).unwrap();
   fs::create_dir_all(&staged).unwrap();
   fs::create_dir_all(&stage_root).unwrap();
   let old_exe = target.join("DiscordDevelopment.exe");
   fs::write(&old_exe, b"MZ-dev").unwrap();
   fs::write(staged.join("Discord.exe"), b"MZ-stable").unwrap();

   let new_relaunch = phoenix_swap::resolve_post_swap_relaunch(&staged, &target, &old_exe);
   assert_eq!(new_relaunch, target.join("Discord.exe"));
   let launched = run_ps(
      &staged,
      &target,
      &backup,
      &old_exe,
      &new_relaunch,
      &stage_root,
      &launched_out,
   );
   assert_eq!(PathBuf::from(launched.trim()), clean(&new_relaunch));
   assert!(target.join("Discord.exe").is_file());
   assert!(!old_exe.exists());
   assert!(!backup.exists());
   assert!(!stage_root.exists());
   let _ = fs::remove_dir_all(&root);

   // Case 2: failed swap rolls back the old folder and launches
   // `DiscordDevelopment.exe`.
   let root2 = temp_dir("win-fallback-rollback");
   let target2 = root2.join("phoenix");
   let missing_staged = root2.join(".phencord-phoenix-new-missing");
   let backup2 = root2.join(".phencord-phoenix-old-2");
   let stage_root2 = root2.join("stage-root");
   let launched_out2 = root2.join("launched.txt");
   fs::create_dir_all(&target2).unwrap();
   fs::create_dir_all(&stage_root2).unwrap();
   let old_exe2 = target2.join("DiscordDevelopment.exe");
   let expected_new2 = target2.join("Discord.exe");
   fs::write(&old_exe2, b"MZ-dev").unwrap();

   let launched2 = run_ps(
      &missing_staged,
      &target2,
      &backup2,
      &old_exe2,
      &expected_new2,
      &stage_root2,
      &launched_out2,
   );
   assert_eq!(PathBuf::from(launched2.trim()), clean(&old_exe2));
   assert!(
      old_exe2.is_file(),
      "old folder must be restored after failed swap"
   );
   assert!(!backup2.exists());
   let _ = fs::remove_dir_all(&root2);
}

#[test]
fn an_old_launcher_is_not_asked_to_swap_discord_stable_on_windows() {
   // As 0.3.12 prints it.
   let old = "Usage:\n  phencord apply-phoenix-update --pid <pid> --staged <staged_app_dir> --target \
              <live_app_dir> --relaunch <target>";
   let new =
      format!("{old}\n\nThe staged folder holds Discord.app, Discord.exe or bin/discord-phoenix.");
   assert!(!phoenix_swap::knows_stable_folder(old, true));
   assert!(phoenix_swap::knows_stable_folder(&new, true));
   assert!(phoenix_swap::knows_stable_folder(old, false));
}
