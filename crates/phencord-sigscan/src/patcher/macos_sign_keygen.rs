//! Certificate generation, private keychain provisioning, and atomic private
//! file helpers for Phencord's persistent macOS code-signing identity.
#![forbid(unsafe_code)]

use std::{
   fs::{
      self,
      File,
      OpenOptions,
   },
   io::{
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
};

use anyhow::{
   Context,
   Result,
   bail,
};

use super::{
   IDENTITY_SHA1_FILE,
   KEYCHAIN_FILE,
   LocalSignerIdentity,
   PASSPHRASE_FILE,
   reject_symlink,
   unlock_and_verify_keychain,
};

const CERT_COMMON_NAME: &str = "Phencord Local Signer";

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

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

pub(super) fn run_cmd_checked(cmd: &mut Command, context: &str) -> Result<String> {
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

pub(super) fn validate_sha1_hex(raw: &str) -> Result<String> {
   let trimmed = raw.trim();
   if trimmed.len() != 40 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
      bail!("invalid signing certificate SHA-1 fingerprint");
   }
   Ok(trimmed.to_ascii_uppercase())
}

pub(super) fn parse_openssl_sha1_fingerprint(output: &str) -> Result<String> {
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

/// Generates a fresh 10-year RSA-2048 X.509 Code Signing certificate using
/// stock macOS `/usr/bin/openssl` and imports it into a private `0600`
/// keychain inside `signing_dir` with `/usr/bin/codesign` pre-authorized.
pub(super) fn create_new_identity_locked(signing_dir: &Path) -> Result<LocalSignerIdentity> {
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
