//! Security and lifecycle tests for built-in WASM plugin bundle syncing.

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
      "phencord-wasm-bundle-test-{label}-{}-{seq}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   dir
}

fn fake_component(tag: &[u8]) -> Vec<u8> {
   let mut out = WASM_COMPONENT_MAGIC.to_vec();
   out.extend_from_slice(tag);
   out
}

fn build_manifest_json(plugins: &[(&str, &str, &[u8])]) -> Vec<u8> {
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
            grants:      vec!["gateway".to_owned()],
         }
      })
      .collect();
   serde_json::to_vec(&BuiltinPluginManifest {
      schema_version:   WASM_MANIFEST_SCHEMA_VERSION,
      phencord_version: Some("0.1.0".to_owned()),
      plugins:          entries,
   })
   .unwrap()
}

fn build_raw_tar_gz(entries: &[(&str, EntryType, &[u8], Option<&str>)]) -> Vec<u8> {
   let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
   {
      let mut tar = Builder::new(&mut gz);
      for &(name, etype, data, link_target) in entries {
         let mut hdr = Header::new_gnu();
         hdr.set_entry_type(etype);
         hdr.set_mode(0o644);
         hdr.set_size(data.len() as u64);
         let raw = hdr.as_gnu_mut().unwrap();
         let nb = name.as_bytes();
         let n = nb.len().min(raw.name.len());
         raw.name[..n].copy_from_slice(&nb[..n]);
         if let Some(target) = link_target {
            let tb = target.as_bytes();
            let m = tb.len().min(raw.linkname.len());
            raw.linkname[..m].copy_from_slice(&tb[..m]);
         }
         hdr.set_cksum();
         tar.append(&hdr, data).unwrap();
      }
      tar.finish().unwrap();
   }
   gz.finish().unwrap()
}

fn build_valid_bundle(plugins: &[(&str, &str, Vec<u8>)], dot_slash: bool) -> (Vec<u8>, Vec<u8>) {
   let refs: Vec<(&str, &str, &[u8])> = plugins
      .iter()
      .map(|(id, file, data)| (*id, *file, data.as_slice()))
      .collect();
   let manifest = build_manifest_json(&refs);
   let mut owned_names = Vec::new();
   let mut entries: Vec<(String, EntryType, &[u8])> = Vec::new();
   if dot_slash {
      entries.push((".".to_owned(), EntryType::Directory, b""));
   }
   let manifest_name = if dot_slash {
      format!("./{WASM_MANIFEST_ASSET_NAME}")
   } else {
      WASM_MANIFEST_ASSET_NAME.to_owned()
   };
   owned_names.push(manifest_name.clone());
   entries.push((manifest_name, EntryType::Regular, manifest.as_slice()));
   for (_, file, data) in plugins {
      let name = if dot_slash {
         format!("./{file}")
      } else {
         (*file).to_owned()
      };
      owned_names.push(name.clone());
      entries.push((name, EntryType::Regular, data.as_slice()));
   }
   let borrowed: Vec<(&str, EntryType, &[u8], Option<&str>)> = entries
      .iter()
      .map(|(name, etype, data)| (name.as_str(), *etype, *data, None))
      .collect();
   (build_raw_tar_gz(&borrowed), manifest)
}

#[test]
fn bundle_is_read_by_plugin_id_when_it_verifies() {
   let [one, two] = [b"one", b"two"].map(|tag| fake_component(tag));
   let (bundle, _) = build_valid_bundle(
      &[
         ("alpha", "a.wasm", one.clone()),
         ("beta", "b.wasm", two.clone()),
      ],
      false,
   );
   assert_eq!(
      read_builtin_plugins(&bundle).unwrap(),
      BTreeMap::from([
         ("alpha".to_owned(), one.clone()),
         ("beta".to_owned(), two.clone())
      ])
   );

   assert!(read_builtin_plugins(b"not a bundle").is_err());
   let manifest = build_manifest_json(&[("alpha", "a.wasm", &one)]);
   let replaced = build_raw_tar_gz(&[
      (
         WASM_MANIFEST_ASSET_NAME,
         EntryType::Regular,
         &manifest,
         None,
      ),
      ("a.wasm", EntryType::Regular, &two, None),
   ]);
   assert!(read_builtin_plugins(&replaced).is_err());
}

