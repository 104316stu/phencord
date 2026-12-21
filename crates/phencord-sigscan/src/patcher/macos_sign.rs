//! Persistent machine-local macOS code-signing identity (`Phencord Local
//! Signer`).
//!
//! Ad-hoc signatures (`codesign --sign -`) bind macOS TCC permissions
//! (Microphone, Camera, Screen Recording, Accessibility, Input Monitoring) and
//! Keychain ACLs to a binary's volatile `cdhash`, causing every Discord Phoenix
//! update to wipe granted permissions.
//!
//! Signing with a persistent local X.509 Code Signing certificate stored in a
//! private keychain inside Phencord's data directory anchors the bundle's
//! Designated Requirement to:
//! `identifier "<bundle-id>" and certificate leaf = H"<sha1>"`.
//! Subsequent Discord updates signed with the same certificate retain an
//! identical Designated Requirement, so TCC permissions and Keychain ACLs
//! persist across updates without requiring `sudo`, system trust prompts, or
//! touching the user's `login.keychain-db`.
#![forbid(unsafe_code)]

use std::{
   env,
   fs::{
      self,
      File,
      OpenOptions,
   },
   io::{
      ErrorKind,
      Read,
      Write,
   },
   os::unix::fs::{
      OpenOptionsExt,
      PermissionsExt,
   },
   path::{
      Path,
      PathBuf,
   },
   process::{
      Command,
      Stdio,
   },
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
   time::{
      Duration,
      Instant,
      SystemTime,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};

const KEYCHAIN_FILE: &str = "phencord-signing.keychain-db";
const PASSPHRASE_FILE: &str = "passphrase";
const IDENTITY_SHA1_FILE: &str = "identity.sha1";
const LOCK_FILE: &str = ".init.lock";
const CERT_COMMON_NAME: &str = "Phencord Local Signer";
const LOCK_WAIT_TIMEOUT: Duration = Duration::from_secs(15);
const STALE_LOCK_AGE: Duration = Duration::from_secs(60);

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Result of signing a macOS target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MacosSignMode {
   /// Signed with the persistent local certificate (40-char uppercase hex
   /// SHA-1 fingerprint).
   PersistentIdentity(String),
   /// Signed with ad-hoc fallback (`--sign -`).
   AdHocFallback,
}

#[derive(Clone, Debug)]
pub(crate) struct LocalSignerIdentity {
   pub(crate) keychain_path: PathBuf,
   pub(crate) passphrase:    String,
   pub(crate) sha1:          String,
}

struct TempFileGuard(Vec<PathBuf>);

impl TempFileGuard {
   fn new() -> Self {
      Self(Vec::new())
   }

   fn track(&mut self, path: PathBuf) {
      self.0.push(path);
   }
}

impl Drop for TempFileGuard {
   fn drop(&mut self) {
      for p in self.0.iter().rev() {
         let _ = fs::remove_file(p);
      }
   }
}

struct InitLockGuard(PathBuf);

impl Drop for InitLockGuard {
   fn drop(&mut self) {
      let _ = fs::remove_file(&self.0);
   }
}

/// Resolves Phencord's default signing directory (`$PHENCORD_HOME/signing` or
/// `~/Library/Application Support/Phencord/signing`).
pub(crate) fn default_signing_dir() -> Result<PathBuf> {
   let root = if let Some(custom) = env::var_os("PHENCORD_HOME").filter(|v| !v.is_empty()) {
      PathBuf::from(custom)
   } else {
      let home = env::var_os("HOME")
         .filter(|v| !v.is_empty())
         .context("HOME environment variable is not set")?;
      PathBuf::from(home)
         .join("Library")
         .join("Application Support")
         .join("Phencord")
   };
   Ok(root.join("signing"))
}

fn reject_symlink(path: &Path, label: &str) -> Result<()> {
   if let Ok(meta) = fs::symlink_metadata(path) {
      if meta.file_type().is_symlink() {
         bail!("refusing to use symlinked {label}: {}", path.display());
      }
   }
   Ok(())
}

fn ensure_private_dir(dir: &Path) -> Result<()> {
   reject_symlink(dir, "signing directory")?;
   if let Some(parent) = dir.parent() {
      reject_symlink(parent, "signing parent directory")?;
   }
   fs::create_dir_all(dir)
      .with_context(|| format!("failed to create signing directory {}", dir.display()))?;
   let meta = fs::symlink_metadata(dir)
      .with_context(|| format!("failed to stat signing directory {}", dir.display()))?;
   if meta.file_type().is_symlink() || !meta.is_dir() {
      bail!("signing path is not a regular directory: {}", dir.display());
   }
   fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
      .with_context(|| format!("failed to chmod 0700 {}", dir.display()))?;
   Ok(())
}

fn acquire_init_lock(dir: &Path) -> Result<InitLockGuard> {
   let lock_path = dir.join(LOCK_FILE);
   let deadline = Instant::now() + LOCK_WAIT_TIMEOUT;
   loop {
      reject_symlink(&lock_path, "signing lock file")?;
      match OpenOptions::new()
         .write(true)
         .create_new(true)
         .mode(0o600)
         .open(&lock_path)
      {
         Ok(mut f) => {
            let _ = writeln!(f, "{}", std::process::id());
            return Ok(InitLockGuard(lock_path));
         },
         Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            if let Ok(meta) = fs::symlink_metadata(&lock_path) {
               let is_stale = meta
                  .modified()
                  .ok()
                  .and_then(|m| SystemTime::now().duration_since(m).ok())
                  .is_some_and(|age| age > STALE_LOCK_AGE);
               if is_stale {
                  let _ = fs::remove_file(&lock_path);
                  continue;
               }
            }
            if Instant::now() >= deadline {
               bail!(
                  "timed out waiting for signing keychain lock {}",
                  lock_path.display()
               );
            }
            std::thread::sleep(Duration::from_millis(50));
         },
         Err(e) => {
            return Err(e)
               .with_context(|| format!("failed to acquire lock {}", lock_path.display()));
         },
      }
   }
}

