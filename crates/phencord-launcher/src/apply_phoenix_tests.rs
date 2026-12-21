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
      "/tmp/r",
   ]))
   .unwrap()
   .unwrap();
   assert_eq!(ok.pid, 42);
   assert_eq!(ok.staged, PathBuf::from("/tmp/s"));
   assert_eq!(ok.target, PathBuf::from("/tmp/t"));
   assert_eq!(ok.relaunch, PathBuf::from("/tmp/r"));

   assert!(parse_args(&v(&["--pid", "abc", "--staged", "a", "--target", "b", "--relaunch", "c"])).is_err());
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
   run_apply_phoenix_with_paths(&parsed, &paths).unwrap();

   assert_eq!(
      fs::read_to_string(target.join("version.txt")).unwrap(),
      "new-2.0.102100"
   );
   assert!(!paths.cache_dir.join("staged-phoenix").exists());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn rolls_back_target_when_post_swap_commit_fails() {
   let root = temp_dir("rollback");
   let staged = root.join("staged/Discord Development.app");
   let target = root.join("Applications/Discord Development.app");
   create_fake_phoenix_dir(&staged, "new-build");
   create_fake_phoenix_dir(&target, "old-build");

   let err = swap_phoenix_dir_with_commit(&staged, &target, || {
      bail!("simulated wasm commit failure")
   })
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

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_staged_outside_cache_non_phoenix_target_and_symlinks() {
   let root = temp_dir("security");
   let home = root.join("home");
   let paths = PhencordPaths::from_root(home);
   paths.ensure_dirs().unwrap();
   fs::create_dir_all(paths.cache_dir.join("staged-phoenix")).unwrap();

   // Staged dir outside cache/staged-phoenix -> rejected.
   let outside_staged = root.join("outside/Discord Development.app");
   create_fake_phoenix_dir(&outside_staged, "new");
   assert!(validate_staged_phoenix_dir(&paths, &outside_staged).is_err());

   // Staged dir inside cache/staged-phoenix without Phoenix exe -> rejected.
   let empty_staged = paths.cache_dir.join("staged-phoenix/empty");
   fs::create_dir_all(&empty_staged).unwrap();
   assert!(validate_staged_phoenix_dir(&paths, &empty_staged).is_err());

   // Valid staged dir, but target dir has no Phoenix executable -> rejected.
   let valid_staged = paths.cache_dir.join("staged-phoenix/ok");
   create_fake_phoenix_dir(&valid_staged, "new");
   let (_, canon_staged) = validate_staged_phoenix_dir(&paths, &valid_staged).unwrap();
   let non_phoenix_target = root.join("random-folder");
   fs::create_dir_all(&non_phoenix_target).unwrap();
   assert!(validate_target_phoenix_dir(&non_phoenix_target, &canon_staged).is_err());

   #[cfg(unix)]
   {
      let real_target = root.join("real-target.app");
      create_fake_phoenix_dir(&real_target, "old");
      let sym_target = root.join("sym-target.app");
      std::os::unix::fs::symlink(&real_target, &sym_target).unwrap();
      assert!(validate_target_phoenix_dir(&sym_target, &canon_staged).is_err());
      let trailing = PathBuf::from(format!("{}/", sym_target.display()));
      assert!(validate_target_phoenix_dir(&trailing, &canon_staged).is_err());
   }

   let _ = fs::remove_dir_all(&root);
}