#[test]
fn roundtrip_install_supports_flat_and_dot_slash_entries_with_0700_0600_perms() {
   for dot_slash in [false, true] {
      let root = temp_dir(if dot_slash { "dotslash" } else { "flat" });
      let paths = PhencordPaths::from_root(root.clone());
      let p1 = fake_component(b"plugin-one-v1");
      let p2 = fake_component(b"plugin-two-v1");
      let (bundle, manifest) = build_valid_bundle(
         &[
            ("alpha", "alpha.wasm", p1.clone()),
            ("beta", "beta.wasm", p2.clone()),
         ],
         dot_slash,
      );
      let sha = sha256_hex(&bundle);

      let status =
         sync_builtin_plugins_from_bundle(&paths, &bundle, Some(&sha), Some(&manifest), false)
            .unwrap();
      assert_eq!(status, SyncStatus::Installed);

      let builtin = paths.builtin_plugins_dir();
      assert_eq!(fs::read(builtin.join("alpha.wasm")).unwrap(), p1);
      assert_eq!(fs::read(builtin.join("beta.wasm")).unwrap(), p2);
      assert_eq!(
         fs::read(builtin.join(WASM_MANIFEST_ASSET_NAME)).unwrap(),
         manifest
      );
      assert_eq!(
         fs::read_to_string(builtin.join(BUNDLE_SHA256_STAMP_FILE)).unwrap(),
         sha
      );

      #[cfg(unix)]
      {
         use std::os::unix::fs::PermissionsExt;
         assert_eq!(
            fs::metadata(&builtin).unwrap().permissions().mode() & 0o777,
            0o700
         );
         for fname in [
            "alpha.wasm",
            "beta.wasm",
            WASM_MANIFEST_ASSET_NAME,
            BUNDLE_SHA256_STAMP_FILE,
         ] {
            assert_eq!(
               fs::metadata(builtin.join(fname))
                  .unwrap()
                  .permissions()
                  .mode()
                  & 0o777,
               0o600,
               "expected 0600 on {fname}"
            );
         }
      }

      let _ = fs::remove_dir_all(&root);
   }
}