fn random_hex(num_bytes: usize) -> Result<String> {
   let mut raw = vec![0u8; num_bytes];
   let mut f = File::open("/dev/urandom").context("failed to open /dev/urandom")?;
   f.read_exact(&mut raw)
      .context("failed to read random bytes from /dev/urandom")?;
   let mut out = String::with_capacity(num_bytes * 2);
   for b in raw {
      use std::fmt::Write as _;
      let _ = write!(out, "{b:02x}");
   }
   Ok(out)
}

fn write_private_file_atomic(dir: &Path, name: &str, contents: &[u8]) -> Result<PathBuf> {
   let dst = dir.join(name);
   reject_symlink(&dst, name)?;
   let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
   let tmp = dir.join(format!(".{name}.tmp.{}.{seq}", std::process::id()));
   let write_res = (|| -> Result<()> {
      let mut f = OpenOptions::new()
         .write(true)
         .create_new(true)
         .mode(0o600)
         .open(&tmp)
         .with_context(|| format!("failed to create temp file {}", tmp.display()))?;
      f.write_all(contents)?;
      f.sync_all()?;
      Ok(())
   })();
   if let Err(err) = write_res {
      let _ = fs::remove_file(&tmp);
      return Err(err);
   }
   let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
   if let Err(err) = fs::rename(&tmp, &dst) {
      let _ = fs::remove_file(&tmp);
      return Err(err).with_context(|| format!("failed to finalize {}", dst.display()));
   }
   Ok(dst)
}

fn read_regular_text(path: &Path, label: &str) -> Result<String> {
   let meta = fs::symlink_metadata(path)
      .with_context(|| format!("{label} missing at {}", path.display()))?;
   if meta.file_type().is_symlink() || !meta.is_file() {
      bail!("{label} is not a regular file: {}", path.display());
   }
   let raw = fs::read_to_string(path)
      .with_context(|| format!("failed to read {label} at {}", path.display()))?;
   Ok(raw.trim().to_owned())
}

fn validate_sha1_hex(raw: &str) -> Result<String> {
   let trimmed = raw.trim();
   if trimmed.len() != 40 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
      bail!("invalid signing certificate SHA-1 fingerprint");
   }
   Ok(trimmed.to_ascii_uppercase())
}

fn parse_openssl_sha1_fingerprint(output: &str) -> Result<String> {
   let after_eq = output
      .split_once('=')
      .map(|(_, rhs)| rhs)
      .unwrap_or(output);
   let hex: String = after_eq
      .chars()
      .filter(|c| c.is_ascii_hexdigit())
      .collect();
   validate_sha1_hex(&hex)
}

