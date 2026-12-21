use std::{
   fs,
   os::unix::fs::PermissionsExt,
   path::{
      Path,
      PathBuf,
   },
   process::Command,
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
};

use super::*;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_test_dir(label: &str) -> PathBuf {
   let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
   let dir = std::env::temp_dir().join(format!(
      "phencord-macos-sign-{label}-{}-{seq}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   dir
}

fn build_dummy_app_bundle(bundle_dir: &Path, source_bin: &Path, bundle_id: &str) {
   let macos = bundle_dir.join("Contents/MacOS");
   fs::create_dir_all(&macos).unwrap();
   let plist = format!(
      "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
       <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
       \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
       <plist version=\"1.0\"><dict>\n\
       <key>CFBundleExecutable</key><string>DummyApp</string>\n\
       <key>CFBundleIdentifier</key><string>{bundle_id}</string>\n\
       <key>CFBundlePackageType</key><string>APPL</string>\n\
       <key>CFBundleShortVersionString</key><string>2.0.102043</string>\n\
       </dict></plist>\n"
   );
   fs::write(bundle_dir.join("Contents/Info.plist"), plist).unwrap();
   let exe = macos.join("DummyApp");
   fs::copy(source_bin, &exe).unwrap();
   fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
}

fn read_designated_requirement(target: &Path) -> String {
   let out = Command::new("/usr/bin/codesign")
      .args(["-d", "-r-", "--"])
      .arg(target)
      .output()
      .unwrap();
   assert!(
      out.status.success(),
      "codesign -d -r- failed: {}",
      String::from_utf8_lossy(&out.stderr)
   );
   let combined = format!(
      "{}\n{}",
      String::from_utf8_lossy(&out.stdout),
      String::from_utf8_lossy(&out.stderr)
   );
   combined
      .lines()
      .find_map(|l| l.trim().strip_prefix("designated => ").map(str::to_owned))
      .expect("designated requirement line missing")
}

#[test]
fn persistent_signer_preserves_designated_requirement_across_different_binaries() {
   let root = temp_test_dir("dr-persist");
   let signing_dir = root.join("signing");
   let app_v1 = root.join("Discord Development v1.app");
   let app_v2 = root.join("Discord Development v2.app");

   let bundle_id = "com.phencord.tcc-persist-test";
   build_dummy_app_bundle(&app_v1, Path::new("/usr/bin/true"), bundle_id);
   build_dummy_app_bundle(&app_v2, Path::new("/usr/bin/false"), bundle_id);

   let m1 = sign_macos_target_in(&app_v1, true, &signing_dir, true).unwrap();
   let m2 = sign_macos_target_in(&app_v2, true, &signing_dir, true).unwrap();

   let sha1 = match (&m1, &m2) {
      (MacosSignMode::PersistentIdentity(s1), MacosSignMode::PersistentIdentity(s2)) => {
         assert_eq!(s1, s2, "second sign must reuse exact same certificate");
         assert_eq!(s1.len(), 40);
         s1.clone()
      },
      other => panic!("expected PersistentIdentity on both signs, got {other:?}"),
   };

   let dr1 = read_designated_requirement(&app_v1);
   let dr2 = read_designated_requirement(&app_v2);
   assert_eq!(dr1, dr2, "DR must be identical across binary updates");
   assert!(
      !dr1.contains("cdhash"),
      "DR must not fall back to volatile cdhash: {dr1}"
   );
   assert!(
      dr1.contains(bundle_id) && dr1.to_ascii_uppercase().contains(&sha1),
      "DR must anchor to bundle identifier and certificate leaf hash: {dr1}"
   );

   // Verify v2 satisfies v1's exact Designated Requirement via codesign.
   let verify_v2_against_v1 = Command::new("/usr/bin/codesign")
      .args(["--verify", "--deep", "--strict"])
      .arg(format!("-R={dr1}"))
      .arg("--")
      .arg(&app_v2)
      .output()
      .unwrap();
   assert!(
      verify_v2_against_v1.status.success(),
      "v2 must satisfy v1's DR: {}",
      String::from_utf8_lossy(&verify_v2_against_v1.stderr)
   );

   // Verify strict permissions and zero temp file leaks.
   let dir_mode = fs::metadata(&signing_dir).unwrap().permissions().mode() & 0o777;
   assert_eq!(dir_mode, 0o700);
   for fname in [KEYCHAIN_FILE, PASSPHRASE_FILE, IDENTITY_SHA1_FILE] {
      let mode = fs::metadata(signing_dir.join(fname))
         .unwrap()
         .permissions()
         .mode()
         & 0o777;
      assert_eq!(mode, 0o600, "{fname} must have 0600 permissions");
   }
   let entries: Vec<String> = fs::read_dir(&signing_dir)
      .unwrap()
      .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
      .collect();
   assert!(
      !entries
         .iter()
         .any(|n| n.ends_with(".pem") || n.ends_with(".p12") || n.ends_with(".cnf")),
      "temporary key material must be cleaned up: {entries:?}"
   );

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn corrupted_existing_keychain_fails_closed_without_rotating_identity() {
   let root = temp_test_dir("fail-closed");
   let signing_dir = root.join("signing");
   let app = root.join("Dummy.app");
   build_dummy_app_bundle(&app, Path::new("/usr/bin/true"), "com.phencord.failclosed");

   let first = sign_macos_target_in(&app, true, &signing_dir, true).unwrap();
   let orig_sha1 = match first {
      MacosSignMode::PersistentIdentity(s) => s,
      MacosSignMode::AdHocFallback => panic!("expected persistent identity"),
   };

   // Corrupt passphrase file while keychain still exists -> must error and NOT
   // overwrite or silently downgrade to ad-hoc.
   fs::write(signing_dir.join(PASSPHRASE_FILE), "wrong-passphrase").unwrap();
   let err = sign_macos_target_in(&app, true, &signing_dir, true).unwrap_err();
   assert!(
      format!("{err:#}").contains("refusing to rotate"),
      "unexpected error: {err:#}"
   );
   assert_eq!(
      fs::read_to_string(signing_dir.join(IDENTITY_SHA1_FILE))
         .unwrap()
         .trim(),
      orig_sha1
   );

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_symlinked_signing_dir_and_files() {
   let root = temp_test_dir("symlink-reject");
   let real_dir = root.join("real");
   fs::create_dir_all(&real_dir).unwrap();
   let link_dir = root.join("link-signing");
   std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();

   assert!(ensure_local_signer_in(&link_dir).is_err());

   // Symlinked identity file inside real directory is also rejected.
   let target_file = root.join("outside.txt");
   fs::write(&target_file, "deadbeef").unwrap();
   std::os::unix::fs::symlink(&target_file, real_dir.join(KEYCHAIN_FILE)).unwrap();
   assert!(ensure_local_signer_in(&real_dir).is_err());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn parse_openssl_sha1_fingerprint_extracts_40_hex() {
   let sample = "SHA1 Fingerprint=75:C4:A0:9B:BF:53:97:29:9D:61:E8:6B:E0:B7:B2:1A:72:CC:F2:9B\n";
   assert_eq!(
      parse_openssl_sha1_fingerprint(sample).unwrap(),
      "75C4A09BBF5397299D61E86BE0B7B21A72CCF29B"
   );
   assert!(parse_openssl_sha1_fingerprint("SHA1 Fingerprint=zz:11").is_err());
}
