//! Unit tests for `phencord apply-update --wasm-bundle` validation, atomic
//! swap, rollback, and cleanup.

use std::{
   env,
   fs,
   path::PathBuf,
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
};

use flate2::{
   Compression,
   write::GzEncoder,
};
use phencord_updater::{
   BuiltinPluginEntry,
   BuiltinPluginManifest,
   WASM_COMPONENT_MAGIC,
   WASM_MANIFEST_ASSET_NAME,
   WASM_MANIFEST_SCHEMA_VERSION,
};
use tar::{
   Builder,
   EntryType,
   Header,
};

use super::*;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
   let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
   let dir = env::temp_dir().join(format!(
      "phencord-apply-update-test-{label}-{}-{seq}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   dir
}

fn sha256_hex(bytes: &[u8]) -> String {
   let digest = phencord_common::paths::sha256_bytes(bytes);
   let mut s = String::with_capacity(64);
   for b in digest {
      use std::fmt::Write as _;
      let _ = write!(s, "{b:02x}");
   }
   s
}

fn fake_component(tag: &[u8]) -> Vec<u8> {
   let mut out = WASM_COMPONENT_MAGIC.to_vec();
   out.extend_from_slice(tag);
   out
}

fn build_valid_wasm_tar_gz(plugins: &[(&str, &str, Vec<u8>)]) -> (Vec<u8>, Vec<u8>) {
   let entries: Vec<BuiltinPluginEntry> = plugins
      .iter()
      .map(|(id, file, data)| {
         BuiltinPluginEntry {
            id:          (*id).to_owned(),
            file:        (*file).to_owned(),
            version:     "1.0.0".to_owned(),
            wit_version: "0.1.0".to_owned(),
            size:        data.len() as u64,
            sha256:      sha256_hex(data),
            grants:      Vec::new(),
         }
      })
      .collect();
   let manifest = serde_json::to_vec(&BuiltinPluginManifest {
      schema_version:   WASM_MANIFEST_SCHEMA_VERSION,
      phencord_version: Some("0.1.0".to_owned()),
      plugins:          entries,
   })
   .unwrap();

   let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
   {
      let mut tar = Builder::new(&mut gz);
      let mut mhdr = Header::new_gnu();
      mhdr.set_entry_type(EntryType::Regular);
      mhdr.set_mode(0o644);
      mhdr.set_size(manifest.len() as u64);
      mhdr.set_path(WASM_MANIFEST_ASSET_NAME).unwrap();
      mhdr.set_cksum();
      tar.append(&mhdr, manifest.as_slice()).unwrap();

      for (_, file, data) in plugins {
         let mut hdr = Header::new_gnu();
         hdr.set_entry_type(EntryType::Regular);
         hdr.set_mode(0o644);
         hdr.set_size(data.len() as u64);
         hdr.set_path(file).unwrap();
         hdr.set_cksum();
         tar.append(&hdr, data.as_slice()).unwrap();
      }
      tar.finish().unwrap();
   }
   (gz.finish().unwrap(), manifest)
}

#[test]
fn parse_apply_args_validates_wasm_flags_and_keeps_legacy_compat() {
   let base = vec![
      "--pid".to_owned(),
      "0".to_owned(),
      "--src".to_owned(),
      "/tmp/new.dylib".to_owned(),
      "--dst".to_owned(),
      "/tmp/live.dylib".to_owned(),
      "--relaunch".to_owned(),
      "/tmp/app".to_owned(),
   ];

   // Legacy invocation omitting all WASM flags still parses cleanly.
   let legacy = parse_apply_args(&base).unwrap().unwrap();
   assert!(legacy.wasm_bundle.is_none());
   assert!(legacy.wasm_manifest.is_none());
   assert!(legacy.wasm_sha256.is_none());

   // --wasm-manifest without --wasm-bundle is rejected.
   let mut bad_manifest = base.clone();
   bad_manifest.extend(["--wasm-manifest".to_owned(), "/tmp/m.json".to_owned()]);
   assert!(parse_apply_args(&bad_manifest).is_err());

   // --wasm-sha256 without --wasm-bundle is rejected.
   let mut bad_sha = base.clone();
   bad_sha.extend(["--wasm-sha256".to_owned(), "a".repeat(64)]);
   assert!(parse_apply_args(&bad_sha).is_err());

   // Full WASM flags parse cleanly.
   let mut full = base;
   full.extend([
      "--wasm-bundle".to_owned(),
      "/tmp/b.tar.gz".to_owned(),
      "--wasm-manifest".to_owned(),
      "/tmp/m.json".to_owned(),
      "--wasm-sha256".to_owned(),
      "b".repeat(64),
   ]);
   let parsed = parse_apply_args(&full).unwrap().unwrap();
   assert_eq!(parsed.wasm_bundle, Some(PathBuf::from("/tmp/b.tar.gz")));
   assert_eq!(parsed.wasm_manifest, Some(PathBuf::from("/tmp/m.json")));
   assert_eq!(parsed.wasm_sha256, Some("b".repeat(64)));
}

#[test]
fn apply_update_rejects_bad_wasm_bundle_before_touching_live_loader() {
   let root = temp_dir("bad-wasm");
   let paths = PhencordPaths::from_root(root.join("home"));
   paths.ensure_dirs().unwrap();
   let stage = paths.cache_dir.join("staged-update");
   fs::create_dir_all(&stage).unwrap();

   let real_bin = fs::read(env::current_exe().unwrap()).unwrap();
   let src = stage.join("new.bin");
   let dst = root.join("live.bin");
   let bundle = stage.join("phencord-plugins-wasm.tar.gz");
   fs::write(&src, &real_bin).unwrap();
   fs::write(&dst, b"OLD-LIVE-LOADER").unwrap();
   fs::write(&bundle, b"not-a-valid-gzip-archive").unwrap();

   let args = ApplyUpdateArgs {
      pid:           0,
      src:           src.clone(),
      dst:           dst.clone(),
      relaunch:      dst.clone(),
      launcher_src:  None,
      launcher_dst:  None,
      wasm_bundle:   Some(bundle.clone()),
      wasm_manifest: None,
      wasm_sha256:   Some("0".repeat(64)),
   };

   assert!(run_apply_update_with_paths(&args, &paths).is_err());
   assert_eq!(fs::read(&dst).unwrap(), b"OLD-LIVE-LOADER");
   assert!(src.exists());
   assert!(bundle.exists());
   assert!(!paths.builtin_plugins_dir().exists());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn apply_update_swaps_loader_and_wasm_bundle_cleans_stage_and_rolls_back_on_error() {
   let root = temp_dir("swap-ok");
   let paths = PhencordPaths::from_root(root.join("home"));
   paths.ensure_dirs().unwrap();
   let user_plugin = paths.plugins_dir.join("user.wasm");
   fs::write(&user_plugin, b"USER-WASM").unwrap();

   let stage = paths.cache_dir.join("staged-update");
   fs::create_dir_all(&stage).unwrap();

   let real_bin = fs::read(env::current_exe().unwrap()).unwrap();
   let comp = fake_component(b"bundled-v1");
   let (bundle_bytes, manifest_bytes) =
      build_valid_wasm_tar_gz(&[("demo", "demo.wasm", comp.clone())]);
   let bundle_sha = sha256_hex(&bundle_bytes);

   let src = stage.join("new.bin");
   let dst = root.join("live.bin");
   let bundle = stage.join("phencord-plugins-wasm.tar.gz");
   let manifest = stage.join("plugins-manifest.json");
   fs::write(&src, &real_bin).unwrap();
   fs::write(&dst, b"OLD-LIVE-LOADER").unwrap();
   fs::write(&bundle, &bundle_bytes).unwrap();
   fs::write(&manifest, &manifest_bytes).unwrap();

   let args = ApplyUpdateArgs {
      pid:           0,
      src:           src.clone(),
      dst:           dst.clone(),
      relaunch:      dst.clone(),
      launcher_src:  None,
      launcher_dst:  None,
      wasm_bundle:   Some(bundle.clone()),
      wasm_manifest: Some(manifest.clone()),
      wasm_sha256:   Some(bundle_sha),
   };

   run_apply_update_with_paths(&args, &paths).unwrap();
   assert_eq!(
      fs::read(paths.builtin_plugins_dir().join("demo.wasm")).unwrap(),
      comp
   );
   assert_eq!(fs::read(&user_plugin).unwrap(), b"USER-WASM");
   assert!(!src.exists());
   assert!(!bundle.exists());
   assert!(!manifest.exists());
   assert!(!stage.exists());
   // Swapped binary is valid (note: macOS codesign may adjust signature bytes).
   assert!(fs::metadata(&dst).unwrap().len() >= real_bin.len() as u64 / 2);

   // Rollback test: simulated WASM commit failure restores previous live
   // loader.
   let rollback_dir = root.join("rollback");
   fs::create_dir_all(&rollback_dir).unwrap();
   let rb_src = rollback_dir.join("new.bin");
   let rb_dst = rollback_dir.join("live.bin");
   fs::write(&rb_src, &real_bin).unwrap();
   fs::write(&rb_dst, b"PREVIOUS-LOADER-BYTES").unwrap();

   let err = apply_loader_and_wasm_with(&rb_src, &rb_dst, &real_bin, None, None, None, || {
      bail!("simulated builtin plugin swap failure")
   })
   .unwrap_err();
   assert!(format!("{err:#}").contains("rolled back loader"));
   assert_eq!(fs::read(&rb_dst).unwrap(), b"PREVIOUS-LOADER-BYTES");
   assert!(rb_src.exists());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn apply_update_rejects_external_wasm_paths_and_leaves_files_untouched() {
   let root = temp_dir("containment");
   let paths = PhencordPaths::from_root(root.join("home"));
   paths.ensure_dirs().unwrap();
   let stage = paths.cache_dir.join("staged-update");
   fs::create_dir_all(&stage).unwrap();

   let real_bin = fs::read(env::current_exe().unwrap()).unwrap();
   let comp = fake_component(b"containment-v1");
   let (bundle_bytes, manifest_bytes) = build_valid_wasm_tar_gz(&[("demo", "demo.wasm", comp)]);
   let bundle_sha = sha256_hex(&bundle_bytes);

   let src = stage.join("new.bin");
   let dst = root.join("live.bin");
   fs::write(&src, &real_bin).unwrap();
   fs::write(&dst, b"OLD-LIVE-LOADER").unwrap();

   // Valid bundle placed outside `cache/staged-update` (even inside a decoy
   // directory literally named `staged-update`).
   let decoy_dir = root.join("other").join("staged-update");
   fs::create_dir_all(&decoy_dir).unwrap();
   let external_bundle = decoy_dir.join("phencord-plugins-wasm.tar.gz");
   let external_manifest = decoy_dir.join("plugins-manifest.json");
   fs::write(&external_bundle, &bundle_bytes).unwrap();
   fs::write(&external_manifest, &manifest_bytes).unwrap();

   let ext_args = ApplyUpdateArgs {
      pid:           0,
      src:           src.clone(),
      dst:           dst.clone(),
      relaunch:      dst.clone(),
      launcher_src:  None,
      launcher_dst:  None,
      wasm_bundle:   Some(external_bundle.clone()),
      wasm_manifest: None,
      wasm_sha256:   Some(bundle_sha.clone()),
   };
   assert!(run_apply_update_with_paths(&ext_args, &paths).is_err());
   assert!(
      external_bundle.exists(),
      "external bundle must never be deleted"
   );
   assert_eq!(fs::read(&dst).unwrap(), b"OLD-LIVE-LOADER");

   // Staged bundle paired with external manifest must fail without touching
   // either.
   let staged_bundle = stage.join("phencord-plugins-wasm.tar.gz");
   fs::write(&staged_bundle, &bundle_bytes).unwrap();
   let ext_manifest_args = ApplyUpdateArgs {
      pid:           0,
      src:           src.clone(),
      dst:           dst.clone(),
      relaunch:      dst.clone(),
      launcher_src:  None,
      launcher_dst:  None,
      wasm_bundle:   Some(staged_bundle.clone()),
      wasm_manifest: Some(external_manifest.clone()),
      wasm_sha256:   Some(bundle_sha.clone()),
   };
   assert!(run_apply_update_with_paths(&ext_manifest_args, &paths).is_err());
   assert!(
      external_manifest.exists(),
      "external manifest must never be deleted"
   );
   assert!(staged_bundle.exists());
   assert_eq!(fs::read(&dst).unwrap(), b"OLD-LIVE-LOADER");

   // Direct cleanup helper also refuses to delete files outside canon_stage.
   let canon_stage = fs::canonicalize(&stage).unwrap();
   cleanup_contained_staged_file(&external_bundle, &canon_stage);
   assert!(external_bundle.exists());
   assert!(decoy_dir.exists());

   // Symlink inside `cache/staged-update` pointing to external bundle is
   // rejected.
   #[cfg(unix)]
   {
      let link_bundle = stage.join("link.tar.gz");
      std::os::unix::fs::symlink(&external_bundle, &link_bundle).unwrap();
      let sym_args = ApplyUpdateArgs {
         pid:           0,
         src:           src.clone(),
         dst:           dst.clone(),
         relaunch:      dst.clone(),
         launcher_src:  None,
         launcher_dst:  None,
         wasm_bundle:   Some(link_bundle),
         wasm_manifest: None,
         wasm_sha256:   Some(bundle_sha),
      };
      assert!(run_apply_update_with_paths(&sym_args, &paths).is_err());
      assert!(external_bundle.exists());
      assert_eq!(fs::read(&dst).unwrap(), b"OLD-LIVE-LOADER");
   }

   let _ = fs::remove_dir_all(&root);
}

/// Longer than any of these tests takes when nothing is wrong.
const LONG: Duration = Duration::from_secs(10);

#[test]
fn update_goes_on_during_the_search_and_discord_waits_for_both() {
   use std::sync::{
      Arc,
      atomic::AtomicBool,
   };

   let (update_is_over, heard) = mpsc::channel();
   let found = Arc::new(AtomicBool::new(false));
   let search = {
      let found = Arc::clone(&found);
      move || {
         if heard.recv_timeout(LONG).is_ok() {
            thread::sleep(Duration::from_millis(50));
            found.store(true, Ordering::Release);
         }
      }
   };
   update_beside_search(search, LONG, || Ok(update_is_over.send(())?)).unwrap();
   assert!(found.load(Ordering::Acquire));
}

#[test]
fn search_that_does_not_end_is_left_behind() {
   let (search_ends, wait) = mpsc::channel::<()>();
   let search = move || {
      let _ = wait.recv_timeout(LONG);
   };
   update_beside_search(search, Duration::from_millis(50), || Ok(())).unwrap();
   assert!(
      search_ends.send(()).is_ok(),
      "waited until the search ended"
   );
}

#[test]
fn failed_search_does_not_hold_the_update_and_a_failed_update_stays_one() {
   let started = Instant::now();
   update_beside_search(|| panic!("a search that fails"), LONG, || Ok(())).unwrap();
   let (_search_ends, wait) = mpsc::channel::<()>();
   let search = move || {
      let _ = wait.recv_timeout(LONG);
   };
   assert!(update_beside_search(search, LONG, || bail!("no space left")).is_err());
   assert!(started.elapsed() < LONG);
}