fn run_cmd_checked(cmd: &mut Command, context: &str) -> Result<String> {
   let out = cmd
      .stdin(Stdio::null())
      .output()
      .with_context(|| format!("failed to run {context}"))?;
   if !out.status.success() {
      let stderr = String::from_utf8_lossy(&out.stderr);
      let stdout = String::from_utf8_lossy(&out.stdout);
      let detail = if !stderr.trim().is_empty() {
         stderr.trim()
      } else {
         stdout.trim()
      };
      bail!("{context} failed ({}): {detail}", out.status);
   }
   Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn unlock_and_verify_keychain(id: &LocalSignerIdentity) -> Result<()> {
   run_cmd_checked(
      Command::new("/usr/bin/security")
         .arg("unlock-keychain")
         .arg("-p")
         .arg(&id.passphrase)
         .arg(&id.keychain_path),
      "security unlock-keychain",
   )?;
   let found = run_cmd_checked(
      Command::new("/usr/bin/security")
         .args(["find-identity", "-p", "codesigning"])
         .arg(&id.keychain_path),
      "security find-identity",
   )?;
   if !found.to_ascii_uppercase().contains(&id.sha1) {
      bail!(
         "signing identity {} not found in {}",
         id.sha1,
         id.keychain_path.display()
      );
   }
   Ok(())
}

fn load_existing_identity_locked(signing_dir: &Path) -> Result<Option<LocalSignerIdentity>> {
   let kc_path = signing_dir.join(KEYCHAIN_FILE);
   reject_symlink(&kc_path, "signing keychain")?;
   let meta = match fs::symlink_metadata(&kc_path) {
      Ok(m) => m,
      Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
      Err(e) => return Err(e.into()),
   };
   if !meta.is_file() {
      bail!(
         "signing keychain path is not a regular file: {}",
         kc_path.display()
      );
   }
   let passphrase = read_regular_text(&signing_dir.join(PASSPHRASE_FILE), "signing passphrase")?;
   if passphrase.is_empty() {
      bail!("signing passphrase file is empty");
   }
   let sha1_raw = read_regular_text(&signing_dir.join(IDENTITY_SHA1_FILE), "signing identity")?;
   let sha1 = validate_sha1_hex(&sha1_raw)?;
   let id = LocalSignerIdentity {
      keychain_path: kc_path,
      passphrase,
      sha1,
   };
   unlock_and_verify_keychain(&id).with_context(|| {
      format!(
         "existing signing keychain at {} could not be unlocked or verified; \
          refusing to rotate certificate automatically so macOS permissions are not reset",
         id.keychain_path.display()
      )
   })?;
   Ok(Some(id))
}

fn create_new_identity_locked(signing_dir: &Path) -> Result<LocalSignerIdentity> {
   let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
   let pid = std::process::id();
   let tag = format!("{pid}.{seq}");

   let mut cleanup = TempFileGuard::new();
   let cnf_path = signing_dir.join(format!(".openssl-{tag}.cnf"));
   let key_path = signing_dir.join(format!(".key-{tag}.pem"));
   let cert_path = signing_dir.join(format!(".cert-{tag}.pem"));
   let p12_path = signing_dir.join(format!(".id-{tag}.p12"));
   let p12_pw_path = signing_dir.join(format!(".p12pw-{tag}"));
   let tmp_kc_path = signing_dir.join(format!(".phencord-signing-{tag}.keychain-db"));
   for p in [
      &cnf_path,
      &key_path,
      &cert_path,
      &p12_path,
      &p12_pw_path,
      &tmp_kc_path,
   ] {
      cleanup.track(p.clone());
   }

   let kc_pass = random_hex(32)?;
   let p12_pass = random_hex(16)?;

   let openssl_cnf = format!(
      "[req]\n\
       distinguished_name = dn\n\
       x509_extensions = v3_codesign\n\
       prompt = no\n\
       \n\
       [dn]\n\
       CN = {CERT_COMMON_NAME}\n\
       \n\
       [v3_codesign]\n\
       basicConstraints = critical, CA:FALSE\n\
       keyUsage = critical, digitalSignature\n\
       extendedKeyUsage = critical, codeSigning\n"
   );
   write_private_file_atomic(
      signing_dir,
      cnf_path.file_name().unwrap().to_str().unwrap(),
      openssl_cnf.as_bytes(),
   )?;
   write_private_file_atomic(
      signing_dir,
      p12_pw_path.file_name().unwrap().to_str().unwrap(),
      p12_pass.as_bytes(),
   )?;

   run_cmd_checked(
      Command::new("/usr/bin/openssl")
         .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "3650",
            "-config",
         ])
         .arg(&cnf_path)
         .arg("-keyout")
         .arg(&key_path)
         .arg("-out")
         .arg(&cert_path),
      "openssl req (generate Phencord Local Signer certificate)",
   )?;

   let fp_out = run_cmd_checked(
      Command::new("/usr/bin/openssl")
         .args(["x509", "-in"])
         .arg(&cert_path)
         .args(["-noout", "-fingerprint", "-sha1"]),
      "openssl x509 -fingerprint",
   )?;
   let sha1 = parse_openssl_sha1_fingerprint(&fp_out)?;

   let passout_arg = format!("file:{}", p12_pw_path.display());
   run_cmd_checked(
      Command::new("/usr/bin/openssl")
         .args(["pkcs12", "-export", "-in"])
         .arg(&cert_path)
         .arg("-inkey")
         .arg(&key_path)
         .arg("-out")
         .arg(&p12_path)
         .arg("-passout")
         .arg(&passout_arg),
      "openssl pkcs12 -export",
   )?;

   run_cmd_checked(
      Command::new("/usr/bin/security")
         .arg("create-keychain")
         .arg("-p")
         .arg(&kc_pass)
         .arg(&tmp_kc_path),
      "security create-keychain",
   )?;
   let _ = fs::set_permissions(&tmp_kc_path, fs::Permissions::from_mode(0o600));

   run_cmd_checked(
      Command::new("/usr/bin/security")
         .arg("set-keychain-settings")
         .arg(&tmp_kc_path),
      "security set-keychain-settings",
   )?;
   run_cmd_checked(
      Command::new("/usr/bin/security")
         .arg("unlock-keychain")
         .arg("-p")
         .arg(&kc_pass)
         .arg(&tmp_kc_path),
      "security unlock-keychain",
   )?;
   run_cmd_checked(
      Command::new("/usr/bin/security")
         .arg("import")
         .arg(&p12_path)
         .arg("-k")
         .arg(&tmp_kc_path)
         .arg("-P")
         .arg(&p12_pass)
         .args(["-T", "/usr/bin/codesign"]),
      "security import signing identity",
   )?;
   run_cmd_checked(
      Command::new("/usr/bin/security")
         .args([
            "set-key-partition-list",
            "-S",
            "apple-tool:,apple:,codesign:",
            "-s",
            "-k",
         ])
         .arg(&kc_pass)
         .arg(&tmp_kc_path),
      "security set-key-partition-list",
   )?;

   let final_kc = signing_dir.join(KEYCHAIN_FILE);
   reject_symlink(&final_kc, "signing keychain")?;
   write_private_file_atomic(signing_dir, PASSPHRASE_FILE, kc_pass.as_bytes())?;
   write_private_file_atomic(signing_dir, IDENTITY_SHA1_FILE, sha1.as_bytes())?;
   fs::rename(&tmp_kc_path, &final_kc)
      .with_context(|| format!("failed to finalize keychain {}", final_kc.display()))?;
   let _ = fs::set_permissions(&final_kc, fs::Permissions::from_mode(0o600));

   let id = LocalSignerIdentity {
      keychain_path: final_kc,
      passphrase: kc_pass,
      sha1,
   };
   unlock_and_verify_keychain(&id)?;
   Ok(id)
}

