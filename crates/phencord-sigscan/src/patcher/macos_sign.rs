//! Persistent machine-local macOS code-signing identity (`Phencord Local
//! Signer`).
//!
//! Ad-hoc signatures (`codesign --sign -`) bind macOS TCC permissions
//! (Microphone, Camera, Screen Recording, Accessibility, Input Monitoring) and
//! Keychain ACLs to a binary's volatile `cdhash`, causing every Discord Phoenix
//! update to wipe granted permissions.
//!
//! Signing with a persistent local X.509 Code Signing certificate stored in
//! the user's `login.keychain-db` anchors the bundle's Designated Requirement
//! to `identifier "<bundle-id>" and certificate leaf = H"<sha1>"`. Subsequent
//! Discord updates signed with the same certificate retain an identical
//! Designated Requirement so TCC permissions survive updates without `sudo` or
//! storing any plaintext passphrase on disk. Because the private key's ACL is
//! never silently widened, macOS SecurityAgent enforces user authorization
//! before `codesign` accesses the key.
//!
//! What Discord itself keeps in the keychain gains nothing from it. Unless
//! Apple has issued the certificate, macOS opens such a record only for the
//! exact program that wrote it (`partition_id` `cdhash:...`). An update inside
//! Discord therefore hands the record over (`self_update/sign_in.rs` of
//! `phencord-host`).
#![forbid(unsafe_code)]

#[path = "macos_sign_keygen.rs"] mod keygen;

use std::{
   env,
   fs::{
      self,
      File,
      OpenOptions,
   },
   io::ErrorKind,
   os::unix::fs::{
      OpenOptionsExt,
      PermissionsExt,
   },
   path::{
      Path,
      PathBuf,
   },
   process::Command,
};

use anyhow::{
   Context,
   Result,
   bail,
};
use keygen::{
   create_new_identity_in_keychain_locked,
   run_cmd_checked,
   sweep_stale_keygen_temps_locked,
   validate_sha1_hex,
};
#[cfg(test)]
use keygen::{
   parse_openssl_sha1_fingerprint,
   quote_security_arg,
   random_hex,
   run_security_stdin,
};

pub(super) const IDENTITY_SHA1_FILE: &str = "identity.sha1";
const LOCK_FILE: &str = ".init.lock";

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
pub(super) struct LocalSignerIdentity {
   pub(super) keychain_path: PathBuf,
   pub(super) sha1:          String,
}

