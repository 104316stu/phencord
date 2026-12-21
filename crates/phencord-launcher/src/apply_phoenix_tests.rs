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

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
   let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
   let dir = std::env::temp_dir().join(format!(
      "phencord-apply-phoenix-{label}-{}-{seq}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   dir
}

fn create_fake_phoenix_dir(dir: &Path, marker: &str) {
   let macos = dir.join("Contents/MacOS");
   fs::create_dir_all(&macos).unwrap();
   fs::write(macos.join("Discord Development"), marker.as_bytes()).unwrap();
   fs::write(dir.join("version.txt"), marker.as_bytes()).unwrap();
}

#[test]
fn parses_and_validates_apply_phoenix_args() {
   let v = |xs: &[&str]| xs.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
   assert!(parse_args(&v(&["--help"])).unwrap().is_none());

   let ok = parse_args(&v(&[
      "--pid",
      "42",
      "--staged",
      "/tmp/s",
      "--target",
      "/tmp/t",
      "--relaunch",
      "/tmp/t",
   ]))
   .unwrap()
   .unwrap();
   assert_eq!(ok.pid, 42);
   assert_eq!(ok.staged, PathBuf::from("/tmp/s"));
   assert_eq!(ok.target, PathBuf::from("/tmp/t"));
   assert_eq!(ok.relaunch, PathBuf::from("/tmp/t"));

   assert!(
      parse_args(&v(&[
         "--pid",
         "abc",
         "--staged",
         "a",
         "--target",
         "b",
         "--relaunch",
         "c",
      ]))
      .is_err()
   );
   assert!(parse_args(&v(&["--pid", "1", "--staged", "a", "--target", "b"])).is_err());
   assert!(
      parse_args(&v(&[
         "--pid",
         "1",
         "--staged",
         "a",
         "--target",
         "b",
         "--relaunch",
         "c",
         "--wasm-manifest",
         "m",
      ]))
      .is_err()
   );
   assert!(
      parse_args(&v(&[
         "--pid",
         "1",
         "--staged",
         "a",
         "--target",
         "b",
         "--relaunch",
         "c",
         "--unknown",
      ]))
      .is_err()
   );
}

#[test]
fn swaps_staged_phoenix_into_target_and_cleans_stage_root() {
   let root = temp_dir("swap-ok");
   let home = root.join("home");
   let paths = PhencordPaths::from_root(home);
   paths.ensure_dirs().unwrap();

   let staged = paths
      .cache_dir
      .join("staged-phoenix/run-1/Discord Development.app");
   let target = root.join("Applications/Discord Development.app");
   create_fake_phoenix_dir(&staged, "new-2.0.102100");
   create_fake_phoenix_dir(&target, "old-2.0.102043");

   let parsed = ApplyPhoenixArgs {
      pid:           0,
      staged:        staged.clone(),
      target:        target.clone(),
      relaunch:      target.clone(),
      wasm_bundle:   None,
      wasm_manifest: None,
      wasm_sha256:   None,
   };
   let mut relaunched: Option<PathBuf> = None;
   execute_apply_phoenix_with_relaunch(&parsed, &paths, Duration::from_secs(1), |p| {
      relaunched = Some(p.to_path_buf());
      Ok(())
   })
   .unwrap();

   assert_eq!(
      fs::read_to_string(target.join("version.txt")).unwrap(),
      "new-2.0.102100"
   );
   assert_eq!(relaunched.as_deref(), Some(target.as_path()));
   assert!(!paths.cache_dir.join("staged-phoenix").exists());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn rolls_back_target_and_names_backup_when_restore_fails() {
   let root = temp_dir("rollback");
   let staged = root.join("staged/Discord Development.app");
   let target = root.join("Applications/Discord Development.app");
   create_fake_phoenix_dir(&staged, "new-build");
   create_fake_phoenix_dir(&target, "old-build");

   // Successful rollback on commit failure.
   let err =
      swap_phoenix_dir_with_commit(&staged, &target, || bail!("simulated wasm commit failure"))
         .unwrap_err();
   assert!(format!("{err:#}").contains("rolled back"));
   assert_eq!(
      fs::read_to_string(target.join("version.txt")).unwrap(),
      "old-build"
   );
   assert_eq!(
      fs::read_to_string(staged.join("version.txt")).unwrap(),
      "new-build"
   );

   // Failed restore must NOT claim "(rolled back)" and MUST include backup
   // path.
   let mut calls = 0usize;
   let err2 = swap_phoenix_dir_with_commit_using(
      &staged,
      &target,
      |from, to| {
         calls += 1;
         match calls {
            1 => rename_dir_with_retry(from, to),
            2 => bail!("injected second rename failure"),
            _ => bail!("injected restore failure"),
         }
      },
      || Ok(()),
   )
   .unwrap_err();
   let msg = format!("{err2:#}");
   assert!(
      !msg.contains("(rolled back)") && msg.contains("previous install kept at"),
      "unexpected error: {msg}"
   );
   assert!(msg.contains(".phencord-phoenix-old-"), "msg={msg}");

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn failure_still_logs_error_and_relaunches_existing_discord() {
   let root = temp_dir("fail-relaunch");
   let home = root.join("home");
   let paths = PhencordPaths::from_root(home);
   paths.ensure_dirs().unwrap();

   let target = root.join("Applications/Discord Development.app");
   create_fake_phoenix_dir(&target, "old-2.0.102043");

   // Missing staged dir triggers failure before swap -> error must be logged
   // and target must still be relaunched so Discord does not disappear.
   let parsed = ApplyPhoenixArgs {
      pid:           0,
      staged:        paths.cache_dir.join("staged-phoenix/missing"),
      target:        target.clone(),
      relaunch:      target.clone(),
      wasm_bundle:   None,
      wasm_manifest: None,
      wasm_sha256:   None,
   };
   let mut relaunched = false;
   let res = execute_apply_phoenix_with_relaunch(&parsed, &paths, Duration::from_secs(1), |_| {
      relaunched = true;
      Ok(())
   });
   assert!(res.is_err());
   assert!(
      relaunched,
      "failed update must still relaunch intact Discord"
   );
   let log = fs::read_to_string(paths.logs_dir.join("apply-phoenix-update.log")).unwrap();
   assert!(log.contains("apply-phoenix-update failed"));

   let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn live_pid_aborts_swap_and_leaves_target_untouched() {
   use std::process::{
      Command,
      Stdio,
   };

   let root = temp_dir("live-pid");
   let home = root.join("home");
   let paths = PhencordPaths::from_root(home);
   paths.ensure_dirs().unwrap();

   let staged = paths
      .cache_dir
      .join("staged-phoenix/run-1/Discord Development.app");
   let target = root.join("Applications/Discord Development.app");
   create_fake_phoenix_dir(&staged, "new-2.0.102100");
   create_fake_phoenix_dir(&target, "old-2.0.102043");

   let mut child = Command::new("/bin/sleep")
      .arg("10")
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn()
      .unwrap();

   let parsed = ApplyPhoenixArgs {
      pid:           child.id(),
      staged:        staged.clone(),
      target:        target.clone(),
      relaunch:      target.clone(),
      wasm_bundle:   None,
      wasm_manifest: None,
      wasm_sha256:   None,
   };
   let mut relaunched = false;
   let err =
      execute_apply_phoenix_with_relaunch(&parsed, &paths, Duration::from_millis(250), |_| {
         relaunched = true;
         Ok(())
      })
      .unwrap_err();
   let _ = child.kill();
   let _ = child.wait();

   assert!(format!("{err:#}").contains("still running"));
   assert!(
      !relaunched,
      "must not spawn a second Discord instance while old PID is still alive"
   );
   assert_eq!(
      fs::read_to_string(target.join("version.txt")).unwrap(),
      "old-2.0.102043"
   );

   // Validation failure before swap while PID is STILL alive must also wait on
   // the old PID and skip relaunch instead of starting a duplicate instance.
   let mut child2 = Command::new("/bin/sleep")
      .arg("10")
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn()
      .unwrap();
   let bad_staged = ApplyPhoenixArgs {
      pid:           child2.id(),
      staged:        paths.cache_dir.join("staged-phoenix/missing"),
      target:        target.clone(),
      relaunch:      target.clone(),
      wasm_bundle:   None,
      wasm_manifest: None,
      wasm_sha256:   None,
   };
   let mut relaunched2 = false;
   let _ =
      execute_apply_phoenix_with_relaunch(&bad_staged, &paths, Duration::from_millis(250), |_| {
         relaunched2 = true;
         Ok(())
      });
   let _ = child2.kill();
   let _ = child2.wait();
   assert!(
      !relaunched2,
      "validation failure must wait on old PID and skip relaunch if still alive"
   );

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_staged_outside_cache_non_phoenix_target_bad_relaunch_and_symlinks() {
   let root = temp_dir("security");
   let home = root.join("home");
   let paths = PhencordPaths::from_root(home);
   paths.ensure_dirs().unwrap();
   fs::create_dir_all(paths.cache_dir.join("staged-phoenix")).unwrap();

   let outside_staged = root.join("outside/Discord Development.app");
   create_fake_phoenix_dir(&outside_staged, "new");
   assert!(validate_staged_phoenix_dir(&paths, &outside_staged).is_err());

   let empty_staged = paths.cache_dir.join("staged-phoenix/empty");
   fs::create_dir_all(&empty_staged).unwrap();
   assert!(validate_staged_phoenix_dir(&paths, &empty_staged).is_err());

   let valid_staged = paths.cache_dir.join("staged-phoenix/ok");
   create_fake_phoenix_dir(&valid_staged, "new");
   let (_, canon_staged) = validate_staged_phoenix_dir(&paths, &valid_staged).unwrap();
   let non_phoenix_target = root.join("random-folder");
   fs::create_dir_all(&non_phoenix_target).unwrap();
   assert!(validate_target_phoenix_dir(&non_phoenix_target, &canon_staged).is_err());

   // `--relaunch` validation: target or inside target accepted; outside or
   // parent-dir traversal rejected.
   let real_target = root.join("real-target.app");
   create_fake_phoenix_dir(&real_target, "old");
   assert!(validate_relaunch_path(&real_target, &real_target).is_ok());
   assert!(
      validate_relaunch_path(
         &real_target.join("Contents/MacOS/Discord Development"),
         &real_target
      )
      .is_ok()
   );
   assert!(validate_relaunch_path(&root.join("other-bin"), &real_target).is_err());
   assert!(validate_relaunch_path(&real_target.join("../other-bin"), &real_target).is_err());

   #[cfg(unix)]
   {
      let sym_target = root.join("sym-target.app");
      std::os::unix::fs::symlink(&real_target, &sym_target).unwrap();
      assert!(validate_target_phoenix_dir(&sym_target, &canon_staged).is_err());
      let trailing = PathBuf::from(format!("{}/", sym_target.display()));
      assert!(validate_target_phoenix_dir(&trailing, &canon_staged).is_err());
   }

   let _ = fs::remove_dir_all(&root);
}