/// Ensures a persistent local macOS code-signing identity exists inside
/// `signing_dir` and returns it ready for `/usr/bin/codesign`.
pub(crate) fn ensure_local_signer_in(signing_dir: &Path) -> Result<LocalSignerIdentity> {
   ensure_private_dir(signing_dir)?;
   let _lock = acquire_init_lock(signing_dir)?;
   if let Some(existing) = load_existing_identity_locked(signing_dir)? {
      return Ok(existing);
   }
   create_new_identity_locked(signing_dir)
}

/// Loads an existing persistent signing identity from `signing_dir` without
/// creating one if none exists.
pub(crate) fn load_existing_signer_in(signing_dir: &Path) -> Result<Option<LocalSignerIdentity>> {
   if !signing_dir.exists() {
      return Ok(None);
   }
   reject_symlink(signing_dir, "signing directory")?;
   let _lock = acquire_init_lock(signing_dir)?;
   load_existing_identity_locked(signing_dir)
}

fn codesign_with_identity(target: &Path, deep: bool, id: &LocalSignerIdentity) -> Result<()> {
   unlock_and_verify_keychain(id)?;
   let mut cmd = Command::new("/usr/bin/codesign");
   cmd.arg("--force");
   if deep {
      cmd.arg("--deep");
   }
   cmd.arg("--timestamp=none")
      .arg("--keychain")
      .arg(&id.keychain_path)
      .arg("--sign")
      .arg(&id.sha1)
      .arg("--")
      .arg(target);
   run_cmd_checked(&mut cmd, "codesign (persistent local signer)")?;
   Ok(())
}

