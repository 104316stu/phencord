use std::{
   fs::{
      self,
      File,
   },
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

struct TempTestDir(PathBuf);

impl TempTestDir {
   fn new(label: &str) -> Self {
      let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
      let dir = std::env::temp_dir().join(format!(
         "phencord-macos-sign-{label}-{}-{seq}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(&dir).unwrap();
      let canonical = fs::canonicalize(&dir).unwrap_or(dir);
      Self(canonical)
   }

   fn path(&self) -> &Path {
      &self.0
   }
}

impl Drop for TempTestDir {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
   }
}

/// Every new or deleted keychain changes the list macOS searches, and the list
/// belongs to the account. Tests take turns, also with those of another copy of
/// Phencord on this Mac.
fn take_turn() -> File {
   let file = File::create("/tmp/phencord-keychain-tests.lock").unwrap();
   file.lock().unwrap();
   file
}

fn read_user_keychain_search_list() -> Vec<String> {
   let out = Command::new("/usr/bin/security")
      .args(["list-keychains", "-d", "user"])
      .output()
      .unwrap();
   assert!(
      out.status.success(),
      "security list-keychains failed: {}",
      String::from_utf8_lossy(&out.stderr)
   );
   String::from_utf8_lossy(&out.stdout)
      .lines()
      .map(|line| line.trim().trim_matches('"').to_owned())
      .filter(|line| !line.is_empty())
      .collect()
}

fn keychain_diagnostics(kc: &Path) -> String {
   let run = |args: &[&str]| -> String {
      match Command::new("/usr/bin/security").args(args).output() {
         Ok(out) => {
            format!(
               "exit={} stdout={:?} stderr={:?}",
               out.status,
               String::from_utf8_lossy(&out.stdout).trim(),
               String::from_utf8_lossy(&out.stderr).trim()
            )
         },
         Err(err) => format!("spawn error: {err}"),
      }
   };
   let kc_str = kc.to_string_lossy();
   format!(
      "diagnostics:\n  list-keychains -d user: {}\n  find-identity -p codesigning: {}\n  find-identity -v -p codesigning: {}",
      run(&["list-keychains", "-d", "user"]),
      run(&["find-identity", "-p", "codesigning", &kc_str]),
      run(&["find-identity", "-v", "-p", "codesigning", &kc_str]),
   )
}

struct TestKeychain {
   path:                 PathBuf,
   password:             String,
   original_search_list: Option<Vec<String>>,
   /// Dropped last, when the list is as it was.
   _turn:                Option<File>,
}

impl TestKeychain {
   fn create_raw(root: &Path) -> (PathBuf, String) {
      let kc_path = root.join("isolated-test.keychain-db");
      let pw = random_hex(16).unwrap();
      let q_kc = quote_security_arg(&kc_path.to_string_lossy()).unwrap();
      let q_pw = quote_security_arg(&pw).unwrap();
      run_security_stdin(
         &format!("create-keychain -p {q_pw} {q_kc}\n"),
         "create isolated test keychain",
      )
      .unwrap();
      run_security_stdin(
         &format!("set-keychain-settings {q_kc}\n"),
         "configure isolated test keychain",
      )
      .unwrap();
      run_security_stdin(
         &format!("unlock-keychain -p {q_pw} {q_kc}\n"),
         "unlock isolated test keychain",
      )
      .unwrap();
      (kc_path, pw)
   }

   /// Creates an isolated throwaway keychain and registers it on the user's
   /// keychain search list for the lifetime of the guard (`man codesign`
   /// requires the signing keychain to be on the search list to resolve the
   /// certificate chain, which macOS CI runners enforce strictly). Restores
   /// the exact original search list and deletes the keychain on drop.
   fn new_in_search_list(root: &Path) -> Self {
      let turn = take_turn();
      // The list is a file in this folder. The home of a build service can be
      // without it, and then macOS drops the list and says nothing.
      let home = std::env::var_os("HOME").unwrap();
      fs::create_dir_all(Path::new(&home).join("Library/Preferences")).unwrap();
      let orig = read_user_keychain_search_list();
      let (kc_path, pw) = Self::create_raw(root);

      let mut cmd = Command::new("/usr/bin/security");
      cmd.args(["list-keychains", "-d", "user", "-s"])
         .arg(&kc_path);
      for entry in &orig {
         cmd.arg(entry);
      }
      run_cmd_checked(
         &mut cmd,
         "security list-keychains add isolated test keychain",
      )
      .unwrap();

      let keychain = Self {
         path:                 kc_path,
         password:             pw,
         original_search_list: Some(orig),
         _turn:                Some(turn),
      };
      let list = read_user_keychain_search_list();
      let is_ours =
         |entry: &String| fs::canonicalize(entry).is_ok_and(|path| path == keychain.path);
      assert!(
         list.iter().any(is_ours),
         "macOS does not search the test keychain, only {list:?}"
      );
      keychain
   }

   fn new_unregistered(root: &Path) -> Self {
      let turn = take_turn();
      let mut keychain = Self::second(root);
      keychain._turn = Some(turn);
      keychain
   }

   /// Not registered either, for a test that has its turn already.
   fn second(root: &Path) -> Self {
      let (kc_path, pw) = Self::create_raw(root);
      Self {
         path:                 kc_path,
         password:             pw,
         original_search_list: None,
         _turn:                None,
      }
   }
}

impl Drop for TestKeychain {
   fn drop(&mut self) {
      if let Some(orig) = &self.original_search_list {
         if !orig.is_empty() {
            let mut cmd = Command::new("/usr/bin/security");
            cmd.args(["list-keychains", "-d", "user", "-s"]);
            for entry in orig {
               cmd.arg(entry);
            }
            let _ = cmd.output();
         }
      }
      let _ = Command::new("/usr/bin/security")
         .arg("delete-keychain")
         .arg(&self.path)
         .output();
   }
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
fn persistent_signer_preserves_dr_and_stores_no_plaintext_secrets_in_signing_dir() {
   let root = TempTestDir::new("dr-persist");
   let signing_dir = root.path().join("signing");
   let test_kc = TestKeychain::new_in_search_list(root.path());
   let app_v1 = root.path().join("Discord Development v1.app");
   let app_v2 = root.path().join("Discord Development v2.app");

   let bundle_id = "com.phencord.tcc-persist-test";
   build_dummy_app_bundle(&app_v1, Path::new("/usr/bin/true"), bundle_id);
   build_dummy_app_bundle(&app_v2, Path::new("/usr/bin/false"), bundle_id);

   // Simulate orphaned temp files left behind by a prior SIGKILL mid-keygen.
   fs::create_dir_all(&signing_dir).unwrap();
   fs::write(signing_dir.join(".key-999.0.pem"), b"orphaned-key").unwrap();
   fs::write(signing_dir.join(".p12pw-999.0"), b"orphaned-pw").unwrap();

   let m1 = sign_macos_target_in(
      &app_v1,
      true,
      &signing_dir,
      &test_kc.path,
      true,
      Some(&test_kc.password),
   )
   .unwrap_or_else(|err| {
      panic!(
         "v1 sign failed: {err:#}\n{}",
         keychain_diagnostics(&test_kc.path)
      )
   });
   let m2 = sign_macos_target_in(
      &app_v2,
      true,
      &signing_dir,
      &test_kc.path,
      true,
      Some(&test_kc.password),
   )
   .unwrap_or_else(|err| {
      panic!(
         "v2 sign failed: {err:#}\n{}",
         keychain_diagnostics(&test_kc.path)
      )
   });

   let sha1 = match (&m1, &m2) {
      (MacosSignMode::PersistentIdentity(s1), MacosSignMode::PersistentIdentity(s2)) => {
         assert_eq!(s1, s2, "second sign must reuse exact same certificate");
         assert_eq!(s1.len(), 40);
         s1.clone()
      },
      other => panic!("expected PersistentIdentity on both signs, got {other:?}"),
   };

   // A person who removes Phencord finds the key by this name.
   let keychain = run_cmd_checked(
      Command::new("/usr/bin/security")
         .arg("dump-keychain")
         .arg(&test_kc.path),
      "security dump-keychain",
   )
   .unwrap();
   let key = keychain
      .split("class: ")
      .find(|record| record.starts_with("0x00000010"))
      .expect("no private key in the test keychain");
   assert!(
      key.contains("0x00000001 <blob>=\"Phencord Local Signer\""),
      "{key}"
   );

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

   // Security invariant: `signing/` must hold ONLY the lock file and public
   // `identity.sha1` — ZERO plaintext passphrase, key, p12, or keychain files.
   let dir_mode = fs::metadata(&signing_dir).unwrap().permissions().mode() & 0o777;
   assert_eq!(dir_mode, 0o700);
   let id_mode = fs::metadata(signing_dir.join(IDENTITY_SHA1_FILE))
      .unwrap()
      .permissions()
      .mode()
      & 0o777;
   assert_eq!(id_mode, 0o600);

   let mut entries: Vec<String> = fs::read_dir(&signing_dir)
      .unwrap()
      .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
      .collect();
   entries.sort();
   assert_eq!(
      entries,
      vec![LOCK_FILE.to_owned(), IDENTITY_SHA1_FILE.to_owned()],
      "signing_dir must not store any secret files: {entries:?}"
   );
}

#[test]
fn missing_identity_in_keychain_fails_closed_without_rotating() {
   let root = TempTestDir::new("fail-closed");
   let signing_dir = root.path().join("signing");
   let test_kc = TestKeychain::new_in_search_list(root.path());
   let other_dir = root.path().join("other");
   fs::create_dir_all(&other_dir).unwrap();
   let empty_kc = TestKeychain::second(&other_dir);
   let app = root.path().join("Dummy.app");
   build_dummy_app_bundle(&app, Path::new("/usr/bin/true"), "com.phencord.failclosed");

   let first = sign_macos_target_in(
      &app,
      true,
      &signing_dir,
      &test_kc.path,
      true,
      Some(&test_kc.password),
   )
   .unwrap_or_else(|err| {
      panic!(
         "initial sign failed: {err:#}\n{}",
         keychain_diagnostics(&test_kc.path)
      )
   });
   let orig_sha1 = match first {
      MacosSignMode::PersistentIdentity(s) => s,
      MacosSignMode::AdHocFallback => panic!("expected persistent identity"),
   };

   // Identity file exists on disk, but certificate is missing from the target
   // keychain -> must fail closed and NOT overwrite `identity.sha1`. With the
   // password a wrong answer fails here, without it macOS would ask the person
   // at this Mac for one.
   let password = Some(empty_kc.password.as_str());
   let err =
      sign_macos_target_in(&app, true, &signing_dir, &empty_kc.path, true, password).unwrap_err();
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

   // A removal goes on without the key, else Discord would not start any more.
   let plist = app.join("Contents/Info.plist");
   let signed = fs::read_to_string(&plist).unwrap();
   fs::write(&plist, signed.replace("2.0.102043", "2.0.102044")).unwrap();
   let is_startable = || {
      let verify = Command::new("/usr/bin/codesign")
         .args(["--verify", "--deep", "--"])
         .arg(&app)
         .output();
      verify.unwrap().status.success()
   };
   assert!(!is_startable());
   let removal = sign_macos_target_in(&app, true, &signing_dir, &empty_kc.path, false, None);
   assert_eq!(removal.unwrap(), MacosSignMode::AdHocFallback);
   assert!(is_startable());
}

#[test]
fn a_deleted_key_is_made_anew_and_a_locked_one_is_still_there() {
   let root = TempTestDir::new("deleted-key");
   let signing_dir = root.path().join("signing");
   let test_kc = TestKeychain::new_unregistered(root.path());
   let app = root.path().join("Dummy.app");
   build_dummy_app_bundle(&app, Path::new("/usr/bin/true"), "com.phencord.deleted");
   let recorded = || {
      let text = fs::read_to_string(signing_dir.join(IDENTITY_SHA1_FILE)).unwrap();
      text.trim().to_owned()
   };
   let security = |args: &[&str]| {
      let run = Command::new("/usr/bin/security")
         .args(args)
         .arg(&test_kc.path)
         .status();
      assert!(run.unwrap().success(), "security {args:?}");
   };
   let first =
      ensure_local_signer_in(&signing_dir, &test_kc.path, Some(&test_kc.password)).unwrap();

   security(&["lock-keychain"]);
   let locked = load_existing_signer_in(&signing_dir, &test_kc.path).unwrap();
   assert_eq!(locked.map(|id| id.sha1).as_ref(), Some(&first.sha1));

   // Another default keychain does not make this key a deleted one, although
   // macOS does not search in here.
   assert!(is_elsewhere(&first.sha1, Some(&test_kc.path)).unwrap());
   assert!(!is_elsewhere(&first.sha1, None).unwrap());

   security(&["unlock-keychain", "-p", &test_kc.password]);
   security(&["delete-identity", "-Z", &first.sha1]);
   // Taking Phencord out again needs no key.
   let removal =
      sign_macos_target_in(&app, true, &signing_dir, &test_kc.path, false, None).unwrap();
   assert_eq!(removal, MacosSignMode::AdHocFallback);
   assert_eq!(recorded(), first.sha1);

   let second =
      ensure_local_signer_in(&signing_dir, &test_kc.path, Some(&test_kc.password)).unwrap();
   assert_ne!(second.sha1, first.sha1);
   assert_eq!(recorded(), second.sha1);
}

#[test]
fn existing_only_mode_uses_adhoc_without_provisioning_new_cert() {
   let root = TempTestDir::new("existing-only");
   let signing_dir = root.path().join("signing");
   let test_kc = TestKeychain::new_unregistered(root.path());
   let app = root.path().join("Dummy.app");
   build_dummy_app_bundle(&app, Path::new("/usr/bin/true"), "com.phencord.unpatch");

   let mode = sign_macos_target_in(&app, true, &signing_dir, &test_kc.path, false, None).unwrap();
   assert_eq!(mode, MacosSignMode::AdHocFallback);
   assert!(
      !signing_dir.exists(),
      "existing-only signing must not create signing_dir or provision a cert"
   );
}

#[test]
fn rejects_symlinked_signing_dir_and_identity_file() {
   let root = TempTestDir::new("symlink-reject");
   let real_dir = root.path().join("real");
   fs::create_dir_all(&real_dir).unwrap();
   let test_kc = TestKeychain::new_unregistered(root.path());
   let link_dir = root.path().join("link-signing");
   std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();

   assert!(ensure_local_signer_in(&link_dir, &test_kc.path, Some(&test_kc.password)).is_err());

   let target_file = root.path().join("outside.txt");
   fs::write(&target_file, "deadbeef").unwrap();
   std::os::unix::fs::symlink(&target_file, real_dir.join(IDENTITY_SHA1_FILE)).unwrap();
   assert!(ensure_local_signer_in(&real_dir, &test_kc.path, Some(&test_kc.password)).is_err());
}

#[test]
fn parse_sha1_and_security_arg_quoting_validate_inputs() {
   let sample = "SHA1 Fingerprint=75:C4:A0:9B:BF:53:97:29:9D:61:E8:6B:E0:B7:B2:1A:72:CC:F2:9B\n";
   assert_eq!(
      parse_openssl_sha1_fingerprint(sample).unwrap(),
      "75C4A09BBF5397299D61E86BE0B7B21A72CCF29B"
   );
   assert!(parse_openssl_sha1_fingerprint("SHA1 Fingerprint=zz:11").is_err());

   assert_eq!(
      quote_security_arg("/Users/a b/c\"d\\e").unwrap(),
      "\"/Users/a b/c\\\"d\\\\e\""
   );
   assert!(quote_security_arg("bad\ninjection").is_err());
   assert!(quote_security_arg("bad\0nul").is_err());
}
