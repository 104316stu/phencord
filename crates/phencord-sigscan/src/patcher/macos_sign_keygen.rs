//! Certificate generation, `security -i` stdin provisioning, and atomic
//! private file helpers for Phencord's persistent macOS code-signing identity.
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
   LocalSignerIdentity,
   reject_symlink,
   verify_identity_in_keychain,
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

/// Formats a single double-quoted token for `/usr/bin/security -i` stdin,
/// rejecting control characters so command injection is impossible.
pub(super) fn quote_security_arg(raw: &str) -> Result<String> {
   if raw.bytes().any(|b| b < 0x20 || b == 0x7F) {
      bail!("refusing control character in security -i argument");
   }
   let mut out = String::with_capacity(raw.len() + 2);
   out.push('"');
   for ch in raw.chars() {
      if ch == '"' || ch == '\\' {
         out.push('\\');
      }
      out.push(ch);
   }
   out.push('"');
   Ok(out)
}

/// Executes one or more `/usr/bin/security` subcommands over stdin (`security
/// -i`) so passphrases never appear in process argv (`ps`).
pub(super) fn run_security_stdin(script: &str, context: &str) -> Result<String> {
   let mut child = Command::new("/usr/bin/security")
      .arg("-i")
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .with_context(|| format!("failed to spawn /usr/bin/security -i ({context})"))?;
   if let Some(mut stdin) = child.stdin.take() {
      stdin
         .write_all(script.as_bytes())
         .with_context(|| format!("failed writing stdin to security -i ({context})"))?;
   }
   let out = child
      .wait_with_output()
      .with_context(|| format!("failed waiting for security -i ({context})"))?;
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
   let after_eq = output.split_once('=').map(|(_, rhs)| rhs).unwrap_or(output);
   let hex: String = after_eq.chars().filter(|c| c.is_ascii_hexdigit()).collect();
   validate_sha1_hex(&hex)
}

pub(super) fn random_hex(num_bytes: usize) -> Result<String> {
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

/// Removes stale ephemeral keygen temp files left behind if a previous process
/// was killed (`SIGKILL`) mid-provisioning. Must be called while holding the
/// exclusive `signing/.init.lock` file lock.
pub(super) fn sweep_stale_keygen_temps_locked(signing_dir: &Path) {
   let Ok(entries) = fs::read_dir(signing_dir) else {
      return;
   };
   for entry in entries.flatten() {
      let name = entry.file_name();
      let s = name.to_string_lossy();
      let is_keygen_temp = (s.starts_with(".openssl-") && s.ends_with(".cnf"))
         || (s.starts_with(".key-") && s.ends_with(".pem"))
         || (s.starts_with(".cert-") && s.ends_with(".pem"))
         || (s.starts_with(".id-") && s.ends_with(".p12"))
         || s.starts_with(".p12pw-");
      if !is_keygen_temp {
         continue;
      }
      let p = entry.path();
      if fs::symlink_metadata(&p).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) {
         let _ = fs::remove_file(&p);
      }
   }
}

/// Generates a fresh 10-year RSA-2048 X.509 Code Signing certificate using
/// stock macOS `/usr/bin/openssl`, imports it into `target_keychain` over
/// `security -i` stdin (NEVER widening the key partition list or storing any
/// passphrase on disk), and persists ONLY the public 40-char SHA-1 fingerprint
/// in `signing_dir/identity.sha1`.
pub(super) fn create_new_identity_in_keychain_locked(
   signing_dir: &Path,
   target_keychain: &Path,
   preauthorize_codesign_for_test: Option<&str>,
) -> Result<LocalSignerIdentity> {
   let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
   let pid = std::process::id();
   let tag = format!("{pid}.{seq}");

   let mut cleanup = TempFileGuard::new();
   let cnf_path = signing_dir.join(format!(".openssl-{tag}.cnf"));
   let key_path = signing_dir.join(format!(".key-{tag}.pem"));
   let cert_path = signing_dir.join(format!(".cert-{tag}.pem"));
   let p12_path = signing_dir.join(format!(".id-{tag}.p12"));
   let p12_pw_path = signing_dir.join(format!(".p12pw-{tag}"));
   for p in [&cnf_path, &key_path, &cert_path, &p12_path, &p12_pw_path] {
      cleanup.track(p.clone());
   }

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
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "3650", "-config",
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
         // The name of the key in Keychain Access, where a person can delete it.
         .args(["pkcs12", "-export", "-name", CERT_COMMON_NAME, "-in"])
         .arg(&cert_path)
         .arg("-inkey")
         .arg(&key_path)
         .arg("-out")
         .arg(&p12_path)
         .arg("-passout")
         .arg(&passout_arg),
      "openssl pkcs12 -export",
   )?;

   let q_p12 = quote_security_arg(&p12_path.to_string_lossy())?;
   let q_kc = quote_security_arg(&target_keychain.to_string_lossy())?;
   let q_p12_pass = quote_security_arg(&p12_pass)?;

   // Production leaves the key's ACL/partition list untouched so macOS
   // SecurityAgent enforces explicit user consent rather than allowing silent
   // signing by any same-user process. Isolated tests pass a throwaway
   // keychain password to keep headless CI non-interactive. Each subcommand
   // runs in its own `security -i` invocation because interactive mode only
   // returns the exit status of the last line.
   if let Some(test_kc_pass) = preauthorize_codesign_for_test {
      let q_kc_pass = quote_security_arg(test_kc_pass)?;
      run_security_stdin(
         &format!("unlock-keychain -p {q_kc_pass} {q_kc}\n"),
         "security unlock test keychain",
      )?;
      run_security_stdin(
         &format!("import {q_p12} -k {q_kc} -P {q_p12_pass} -T /usr/bin/codesign\n"),
         "security import signing identity",
      )?;
      run_security_stdin(
         &format!(
            "set-key-partition-list -S apple-tool:,apple:,codesign: -s -k {q_kc_pass} {q_kc}\n"
         ),
         "security set-key-partition-list",
      )?;
   } else {
      run_security_stdin(
         &format!("import {q_p12} -k {q_kc} -P {q_p12_pass}\n"),
         "security import signing identity",
      )?;
   }

   let id = LocalSignerIdentity {
      keychain_path: target_keychain.to_path_buf(),
      sha1:          sha1.clone(),
   };
   verify_identity_in_keychain(&id)?;
   write_private_file_atomic(signing_dir, IDENTITY_SHA1_FILE, sha1.as_bytes())?;
   Ok(id)
}