fn codesign_adhoc(target: &Path, deep: bool) -> Result<()> {
   let mut cmd = Command::new("/usr/bin/codesign");
   cmd.arg("--force");
   if deep {
      cmd.arg("--deep");
   }
   cmd.args(["--sign", "-", "--"]).arg(target);
   run_cmd_checked(&mut cmd, "codesign (ad-hoc)")?;
   Ok(())
}

/// Signs `target` using the persistent local signer stored in `signing_dir`.
///
/// When `create_if_missing` is `true`, creates the local signer once if absent.
/// If a signing keychain ALREADY exists on disk but is unreadable/corrupt, this
/// fails closed rather than silently downgrading to ad-hoc signing (which would
/// reset macOS TCC permissions).
pub(crate) fn sign_macos_target_in(
   target: &Path,
   deep: bool,
   signing_dir: &Path,
   create_if_missing: bool,
) -> Result<MacosSignMode> {
   let kc_exists = fs::symlink_metadata(signing_dir.join(KEYCHAIN_FILE)).is_ok();
   let identity = if create_if_missing {
      match ensure_local_signer_in(signing_dir) {
         Ok(id) => Some(id),
         Err(err) if kc_exists => return Err(err),
         Err(err) => {
            eprintln!(
               "Warning: persistent macOS signer unavailable ({err:#}); falling back to ad-hoc signing"
            );
            None
         },
      }
   } else {
      load_existing_signer_in(signing_dir)?
   };

   if let Some(id) = identity {
      codesign_with_identity(target, deep, &id)?;
      return Ok(MacosSignMode::PersistentIdentity(id.sha1));
   }

   codesign_adhoc(target, deep)?;
   Ok(MacosSignMode::AdHocFallback)
}

/// Signs a macOS `.app` bundle (or executable) deeply using Phencord's
/// persistent local signing identity so TCC permissions and Keychain ACLs
/// survive Discord Phoenix updates.
pub fn sign_macos_bundle(bundle_or_exe: &Path) -> Result<MacosSignMode> {
   match default_signing_dir() {
      Ok(dir) => sign_macos_target_in(bundle_or_exe, true, &dir, true),
      Err(err) => {
         eprintln!(
            "Warning: could not resolve Phencord signing dir ({err:#}); falling back to ad-hoc signing"
         );
         codesign_adhoc(bundle_or_exe, true)?;
         Ok(MacosSignMode::AdHocFallback)
      },
   }
}

/// Signs ONLY a standalone dylib/binary (never touching any `.app` bundle)
/// using the existing persistent local signing identity if present, or ad-hoc
/// fallback otherwise.
pub fn sign_macos_dylib_preserve_identity(dylib: &Path) -> Result<MacosSignMode> {
   if let Ok(dir) = default_signing_dir() {
      if let Ok(Some(id)) = load_existing_signer_in(&dir) {
         if codesign_with_identity(dylib, false, &id).is_ok() {
            return Ok(MacosSignMode::PersistentIdentity(id.sha1));
         }
      }
   }
   codesign_adhoc(dylib, false)?;
   Ok(MacosSignMode::AdHocFallback)
}

#[cfg(test)]
#[path = "macos_sign_tests.rs"]
mod tests;