/// Resolves Phencord's default signing metadata directory
/// (`$PHENCORD_HOME/signing` or `~/Library/Application
/// Support/Phencord/signing`). Contains only the public SHA-1 fingerprint and
/// lock file, never any private key or passphrase.
fn default_signing_dir() -> Result<PathBuf> {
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

/// Whether this Mac has a key for Discord already. The first signature with a
/// new one is the only one macOS wants the password for.
pub fn has_signing_key() -> bool {
   default_signing_dir().is_ok_and(|dir| dir.join(IDENTITY_SHA1_FILE).is_file())
}

/// Resolves the current user's default login keychain path.
fn resolve_login_keychain() -> Result<PathBuf> {
   if let Ok(out) = run_cmd_checked(
      Command::new("/usr/bin/security").args(["default-keychain", "-d", "user"]),
      "security default-keychain",
   ) {
      let trimmed = out.trim().trim_matches('"');
      if !trimmed.is_empty() {
         let p = PathBuf::from(trimmed);
         if p.is_file() {
            return Ok(p);
         }
      }
   }
   usual_keychain().context("user login keychain not found")
}

/// The keychain every account has, whatever its default one is today.
fn usual_keychain() -> Option<PathBuf> {
   let home = env::var_os("HOME").filter(|v| !v.is_empty())?;
   let path = PathBuf::from(home).join("Library/Keychains/login.keychain-db");
   path.is_file().then_some(path)
}

pub(super) fn reject_symlink(path: &Path, label: &str) -> Result<()> {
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

/// Acquires an OS-managed exclusive lock on `dir/.init.lock` (`File::lock`),
/// automatically released by the kernel even on process crash.
fn acquire_init_lock(dir: &Path) -> Result<File> {
   let lock_path = dir.join(LOCK_FILE);
   reject_symlink(&lock_path, "signing lock file")?;
   let file = OpenOptions::new()
      .create(true)
      .write(true)
      .truncate(false)
      .mode(0o600)
      .open(&lock_path)
      .with_context(|| format!("failed to open lock file {}", lock_path.display()))?;
   file
      .lock()
      .with_context(|| format!("failed to lock {}", lock_path.display()))?;
   Ok(file)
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

/// Whether this keychain holds the identity, or without one any keychain macOS
/// searches. A locked keychain lists what is in it too.
fn is_listed(sha1: &str, keychain: Option<&Path>) -> Result<bool> {
   let found = run_cmd_checked(
      Command::new("/usr/bin/security")
         .args(["find-identity", "-p", "codesigning"])
         .args(keychain),
      "security find-identity",
   )?;
   Ok(found.to_ascii_uppercase().contains(sha1))
}

/// Whether another keychain has the identity. The usual one is asked by its
/// name too, because it can be missing among those macOS searches.
fn is_elsewhere(sha1: &str, usual: Option<&Path>) -> Result<bool> {
   Ok(is_listed(sha1, None)? || (usual.is_some() && is_listed(sha1, usual)?))
}

pub(super) fn verify_identity_in_keychain(id: &LocalSignerIdentity) -> Result<()> {
   if !is_listed(&id.sha1, Some(&id.keychain_path))? {
      bail!(
         "signing identity {} not found in {}",
         id.sha1,
         id.keychain_path.display()
      );
   }
   Ok(())
}

/// The recorded identity, or `None` when there is none any more. Somebody can
/// delete the key in Keychain Access, and then nothing brings it back: the next
/// signature needs a new one, and macOS asks for its permissions again.
fn load_existing_identity_locked(
   signing_dir: &Path,
   target_keychain: &Path,
) -> Result<Option<LocalSignerIdentity>> {
   let sha_path = signing_dir.join(IDENTITY_SHA1_FILE);
   reject_symlink(&sha_path, "signing identity")?;
   match fs::symlink_metadata(&sha_path) {
      Ok(m) if !m.is_file() => {
         bail!(
            "signing identity path is not a regular file: {}",
            sha_path.display()
         );
      },
      Ok(_) => {},
      Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
      Err(e) => return Err(e.into()),
   }
   let sha1_raw = read_regular_text(&sha_path, "signing identity")?;
   let sha1 = validate_sha1_hex(&sha1_raw)?;
   if is_listed(&sha1, Some(target_keychain))? {
      return Ok(Some(LocalSignerIdentity {
         keychain_path: target_keychain.to_path_buf(),
         sha1,
      }));
   }
   if is_elsewhere(&sha1, usual_keychain().as_deref())? {
      bail!(
         "recorded signing identity {sha1} is missing from {}, another keychain has it; \
          refusing to rotate certificate automatically so macOS permissions are not reset",
         target_keychain.display()
      );
   }
   Ok(None)
}

pub(crate) fn ensure_local_signer_in(
   signing_dir: &Path,
   target_keychain: &Path,
   preauthorize_codesign_for_test: Option<&str>,
) -> Result<LocalSignerIdentity> {
   ensure_private_dir(signing_dir)?;
   let _lock = acquire_init_lock(signing_dir)?;
   sweep_stale_keygen_temps_locked(signing_dir);
   if let Some(existing) = load_existing_identity_locked(signing_dir, target_keychain)? {
      return Ok(existing);
   }
   create_new_identity_in_keychain_locked(
      signing_dir,
      target_keychain,
      preauthorize_codesign_for_test,
   )
}

pub(crate) fn load_existing_signer_in(
   signing_dir: &Path,
   target_keychain: &Path,
) -> Result<Option<LocalSignerIdentity>> {
   if !signing_dir.exists() {
      return Ok(None);
   }
   reject_symlink(signing_dir, "signing directory")?;
   let _lock = acquire_init_lock(signing_dir)?;
   sweep_stale_keygen_temps_locked(signing_dir);
   load_existing_identity_locked(signing_dir, target_keychain)
}

fn codesign_with_identity(target: &Path, deep: bool, id: &LocalSignerIdentity) -> Result<()> {
   verify_identity_in_keychain(id)?;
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

/// Signs `target` using the persistent local signer recorded in `signing_dir`
/// and stored in `target_keychain`.
///
/// When `create_if_missing` is `true`, provisions the local signer once if no
/// `identity.sha1` exists yet or its key was deleted. If `identity.sha1`
/// exists and the keychain cannot be read, or another keychain holds the key,
/// fails closed rather than silently downgrading to ad-hoc signing (which would
/// reset macOS TCC permissions).
///
/// Otherwise Phencord has just been taken out, and without a signature macOS
/// does not start Discord any more. A key that cannot be used, because somebody
/// denied it for example, does not stop that.
pub(crate) fn sign_macos_target_in(
   target: &Path,
   deep: bool,
   signing_dir: &Path,
   target_keychain: &Path,
   create_if_missing: bool,
   preauthorize_codesign_for_test: Option<&str>,
) -> Result<MacosSignMode> {
   let id_exists = fs::symlink_metadata(signing_dir.join(IDENTITY_SHA1_FILE)).is_ok();
   let sign_with_key = || {
      let identity = if create_if_missing {
         match ensure_local_signer_in(signing_dir, target_keychain, preauthorize_codesign_for_test)
         {
            Ok(id) => Some(id),
            Err(err) if id_exists => return Err(err),
            Err(err) => {
               eprintln!(
                  "Warning: persistent macOS signer unavailable ({err:#}); falling back to ad-hoc signing"
               );
               None
            },
         }
      } else {
         load_existing_signer_in(signing_dir, target_keychain)?
      };
      identity
         .map(|id| codesign_with_identity(target, deep, &id).map(|()| id.sha1))
         .transpose()
   };
   match sign_with_key() {
      Ok(Some(sha1)) => return Ok(MacosSignMode::PersistentIdentity(sha1)),
      Ok(None) => {},
      Err(err) if create_if_missing => return Err(err),
      Err(err) => eprintln!("Warning: {err:#}; falling back to ad-hoc signing"),
   }

   codesign_adhoc(target, deep)?;
   Ok(MacosSignMode::AdHocFallback)
}

/// Signs a macOS `.app` bundle (or executable) deeply using Phencord's
/// persistent local signing identity in `login.keychain-db` so TCC permissions
/// survive Discord Phoenix updates.
pub fn sign_macos_bundle(bundle_or_exe: &Path) -> Result<MacosSignMode> {
   match (default_signing_dir(), resolve_login_keychain()) {
      (Ok(dir), Ok(kc)) => sign_macos_target_in(bundle_or_exe, true, &dir, &kc, true, None),
      (dir_res, kc_res) => {
         let err = dir_res
            .and_then(|_| kc_res.map(|_| ()))
            .err()
            .map(|e| format!("{e:#}"))
            .unwrap_or_default();
         eprintln!(
            "Warning: could not resolve Phencord signer ({err}); falling back to ad-hoc signing"
         );
         codesign_adhoc(bundle_or_exe, true)?;
         Ok(MacosSignMode::AdHocFallback)
      },
   }
}

/// Re-signs a macOS `.app` bundle deeply using an ALREADY provisioned local
/// signing identity if present, or ad-hoc otherwise — never creating a new
/// certificate (used by `unpatch_install`).
pub fn sign_macos_bundle_existing_only(bundle_or_exe: &Path) -> Result<MacosSignMode> {
   if let (Ok(dir), Ok(kc)) = (default_signing_dir(), resolve_login_keychain()) {
      return sign_macos_target_in(bundle_or_exe, true, &dir, &kc, false, None);
   }
   codesign_adhoc(bundle_or_exe, true)?;
   Ok(MacosSignMode::AdHocFallback)
}

/// Signs ONLY a standalone dylib/binary (never touching any `.app` bundle)
/// using the existing persistent local signing identity if present, or ad-hoc
/// fallback otherwise.
pub fn sign_macos_dylib_preserve_identity(dylib: &Path) -> Result<MacosSignMode> {
   if let (Ok(dir), Ok(kc)) = (default_signing_dir(), resolve_login_keychain()) {
      if let Ok(Some(id)) = load_existing_signer_in(&dir, &kc) {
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