#[test]
fn rejects_bad_sha256_before_gzip_decode_and_leaves_disk_untouched() {
   let root = temp_dir("bad-sha");
   let paths = PhencordPaths::from_root(root.clone());
   let not_even_gzip = b"corrupted-not-gzip-payload";
   let wrong_sha = "0".repeat(64);

   let err = sync_builtin_plugins_from_bundle(&paths, not_even_gzip, Some(&wrong_sha), None, false)
      .unwrap_err();
   assert!(
      err.to_string().contains("SHA-256 mismatch"),
      "must reject SHA-256 before gzip header/decoder: {err}"
   );
   assert!(!paths.builtin_plugins_dir().exists());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_tar_slip_subdirectories_dotfiles_and_special_entry_types() {
   let root = temp_dir("tar-slip");
   let paths = PhencordPaths::from_root(root.clone());
   let comp = fake_component(b"safe");
   let manifest = build_manifest_json(&[("p", "p.wasm", &comp)]);

   let bad_paths = [
      "../evil.wasm",
      "sub/p.wasm",
      "/etc/passwd",
      "a\\b.wasm",
      "C:p.wasm",
      "foo\0bar.wasm",
      ".hidden.wasm",
      "README.md",
      "p.wasm/",
   ];
   for bad in bad_paths {
      let bundle = build_raw_tar_gz(&[
         (
            WASM_MANIFEST_ASSET_NAME,
            EntryType::Regular,
            &manifest,
            None,
         ),
         (bad, EntryType::Regular, &comp, None),
      ]);
      assert!(
         sync_builtin_plugins_from_bundle(&paths, &bundle, None, None, false).is_err(),
         "expected bad path {bad:?} to be rejected"
      );
   }

   for (label, etype, link) in [
      ("sym.wasm", EntryType::Symlink, Some("/etc/passwd")),
      ("hard.wasm", EntryType::Link, Some("p.wasm")),
      ("pipe.wasm", EntryType::Fifo, None),
      ("chr.wasm", EntryType::Char, None),
      ("blk.wasm", EntryType::Block, None),
   ] {
      let bundle = build_raw_tar_gz(&[
         (
            WASM_MANIFEST_ASSET_NAME,
            EntryType::Regular,
            &manifest,
            None,
         ),
         ("p.wasm", EntryType::Regular, &comp, None),
         (label, etype, b"", link),
      ]);
      assert!(
         sync_builtin_plugins_from_bundle(&paths, &bundle, None, None, false).is_err(),
         "expected special entry {etype:?} to be rejected"
      );
   }

   let non_utf8_raw = {
      let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
      {
         let mut tar = Builder::new(&mut gz);
         let mut hdr = Header::new_gnu();
         hdr.set_entry_type(EntryType::Regular);
         hdr.set_mode(0o644);
         hdr.set_size(comp.len() as u64);
         let raw = hdr.as_gnu_mut().unwrap();
         let bad_name = b"\xff\xfe.wasm";
         raw.name[..bad_name.len()].copy_from_slice(bad_name);
         hdr.set_cksum();
         tar.append(&hdr, comp.as_slice()).unwrap();
         tar.finish().unwrap();
      }
      gz.finish().unwrap()
   };
   assert!(sync_builtin_plugins_from_bundle(&paths, &non_utf8_raw, None, None, false).is_err());
   assert!(!paths.builtin_plugins_dir().exists());
   let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_gzip_bomb_and_size_and_entry_count_caps() {
   let root = temp_dir("caps");
   let paths = PhencordPaths::from_root(root.clone());

   // Compressed bundle over MAX_WASM_BUNDLE_BYTES fails before gzip decode.
   let oversized = vec![0u8; MAX_WASM_BUNDLE_BYTES + 1];
   let err = sync_builtin_plugins_from_bundle(&paths, &oversized, None, None, false).unwrap_err();
   assert!(err.to_string().contains("safety limit"), "got: {err}");

   // Stream exceeding BoundedReader limit (compressed zero-filled component).
   let big_comp = fake_component(&vec![0u8; 64 * 1024]);
   let (bomb_bundle, _) = build_valid_bundle(&[("big", "big.wasm", big_comp)], false);
   let err = verify_and_extract_bundle(&bomb_bundle, None, None, 16 * 1024).unwrap_err();
   assert!(
      format!("{err:#}").contains("safety limit"),
      "expected BoundedReader limit error, got: {err:#}"
   );

   // Single .wasm over MAX_WASM_COMPONENT_BYTES.
   let too_big_wasm = fake_component(&vec![0u8; MAX_WASM_COMPONENT_BYTES]);
   let (too_big_bundle, _) = build_valid_bundle(&[("huge", "huge.wasm", too_big_wasm)], false);
   let err =
      sync_builtin_plugins_from_bundle(&paths, &too_big_bundle, None, None, false).unwrap_err();
   assert!(err.to_string().contains("safety limit"), "got: {err}");

   // Manifest over MAX_WASM_MANIFEST_BYTES.
   let mut huge_manifest = vec![b' '; MAX_WASM_MANIFEST_BYTES + 1];
   huge_manifest[0] = b'{';
   huge_manifest[MAX_WASM_MANIFEST_BYTES] = b'}';
   let huge_manifest_bundle = build_raw_tar_gz(&[(
      WASM_MANIFEST_ASSET_NAME,
      EntryType::Regular,
      &huge_manifest,
      None,
   )]);
   let err = sync_builtin_plugins_from_bundle(&paths, &huge_manifest_bundle, None, None, false)
      .unwrap_err();
   assert!(err.to_string().contains("safety limit"), "got: {err}");

   // Entry count over MAX_WASM_ENTRIES.
   let comp = fake_component(b"x");
   let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
   {
      let mut tar = Builder::new(&mut gz);
      for i in 0..=MAX_WASM_ENTRIES {
         let mut hdr = Header::new_gnu();
         hdr.set_entry_type(EntryType::Regular);
         hdr.set_mode(0o644);
         hdr.set_size(comp.len() as u64);
         let name = format!("p{i}.wasm");
         let raw = hdr.as_gnu_mut().unwrap();
         raw.name[..name.len()].copy_from_slice(name.as_bytes());
         hdr.set_cksum();
         tar.append(&hdr, comp.as_slice()).unwrap();
      }
      tar.finish().unwrap();
   }
   let many_entries = gz.finish().unwrap();
   let err =
      sync_builtin_plugins_from_bundle(&paths, &many_entries, None, None, false).unwrap_err();
   assert!(
      err.to_string().contains("maximum entry count"),
      "got: {err}"
   );

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_non_component_magic_and_manifest_mismatches() {
   let root = temp_dir("magic-manifest");
   let paths = PhencordPaths::from_root(root.clone());

   let bad_payloads: &[(&str, &[u8])] = &[
      ("core-module", b"\x00asm\x01\x00\x00\x00payload"),
      ("macho", &[0xCF, 0xFA, 0xED, 0xFE, 0, 0, 0, 0, 1]),
      ("elf", b"\x7fELF\x02\x01\x01\x00rest"),
      ("pe", b"MZ\x90\x00\x03\x00\x00\x00rest"),
      ("script", b"#!/bin/sh\necho nope\n"),
      ("truncated", b"\x00asm\x0d"),
   ];
   for (label, bad_bytes) in bad_payloads {
      let manifest = build_manifest_json(&[("bad", "bad.wasm", bad_bytes)]);
      let bundle = build_raw_tar_gz(&[
         (
            WASM_MANIFEST_ASSET_NAME,
            EntryType::Regular,
            &manifest,
            None,
         ),
         ("bad.wasm", EntryType::Regular, bad_bytes, None),
      ]);
      assert!(
         sync_builtin_plugins_from_bundle(&paths, &bundle, None, None, false).is_err(),
         "expected {label} magic to be rejected"
      );
   }

   let good = fake_component(b"good");
   let good_manifest = build_manifest_json(&[("good", "good.wasm", &good)]);

   // Missing manifest.
   let no_manifest = build_raw_tar_gz(&[("good.wasm", EntryType::Regular, &good, None)]);
   assert!(sync_builtin_plugins_from_bundle(&paths, &no_manifest, None, None, false).is_err());

   // Extra unmanifested .wasm file.
   let extra = fake_component(b"extra");
   let extra_bundle = build_raw_tar_gz(&[
      (
         WASM_MANIFEST_ASSET_NAME,
         EntryType::Regular,
         &good_manifest,
         None,
      ),
      ("good.wasm", EntryType::Regular, &good, None),
      ("extra.wasm", EntryType::Regular, &extra, None),
   ]);
   assert!(sync_builtin_plugins_from_bundle(&paths, &extra_bundle, None, None, false).is_err());

   // Missing manifested .wasm file.
   let missing_file = build_raw_tar_gz(&[(
      WASM_MANIFEST_ASSET_NAME,
      EntryType::Regular,
      &good_manifest,
      None,
   )]);
   assert!(sync_builtin_plugins_from_bundle(&paths, &missing_file, None, None, false).is_err());

   // Wrong manifest schema_version, empty plugins, duplicate id/file, unsafe
   // filename, wrong per-file size, wrong per-file hash, mismatched external
   // manifest.
   let bad_schema = serde_json::to_vec(&BuiltinPluginManifest {
      schema_version:   2,
      phencord_version: None,
      plugins:          vec![BuiltinPluginEntry {
         id:          "good".to_owned(),
         file:        "good.wasm".to_owned(),
         version:     "1.0.0".to_owned(),
         wit_version: "0.1.0".to_owned(),
         size:        good.len() as u64,
         sha256:      sha256_hex(&good),
         grants:      Vec::new(),
      }],
   })
   .unwrap();
   let empty_plugins = serde_json::to_vec(&BuiltinPluginManifest {
      schema_version:   1,
      phencord_version: None,
      plugins:          Vec::new(),
   })
   .unwrap();
   let dup_id = serde_json::to_vec(&BuiltinPluginManifest {
      schema_version:   1,
      phencord_version: None,
      plugins:          vec![
         BuiltinPluginEntry {
            id:          "dup".to_owned(),
            file:        "a.wasm".to_owned(),
            version:     "1.0.0".to_owned(),
            wit_version: "0.1.0".to_owned(),
            size:        good.len() as u64,
            sha256:      sha256_hex(&good),
            grants:      Vec::new(),
         },
         BuiltinPluginEntry {
            id:          "dup".to_owned(),
            file:        "b.wasm".to_owned(),
            version:     "1.0.0".to_owned(),
            wit_version: "0.1.0".to_owned(),
            size:        good.len() as u64,
            sha256:      sha256_hex(&good),
            grants:      Vec::new(),
         },
      ],
   })
   .unwrap();
   let unsafe_file = serde_json::to_vec(&BuiltinPluginManifest {
      schema_version:   1,
      phencord_version: None,
      plugins:          vec![BuiltinPluginEntry {
         id:          "good".to_owned(),
         file:        "../good.wasm".to_owned(),
         version:     "1.0.0".to_owned(),
         wit_version: "0.1.0".to_owned(),
         size:        good.len() as u64,
         sha256:      sha256_hex(&good),
         grants:      Vec::new(),
      }],
   })
   .unwrap();
   let wrong_hash = serde_json::to_vec(&BuiltinPluginManifest {
      schema_version:   1,
      phencord_version: None,
      plugins:          vec![BuiltinPluginEntry {
         id:          "good".to_owned(),
         file:        "good.wasm".to_owned(),
         version:     "1.0.0".to_owned(),
         wit_version: "0.1.0".to_owned(),
         size:        good.len() as u64,
         sha256:      "f".repeat(64),
         grants:      Vec::new(),
      }],
   })
   .unwrap();
   let wrong_size = serde_json::to_vec(&BuiltinPluginManifest {
      schema_version:   1,
      phencord_version: None,
      plugins:          vec![BuiltinPluginEntry {
         id:          "good".to_owned(),
         file:        "good.wasm".to_owned(),
         version:     "1.0.0".to_owned(),
         wit_version: "0.1.0".to_owned(),
         size:        (good.len() as u64) + 1,
         sha256:      sha256_hex(&good),
         grants:      Vec::new(),
      }],
   })
   .unwrap();

   for m in [
      bad_schema,
      empty_plugins,
      dup_id,
      unsafe_file,
      wrong_hash,
      wrong_size,
   ] {
      let b = build_raw_tar_gz(&[
         (WASM_MANIFEST_ASSET_NAME, EntryType::Regular, &m, None),
         ("good.wasm", EntryType::Regular, &good, None),
      ]);
      assert!(sync_builtin_plugins_from_bundle(&paths, &b, None, None, false).is_err());
   }

   // External manifest mismatch.
   let (valid_bundle, _) = build_valid_bundle(&[("good", "good.wasm", good)], false);
   assert!(
      sync_builtin_plugins_from_bundle(&paths, &valid_bundle, None, Some(b"{}"), false).is_err()
   );

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn idempotent_skip_force_repair_upgrade_user_preservation_and_uninstall() {
   let root = temp_dir("lifecycle");
   let paths = PhencordPaths::from_root(root.clone());
   paths.ensure_dirs().unwrap();

   // Seed user plugin, user override of built-in, and plugin-data.
   let user_plugin = paths.plugins_dir.join("myCustom.wasm");
   let user_override = paths.plugins_dir.join("alpha.wasm");
   let plugin_data_dir = paths.root.join("plugin-data");
   fs::create_dir_all(&plugin_data_dir).unwrap();
   let plugin_data = plugin_data_dir.join("alpha.json");
   fs::write(&user_plugin, b"USER-PLUGIN").unwrap();
   fs::write(&user_override, b"USER-OVERRIDE").unwrap();
   fs::write(&plugin_data, b"{\"kept\":true}").unwrap();

   let v1_a = fake_component(b"alpha-v1");
   let v1_b = fake_component(b"beta-v1");
   let (bundle_v1, manifest_v1) = build_valid_bundle(
      &[
         ("alpha", "alpha.wasm", v1_a.clone()),
         ("beta", "beta.wasm", v1_b.clone()),
      ],
      false,
   );

   // Initial install.
   assert_eq!(
      sync_builtin_plugins_from_bundle(&paths, &bundle_v1, None, Some(&manifest_v1), false)
         .unwrap(),
      SyncStatus::Installed
   );
   let builtin = paths.builtin_plugins_dir();
   let stamp_path = builtin.join(BUNDLE_SHA256_STAMP_FILE);
   let before_meta = fs::metadata(&stamp_path).unwrap();

   // Second call is an idempotent no-op.
   assert_eq!(
      sync_builtin_plugins_from_bundle(&paths, &bundle_v1, None, Some(&manifest_v1), false)
         .unwrap(),
      SyncStatus::UpToDate
   );
   let after_meta = fs::metadata(&stamp_path).unwrap();
   assert_eq!(
      before_meta.modified().unwrap(),
      after_meta.modified().unwrap()
   );
   #[cfg(unix)]
   {
      use std::os::unix::fs::MetadataExt;
      assert_eq!(before_meta.ino(), after_meta.ino());
   }

   // Flip 1 byte in built-in without changing length; force_repair restores it.
   let mut tampered = v1_a.clone();
   *tampered.last_mut().unwrap() ^= 0xFF;
   fs::write(builtin.join("alpha.wasm"), &tampered).unwrap();
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      fs::set_permissions(
         builtin.join("alpha.wasm"),
         fs::Permissions::from_mode(0o644),
      )
      .unwrap();
   }
   assert_eq!(
      sync_builtin_plugins_from_bundle(&paths, &bundle_v1, None, Some(&manifest_v1), true).unwrap(),
      SyncStatus::Repaired
   );
   assert_eq!(fs::read(builtin.join("alpha.wasm")).unwrap(), v1_a);
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      assert_eq!(
         fs::metadata(builtin.join("alpha.wasm"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
         0o600
      );
   }

   // Upgrade removes obsolete `beta.wasm` and updates `alpha.wasm`.
   let v2_a = fake_component(b"alpha-v2-newer");
   let v2_c = fake_component(b"gamma-v2");
   let (bundle_v2, _) = build_valid_bundle(
      &[
         ("alpha", "alpha.wasm", v2_a.clone()),
         ("gamma", "gamma.wasm", v2_c.clone()),
      ],
      false,
   );
   assert_eq!(
      sync_builtin_plugins_from_bundle(&paths, &bundle_v2, None, None, false).unwrap(),
      SyncStatus::Updated
   );
   assert_eq!(fs::read(builtin.join("alpha.wasm")).unwrap(), v2_a);
   assert_eq!(fs::read(builtin.join("gamma.wasm")).unwrap(), v2_c);
   assert!(!builtin.join("beta.wasm").exists());

   // User files untouched after install/repair/upgrade.
   assert_eq!(fs::read(&user_plugin).unwrap(), b"USER-PLUGIN");
   assert_eq!(fs::read(&user_override).unwrap(), b"USER-OVERRIDE");
   assert_eq!(fs::read(&plugin_data).unwrap(), b"{\"kept\":true}");

   // Stale temps cleaned up on remove_builtin_plugins.
   let stale_new = paths.plugins_dir.join(".plugins-builtin-new.999.0");
   let stale_old = paths.plugins_dir.join(".plugins-builtin-old.999.1");
   fs::create_dir_all(&stale_new).unwrap();
   fs::create_dir_all(&stale_old).unwrap();

   assert!(remove_builtin_plugins(&paths).unwrap());
   assert!(!builtin.exists());
   assert!(!stale_new.exists());
   assert!(!stale_old.exists());
   assert!(!remove_builtin_plugins(&paths).unwrap());

   // User files still intact after uninstall.
   assert_eq!(fs::read(&user_plugin).unwrap(), b"USER-PLUGIN");
   assert_eq!(fs::read(&user_override).unwrap(), b"USER-OVERRIDE");
   assert_eq!(fs::read(&plugin_data).unwrap(), b"{\"kept\":true}");

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn swap_dir_rolls_back_previous_builtin_dir_when_second_rename_fails() {
   let root = temp_dir("rollback");
   let staging = root.join("staging");
   let dest = root.join("builtin");
   let backup = root.join("backup");
   fs::create_dir_all(&staging).unwrap();
   fs::create_dir_all(&dest).unwrap();
   fs::write(staging.join("new.wasm"), b"NEW").unwrap();
   fs::write(dest.join("old.wasm"), b"OLD").unwrap();

   let mut calls = 0usize;
   let err = swap_dir_with_rename(&staging, &dest, &backup, |from, to| {
      calls += 1;
      if calls == 2 {
         bail!("simulated rename failure");
      }
      fs::rename(from, to).map_err(Into::into)
   })
   .unwrap_err();
   assert!(err.to_string().contains("simulated rename failure"));
   assert_eq!(fs::read(dest.join("old.wasm")).unwrap(), b"OLD");
   assert!(!backup.exists());
   assert!(staging.exists());

   let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn refuses_symlinked_builtin_plugins_dir_on_sync_and_remove() {
   use std::os::unix::fs::symlink;

   let base = temp_dir("symlink");
   let outside = base.join("outside");
   fs::create_dir_all(&outside).unwrap();
   fs::write(outside.join("keep.txt"), b"SAFE").unwrap();

   let root = base.join("home");
   let paths = PhencordPaths::from_root(root);
   paths.ensure_dirs().unwrap();
   fs::write(paths.themes_dir.join("keep.css"), b"/* css */").unwrap();

   let (bundle, manifest) = build_valid_bundle(&[("a", "a.wasm", fake_component(b"a"))], false);
   // Behind the link everything is as it was delivered.
   fs::write(outside.join(WASM_MANIFEST_ASSET_NAME), manifest).unwrap();
   fs::write(outside.join("a.wasm"), fake_component(b"a")).unwrap();

   // Outside-root symlink.
   symlink(&outside, paths.builtin_plugins_dir()).unwrap();
   assert_eq!(check_builtin_plugins(&paths), None);
   assert!(sync_builtin_plugins_from_bundle(&paths, &bundle, None, None, false).is_err());
   assert!(remove_builtin_plugins(&paths).is_err());
   assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"SAFE");

   // Intra-root symlink pointing at themes/.
   fs::remove_file(paths.builtin_plugins_dir()).unwrap();
   symlink(&paths.themes_dir, paths.builtin_plugins_dir()).unwrap();
   assert!(sync_builtin_plugins_from_bundle(&paths, &bundle, None, None, false).is_err());
   assert!(remove_builtin_plugins(&paths).is_err());
   assert_eq!(
      fs::read(paths.themes_dir.join("keep.css")).unwrap(),
      b"/* css */"
   );

   // Trailing slash on symlinked PHENCORD_HOME must still be rejected.
   let real_home = base.join("real-home");
   let real_home_paths = PhencordPaths::from_root(real_home.clone());
   real_home_paths.ensure_dirs().unwrap();
   let stale = real_home_paths
      .plugins_dir
      .join(".plugins-builtin-new.7.0.deadbeef");
   fs::create_dir_all(&stale).unwrap();
   let sym_home = base.join("sym-home");
   symlink(&real_home, &sym_home).unwrap();
   let sym_home_slash = PathBuf::from(format!("{}/", sym_home.display()));
   let slash_paths = PhencordPaths::from_root(sym_home_slash);
   assert!(sync_builtin_plugins_from_bundle(&slash_paths, &bundle, None, None, false).is_err());
   assert!(remove_builtin_plugins(&slash_paths).is_err());
   cleanup_stale_builtin_plugin_temps(&slash_paths);
   assert!(
      stale.exists(),
      "cleanup must not traverse symlinked root with trailing slash"
   );

   let _ = fs::remove_dir_all(&base);
}

/// A check says how the plugins are and changes nothing, so it also makes no
/// folders.
#[cfg(unix)]
#[test]
fn a_check_does_not_follow_a_link_on_the_way_to_the_plugins() {
   use std::os::unix::fs::symlink;

   let base = temp_dir("check-links");
   let real = PhencordPaths::from_root(base.join("real"));
   let (bundle, _) = build_valid_bundle(&[("a", "a.wasm", fake_component(b"a"))], false);
   sync_builtin_plugins_from_bundle(&real, &bundle, None, None, false).unwrap();
   let good = Some(BuiltinPluginsCheck { all: 1, bad: 0 });
   assert_eq!(check_builtin_plugins(&real), good);
   let slash = PathBuf::from(format!("{}/", real.root.display()));
   assert_eq!(
      check_builtin_plugins(&PhencordPaths::from_root(slash)),
      good
   );

   // The whole home, also with a slash behind it.
   let link = base.join("link");
   symlink(&real.root, &link).unwrap();
   for root in [link.clone(), PathBuf::from(format!("{}/", link.display()))] {
      let paths = PhencordPaths::from_root(root);
      assert_eq!(check_builtin_plugins(&paths), None);
   }

   // Only the folder with the plugins, outside of the home and inside.
   let home = PhencordPaths::from_root(base.join("home"));
   assert_eq!(check_builtin_plugins(&home), None);
   assert!(!home.root.exists());
   fs::create_dir(&home.root).unwrap();
   let inside = home.root.join("other");
   symlink(&real.plugins_dir, &home.plugins_dir).unwrap();
   assert_eq!(check_builtin_plugins(&home), None);
   fs::remove_file(&home.plugins_dir).unwrap();
   fs::rename(&real.plugins_dir, &inside).unwrap();
   symlink(&inside, &home.plugins_dir).unwrap();
   assert_eq!(check_builtin_plugins(&home), None);

   // The same files without a link.
   fs::remove_file(&home.plugins_dir).unwrap();
   fs::rename(&inside, &home.plugins_dir).unwrap();
   assert_eq!(check_builtin_plugins(&home), good);

   let _ = fs::remove_dir_all(&base);
}

#[test]
fn rejects_case_insensitive_collisions_and_windows_illegal_or_reserved_names() {
   let root = temp_dir("win-names");
   let paths = PhencordPaths::from_root(root.clone());
   let comp = fake_component(b"safe");

   // Case-insensitive collision inside tar archive.
   let ci_manifest = build_manifest_json(&[
      ("alpha", "Alpha.wasm", &comp),
      ("beta", "alpha.wasm", &comp),
   ]);
   let ci_bundle = build_raw_tar_gz(&[
      (
         WASM_MANIFEST_ASSET_NAME,
         EntryType::Regular,
         &ci_manifest,
         None,
      ),
      ("Alpha.wasm", EntryType::Regular, &comp, None),
      ("alpha.wasm", EntryType::Regular, &comp, None),
   ]);
   assert!(sync_builtin_plugins_from_bundle(&paths, &ci_bundle, None, None, false).is_err());
   assert!(parse_and_validate_manifest(&ci_manifest).is_err());

   // Windows reserved device names, forbidden chars, trailing dot/space,
   // control chars, and non-ASCII names.
   let bad_names = [
      "CON.wasm",
      "con.wasm",
      "PRN.wasm",
      "AUX.wasm",
      "NUL.wasm",
      "nul.extra.wasm",
      "COM1.wasm",
      "com9.wasm",
      "LPT1.wasm",
      "lpt9.wasm",
      "a<b.wasm",
      "a>b.wasm",
      "a:b.wasm",
      "a\"b.wasm",
      "a/b.wasm",
      "a\\b.wasm",
      "a|b.wasm",
      "a?b.wasm",
      "a*b.wasm",
      "foo..wasm",
      "foo .wasm",
      "foo\x01.wasm",
      "plügin.wasm",
   ];
   for bad in bad_names {
      assert!(
         !manifest::is_safe_plain_wasm_filename(bad),
         "expected unsafe filename {bad:?} to be rejected"
      );
      let bad_m = build_manifest_json(&[("bad", bad, &comp)]);
      assert!(
         parse_and_validate_manifest(&bad_m).is_err(),
         "expected manifest filename {bad:?} to be rejected"
      );
   }

   // Safe names including words that merely start with reserved prefixes stay
   // accepted.
   for good in [
      "console.wasm",
      "auxiliary.wasm",
      "com10.wasm",
      "a_b-1.0.wasm",
   ] {
      assert!(
         manifest::is_safe_plain_wasm_filename(good),
         "expected safe filename {good:?} to pass"
      );
   }

   // Random nonce temp names stay unique and cleanup ignores symlinked temps.
   paths.ensure_dirs().unwrap();
   let d1 = fs_ops::create_unique_staging_dir(&paths).unwrap();
   let d2 = fs_ops::create_unique_staging_dir(&paths).unwrap();
   assert_ne!(d1, d2);
   let name1 = d1.file_name().unwrap().to_string_lossy().into_owned();
   assert!(name1.starts_with(fs_ops::BUILTIN_TEMP_NEW_PREFIX));
   assert_eq!(name1.matches('.').count(), 4);

   #[cfg(unix)]
   {
      let outside = root.join("outside-temp");
      fs::create_dir_all(&outside).unwrap();
      fs::write(outside.join("keep.txt"), b"SAFE").unwrap();
      let sym_tmp = paths
         .plugins_dir
         .join(".plugins-builtin-old.123.0.deadbeef");
      std::os::unix::fs::symlink(&outside, &sym_tmp).unwrap();
      cleanup_stale_builtin_plugin_temps(&paths);
      assert!(!d1.exists());
      assert!(!d2.exists());
      assert!(outside.join("keep.txt").exists());
   }

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn accepts_discord_desktop_dotted_plugin_ids_and_rejects_malformed_dots() {
   let comp = fake_component(b"desktop");
   for good in [
      "autoDndWhilePlaying.discordDesktop",
      "noSystemBadge.discordDesktop",
   ] {
      let m = build_manifest_json(&[(good, "desktop.wasm", &comp)]);
      assert!(
         parse_and_validate_manifest(&m).is_ok(),
         "expected valid id {good:?}"
      );
   }
   for bad in [".evil", "evil.", "a..b", "a.b.c", "../x"] {
      let m = build_manifest_json(&[(bad, "desktop.wasm", &comp)]);
      assert!(
         parse_and_validate_manifest(&m).is_err(),
         "expected invalid id {bad:?}"
      );
   }
}

#[test]
fn bundle_over_the_size_limit_is_not_read() {
   let err = read_builtin_plugins(&vec![0; MAX_WASM_BUNDLE_BYTES + 1]).unwrap_err();
   assert!(err.to_string().contains("safety limit"), "{err}");
}

#[test]
fn a_check_counts_missing_and_changed_built_in_plugins() {
   let root = temp_dir("check");
   let paths = PhencordPaths::from_root(root.clone());
   assert_eq!(check_builtin_plugins(&paths), None);

   let plugins: Vec<(&str, &str, Vec<u8>)> = ["a", "b", "c", "d"]
      .into_iter()
      .zip(["a.wasm", "b.wasm", "c.wasm", "d.wasm"])
      .map(|(id, file)| (id, file, fake_component(id.as_bytes())))
      .collect();
   let (bundle, _) = build_valid_bundle(&plugins, false);
   sync_builtin_plugins_from_bundle(&paths, &bundle, None, None, false).unwrap();
   let check = |bad| Some(BuiltinPluginsCheck { all: 4, bad });
   assert_eq!(check_builtin_plugins(&paths), check(0));

   // Missing, cut, and changed without another length.
   let dir = paths.builtin_plugins_dir();
   fs::remove_file(dir.join("a.wasm")).unwrap();
   assert_eq!(check_builtin_plugins(&paths), check(1));
   fs::write(dir.join("b.wasm"), b"\0asm").unwrap();
   assert_eq!(check_builtin_plugins(&paths), check(2));
   fs::write(dir.join("c.wasm"), fake_component(b"x")).unwrap();
   assert_eq!(check_builtin_plugins(&paths), check(3));

   // Repair brings them back, and without the list nothing can start.
   sync_builtin_plugins_from_bundle(&paths, &bundle, None, None, true).unwrap();
   assert_eq!(check_builtin_plugins(&paths), check(0));
   fs::write(dir.join(WASM_MANIFEST_ASSET_NAME), b"{").unwrap();
   assert_eq!(check_builtin_plugins(&paths), None);

   let _ = fs::remove_dir_all(&root);
}
