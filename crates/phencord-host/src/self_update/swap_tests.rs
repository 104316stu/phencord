//! Unit tests for staged self-update directory hygiene, WASM bundle
//! staging/forwarding, and atomic fallback swap/rollback.

use phencord_updater::{
   BuiltinPluginEntry,
   BuiltinPluginManifest,
   WASM_BUNDLE_ASSET_NAME,
   WASM_COMPONENT_MAGIC,
   WASM_MANIFEST_ASSET_NAME,
   WASM_MANIFEST_SCHEMA_VERSION,
};

use super::*;
use crate::self_update::swap_wasm::{
   append_wasm_args,
   sha256_hex,
};

fn temp_root(label: &str) -> PathBuf {
   let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
   let dir = std::env::temp_dir().join(format!(
      "phencord-self-upd-{label}-{}-{seq}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   dir
}

fn build_valid_wasm_bundle(tag: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
   use std::io::Write as _;

   let mut comp = WASM_COMPONENT_MAGIC.to_vec();
   comp.extend_from_slice(tag);
   let manifest = serde_json::to_vec(&BuiltinPluginManifest {
      schema_version:   WASM_MANIFEST_SCHEMA_VERSION,
      phencord_version: Some("0.1.0".to_owned()),
      plugins:          vec![BuiltinPluginEntry {
         id:          "demo".to_owned(),
         file:        "demo.wasm".to_owned(),
         version:     "1.0.0".to_owned(),
         wit_version: "0.1.0".to_owned(),
         size:        comp.len() as u64,
         sha256:      sha256_hex(&comp),
         grants:      Vec::new(),
      }],
   })
   .unwrap();

   // Minimal valid tar.gz constructed without pulling tar/flate2 into loader.
   let mut tar_buf = Vec::new();
   let append_entry = |out: &mut Vec<u8>, name: &str, data: &[u8]| {
      let mut hdr = [0u8; 512];
      let nb = name.as_bytes();
      hdr[..nb.len()].copy_from_slice(nb);
      hdr[100..108].copy_from_slice(b"0000644\0");
      hdr[108..116].copy_from_slice(b"0000000\0");
      hdr[116..124].copy_from_slice(b"0000000\0");
      let size_oct = format!("{:011o}\0", data.len());
      hdr[124..136].copy_from_slice(size_oct.as_bytes());
      hdr[136..148].copy_from_slice(b"00000000000\0");
      hdr[148..156].copy_from_slice(b"        ");
      hdr[156] = b'0';
      hdr[257..263].copy_from_slice(b"ustar\0");
      hdr[263..265].copy_from_slice(b"00");
      let cksum: u32 = hdr.iter().map(|&b| u32::from(b)).sum();
      let cksum_oct = format!("{cksum:06o}\0 ");
      hdr[148..156].copy_from_slice(cksum_oct.as_bytes());
      out.extend_from_slice(&hdr);
      out.extend_from_slice(data);
      let rem = data.len() % 512;
      if rem != 0 {
         out.resize(out.len() + (512 - rem), 0);
      }
   };
   append_entry(&mut tar_buf, WASM_MANIFEST_ASSET_NAME, &manifest);
   append_entry(&mut tar_buf, "demo.wasm", &comp);
   tar_buf.resize(tar_buf.len() + 1024, 0);

   // Spawn `/usr/bin/gzip -n` when available? No — write a stored-block gzip
   // stream in pure Rust so this unit test works identically on macOS, Linux,
   // and Windows with zero extra dependencies!
   fn crc32(data: &[u8]) -> u32 {
      let mut crc = 0xFFFF_FFFFu32;
      for &b in data {
         crc ^= u32::from(b);
         for _ in 0..8 {
            crc = if (crc & 1) != 0 {
               (crc >> 1) ^ 0xEDB8_8320
            } else {
               crc >> 1
            };
         }
      }
      !crc
   }
   let mut gz = Vec::new();
   gz.extend_from_slice(&[0x1F, 0x8B, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0xFF]);
   let mut offset = 0;
   while offset < tar_buf.len() {
      let end = (offset + 65_535).min(tar_buf.len());
      let chunk = &tar_buf[offset..end];
      let bfinal = u8::from(end == tar_buf.len());
      gz.push(bfinal);
      let len = chunk.len() as u16;
      gz.write_all(&len.to_le_bytes()).unwrap();
      gz.write_all(&(!len).to_le_bytes()).unwrap();
      gz.extend_from_slice(chunk);
      offset = end;
   }
   gz.extend_from_slice(&crc32(&tar_buf).to_le_bytes());
   gz.extend_from_slice(&(tar_buf.len() as u32).to_le_bytes());
   (gz, manifest, comp)
}

#[test]
fn stage_and_cleanup_handle_contained_dir_and_reject_symlink() {
   let root = temp_root("stage");
   let paths = PhencordPaths::from_root(root.clone());
   paths.ensure_dirs().unwrap();

   let stale_new = paths
      .plugins_dir
      .join(".plugins-builtin-new.999.0.deadbeef");
   let stale_old = paths
      .plugins_dir
      .join(".plugins-builtin-old.999.1.cafebabe");
   fs::create_dir_all(&stale_new).unwrap();
   fs::create_dir_all(&stale_old).unwrap();

   let (bundle, manifest, _) = build_valid_wasm_bundle(b"stage-v1");
   let expected_sha = sha256_hex(&bundle);

   let extracted = ExtractedUpdate {
      loader_bytes:        b"LOADER-PAYLOAD".to_vec(),
      launcher_bytes:      None,
      wasm_bundle_bytes:   Some(bundle.clone()),
      wasm_manifest_bytes: Some(manifest.clone()),
   };
   let staged = stage_extracted_update(&paths, &extracted).unwrap();
   assert_eq!(fs::read(&staged.loader).unwrap(), b"LOADER-PAYLOAD");
   assert!(staged.launcher.is_none());
   let staged_bundle = staged.wasm_bundle.as_deref().unwrap();
   let staged_manifest = staged.wasm_manifest.as_deref().unwrap();
   assert_eq!(fs::read(staged_bundle).unwrap(), bundle);
   assert_eq!(fs::read(staged_manifest).unwrap(), manifest);
   assert_eq!(staged.wasm_sha256.as_deref(), Some(expected_sha.as_str()));
   assert_eq!(
      staged_bundle.file_name().and_then(|n| n.to_str()),
      Some(WASM_BUNDLE_ASSET_NAME)
   );
   assert_eq!(
      staged_manifest.file_name().and_then(|n| n.to_str()),
      Some(WASM_MANIFEST_ASSET_NAME)
   );
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      assert_eq!(
         fs::metadata(staged_bundle).unwrap().permissions().mode() & 0o777,
         0o600
      );
      assert_eq!(
         fs::metadata(staged_manifest).unwrap().permissions().mode() & 0o777,
         0o600
      );
   }

   let mut cmd = Command::new("phencord");
   append_wasm_args(&mut cmd, &staged);
   let argv: Vec<String> = cmd
      .get_args()
      .map(|a| a.to_string_lossy().into_owned())
      .collect();
   assert_eq!(argv, vec![
      "--wasm-bundle".to_owned(),
      staged_bundle.to_string_lossy().into_owned(),
      "--wasm-manifest".to_owned(),
      staged_manifest.to_string_lossy().into_owned(),
      "--wasm-sha256".to_owned(),
      expected_sha,
   ]);

   let orphan_manifest = ExtractedUpdate {
      loader_bytes:        b"LOADER-PAYLOAD".to_vec(),
      launcher_bytes:      None,
      wasm_bundle_bytes:   None,
      wasm_manifest_bytes: Some(manifest),
   };
   assert!(stage_extracted_update(&paths, &orphan_manifest).is_err());

   super::super::cleanup_stale_update_artifacts(&paths);
   assert!(!paths.cache_dir.join("staged-update").exists());
   assert!(!stale_new.exists());
   assert!(!stale_old.exists());

   #[cfg(unix)]
   {
      let outside = root.join("outside");
      fs::create_dir_all(&outside).unwrap();
      std::os::unix::fs::symlink(&outside, paths.cache_dir.join("staged-update")).unwrap();
      assert!(stage_extracted_update(&paths, &extracted).is_err());
   }

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_start_removes_old_copies_of_the_loader_and_nothing_else() {
   let root = temp_root("old-loaders");
   let old = [
      ".phencord.dll.phencord-bak.17392.0",
      "phencord.dll.phencord-old.4120.3",
      "phencord.dll.old",
   ];
   let kept = [
      "phencord.dll",
      ".phencord.dll.phencord-new.17392.1",
      ".other.dll.phencord-bak.17392.0",
      "DiscordDevelopment.exe",
   ];
   for name in old.iter().chain(&kept) {
      fs::write(root.join(name), b"x").unwrap();
   }
   let folder = root.join(".phencord.dll.phencord-bak.folder");
   fs::create_dir(&folder).unwrap();

   super::super::sweep_old_loaders(&root, "phencord.dll");

   for name in old {
      assert!(!root.join(name).exists(), "{name} is still there");
   }
   for name in kept {
      assert!(root.join(name).exists(), "{name} is gone");
   }
   assert!(folder.is_dir());
   let _ = fs::remove_dir_all(&root);
}

#[test]
fn fallback_swap_replaces_binary_syncs_wasm_rolls_back_and_rejects_symlinks() {
   let root = temp_root("swap");
   let paths = PhencordPaths::from_root(root.join("home"));
   paths.ensure_dirs().unwrap();
   let staged = root.join("staged.lib");
   let live = root.join("live.lib");
   fs::write(&live, b"OLD-LIB-BYTES").unwrap();

   // Use current test executable as a real signed/signable platform binary.
   let real_bin = std::env::current_exe().unwrap();
   let real_bytes = fs::read(&real_bin).unwrap();
   fs::write(&staged, &real_bytes).unwrap();

   fallback_swap_file(&staged, &live).unwrap();
   assert!(
      !staged.exists(),
      "staged file must be cleaned up after swap"
   );
   assert_ne!(fs::read(&live).unwrap(), b"OLD-LIB-BYTES");

   // Full fallback_swap_staged syncs WASM bundle and cleans staged dir.
   let (bundle, manifest, comp) = build_valid_wasm_bundle(b"fallback-v1");
   let extracted = ExtractedUpdate {
      loader_bytes:        real_bytes.clone(),
      launcher_bytes:      None,
      wasm_bundle_bytes:   Some(bundle),
      wasm_manifest_bytes: Some(manifest),
   };
   let staged_files = stage_extracted_update(&paths, &extracted).unwrap();
   fallback_swap_staged(&paths, &staged_files, &live).unwrap();
   assert_eq!(
      fs::read(paths.builtin_plugins_dir().join("demo.wasm")).unwrap(),
      comp
   );
   assert!(!staged_files.loader.exists());
   assert!(!staged_files.wasm_bundle.as_deref().unwrap().exists());
   assert!(!staged_files.wasm_manifest.as_deref().unwrap().exists());
   assert!(!paths.cache_dir.join("staged-update").exists());

   // Simulated WASM commit failure rolls back the live loader.
   let prev = fs::read(&live).unwrap();
   fs::write(&staged, &real_bytes).unwrap();
   assert!(fallback_swap_with_commit(&staged, &live, || bail!("simulated wasm failure")).is_err());
   assert_eq!(fs::read(&live).unwrap(), prev);
   assert!(staged.exists());

   #[cfg(target_os = "macos")]
   {
      // Corrupted Mach-O fails codesign and rolls back to previous live binary.
      let mut bad_macho = vec![0u8; 64];
      bad_macho[0..4].copy_from_slice(&0xFEED_FACFu32.to_le_bytes());
      bad_macho[4..8].copy_from_slice(&0x0100_000Cu32.to_le_bytes());
      bad_macho[12..16].copy_from_slice(&6u32.to_le_bytes());
      bad_macho[16..20].copy_from_slice(&999u32.to_le_bytes());
      bad_macho[20..24].copy_from_slice(&99_999u32.to_le_bytes());
      fs::write(&staged, &bad_macho).unwrap();
      assert!(fallback_swap_file(&staged, &live).is_err());
      assert_eq!(fs::read(&live).unwrap(), prev);

      let fresh_dst = root.join("fresh.lib");
      fs::write(&staged, &bad_macho).unwrap();
      assert!(fallback_swap_file(&staged, &fresh_dst).is_err());
      assert!(
         !fresh_dst.exists(),
         "failed codesign on fresh destination must not leave unsigned file behind"
      );
   }

   #[cfg(unix)]
   {
      let sym = root.join("sym.lib");
      std::os::unix::fs::symlink(&live, &sym).unwrap();
      fs::write(&staged, &real_bytes).unwrap();
      assert!(fallback_swap_file(&staged, &sym).is_err());
   }

   let _ = fs::remove_dir_all(&root);
}
