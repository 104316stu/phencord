//! Pure-safe Downloads helpers with strict filename sanitization, symlink
//! escape rejection, atomic no-clobber writes (`create_new` + `hard_link`), and
//! SSRF-filtered Discord CDN streaming directly to disk.

#![forbid(unsafe_code)]

use std::{
   fs::{
      self,
      File,
      OpenOptions,
   },
   io::{
      self,
      Read,
      Write,
   },
   net::{
      IpAddr,
      SocketAddr,
      ToSocketAddrs,
   },
   path::{
      Path,
      PathBuf,
   },
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_common::PhencordPaths;

use crate::wasm_v2_io::attachment_fetch;

pub(super) const MAX_SAVE_BYTES: usize = 256 * 1024;
pub(super) const MAX_DOWNLOAD_ATTACHMENT_BYTES: u64 = 64 * 1024 * 1024;
pub(super) const MAX_SAFE_FILENAME_LEN: usize = 120;
pub(super) const MAX_UNIQUE_ATTEMPTS: usize = 100;
const CHUNK_BYTES: usize = 16 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(15);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

const ALLOWED_EXTENSIONS: &[&str] = &[
   "gif", "png", "jpg", "jpeg", "webp", "txt", "json", "mp3", "ogg", "wav", "mp4", "webm", "pdf",
   "zip",
];

static PART_SEQ: AtomicU64 = AtomicU64::new(1);

struct PartFileGuard {
   path: PathBuf,
}

impl PartFileGuard {
   fn new(path: PathBuf) -> Self {
      Self { path }
   }
}

impl Drop for PartFileGuard {
   fn drop(&mut self) {
      let _ = fs::remove_file(&self.path);
   }
}

fn is_windows_reserved_device_name(stem: &str) -> bool {
   let upper = stem.to_ascii_uppercase();
   if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
      return true;
   }
   let bytes = upper.as_bytes();
   bytes.len() == 4
      && (bytes.starts_with(b"COM") || bytes.starts_with(b"LPT"))
      && matches!(bytes[3], b'1'..=b'9')
}

/// Validates a basename strictly: `<= 120` B, `[A-Za-z0-9._-]`, no hidden
/// dotfiles, no `..`, no Windows DOS device names, and an allowlisted
/// extension. Returns `(stem, ext)`.
pub(super) fn validate_safe_download_filename(name: &str) -> Result<(&str, &str), String> {
   if name.is_empty() {
      return Err("download filename is empty".to_owned());
   }
   if name.len() > MAX_SAFE_FILENAME_LEN {
      return Err(format!(
         "download filename exceeds {MAX_SAFE_FILENAME_LEN} bytes"
      ));
   }
   if name == "." || name == ".." || name.contains("..") {
      return Err("download filename contains traversal sequence".to_owned());
   }
   if name.starts_with('.') || name.ends_with('.') {
      return Err("download filename must not start or end with '.'".to_owned());
   }
   if !name
      .bytes()
      .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
   {
      return Err("download filename contains disallowed characters".to_owned());
   }
   let Some((stem, ext)) = name.rsplit_once('.') else {
      return Err("download filename must have an allowed extension".to_owned());
   };
   if stem.is_empty() || ext.is_empty() {
      return Err("download filename stem or extension is empty".to_owned());
   }
   let first_seg = name.split('.').next().unwrap_or(name);
   if is_windows_reserved_device_name(first_seg) {
      return Err("download filename uses a reserved device name".to_owned());
   }
   let ext_lower = ext.to_ascii_lowercase();
   if !ALLOWED_EXTENSIONS.contains(&ext_lower.as_str()) {
      return Err(format!("disallowed download extension '.{ext_lower}'"));
   }
   Ok((stem, ext))
}

fn filename_candidate(stem: &str, ext: &str, attempt: usize) -> Result<String, String> {
   if attempt == 0 {
      return Ok(format!("{stem}.{ext}"));
   }
   let suffix = format!(" ({attempt})");
   let overhead = suffix.len() + 1 + ext.len();
   let max_stem = MAX_SAFE_FILENAME_LEN.saturating_sub(overhead);
   let end = stem.len().min(max_stem);
   let trimmed = stem[..end].trim_end_matches('.');
   if trimmed.is_empty() {
      return Err("download filename stem collapsed during deduplication".to_owned());
   }
   let first_seg = trimmed.split('.').next().unwrap_or(trimmed);
   if is_windows_reserved_device_name(first_seg) {
      return Err("download filename became a reserved device name".to_owned());
   }
   Ok(format!("{trimmed}{suffix}.{ext}"))
}

fn resolve_downloads_dir() -> Result<PathBuf, String> {
   #[cfg(unix)]
   let home = std::env::var_os("HOME").ok_or_else(|| "HOME is not set".to_owned())?;
   #[cfg(windows)]
   let home = std::env::var_os("USERPROFILE").ok_or_else(|| "USERPROFILE is not set".to_owned())?;
   #[cfg(not(any(unix, windows)))]
   return Err("downloads directory unsupported on this platform".to_owned());

   #[cfg(any(unix, windows))]
   {
      if home.is_empty() {
         return Err("home directory environment variable is empty".to_owned());
      }
      Ok(PathBuf::from(home).join("Downloads"))
   }
}

fn prepare_downloads_dir(dir: &Path) -> Result<(PathBuf, PhencordPaths), String> {
   fs::create_dir_all(dir).map_err(|e| {
      format!(
         "failed to create Downloads directory {}: {e}",
         dir.display()
      )
   })?;
   let canon = fs::canonicalize(dir)
      .map_err(|e| format!("failed to canonicalize Downloads directory: {e}"))?;
   let meta =
      fs::metadata(&canon).map_err(|e| format!("failed to stat Downloads directory: {e}"))?;
   if !meta.is_dir() {
      return Err("Downloads path is not a directory".to_owned());
   }
   let paths = PhencordPaths::from_root(canon.clone());
   Ok((canon, paths))
}

fn check_contained_no_symlink(
   paths: &PhencordPaths,
   canon_dir: &Path,
   name: &str,
) -> Result<PathBuf, String> {
   let raw_path = canon_dir.join(name);
   if let Ok(meta) = fs::symlink_metadata(&raw_path) {
      if meta.file_type().is_symlink() {
         return Err("refusing symlink target inside Downloads directory".to_owned());
      }
   }
   paths
      .resolve_contained(name)
      .ok_or_else(|| "download path escaped Downloads directory".to_owned())
}

pub(super) fn open_exclusive_file(path: &Path) -> io::Result<File> {
   let mut opts = OpenOptions::new();
   opts.write(true).create_new(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt;
      opts.mode(0o600);
   }
   opts.open(path)
}

fn create_part_file(
   canon_dir: &Path,
   paths: &PhencordPaths,
) -> Result<(File, PartFileGuard), String> {
   let pid = std::process::id();
   for _ in 0..MAX_UNIQUE_ATTEMPTS {
      let seq = PART_SEQ.fetch_add(1, Ordering::Relaxed);
      let part_name = format!(".phencord-{pid}-{seq}.part");
      let part_path = check_contained_no_symlink(paths, canon_dir, &part_name)?;
      match open_exclusive_file(&part_path) {
         Ok(file) => return Ok((file, PartFileGuard::new(part_path))),
         Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
         Err(e) => return Err(format!("failed to create temporary download file: {e}")),
      }
   }
   Err("failed to allocate unique temporary download file".to_owned())
}

fn commit_unique_hard_link(
   part_path: &Path,
   canon_dir: &Path,
   paths: &PhencordPaths,
   stem: &str,
   ext: &str,
) -> Result<PathBuf, String> {
   for attempt in 0..MAX_UNIQUE_ATTEMPTS {
      let candidate_name = filename_candidate(stem, ext, attempt)?;
      let target_path = check_contained_no_symlink(paths, canon_dir, &candidate_name)?;
      match fs::hard_link(part_path, &target_path) {
         Ok(()) => return Ok(target_path),
         Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
         Err(e) => return Err(format!("failed to commit download file: {e}")),
      }
   }
   Err(format!(
      "exhausted {MAX_UNIQUE_ATTEMPTS} unique filename attempts for '{stem}.{ext}'"
   ))
}

pub(super) fn save_bytes_to_downloads_in_dir(
   dir: &Path,
   filename: &str,
   bytes: &[u8],
) -> Result<PathBuf, String> {
   if bytes.len() > MAX_SAVE_BYTES {
      return Err(format!("payload exceeds {MAX_SAVE_BYTES} byte cap"));
   }
   let (stem, ext) = validate_safe_download_filename(filename)?;
   let (canon_dir, paths) = prepare_downloads_dir(dir)?;
   let (mut file, guard) = create_part_file(&canon_dir, &paths)?;
   file
      .write_all(bytes)
      .map_err(|e| format!("failed to write download file: {e}"))?;
   file
      .sync_all()
      .map_err(|e| format!("failed to sync download file: {e}"))?;
   drop(file);
   commit_unique_hard_link(&guard.path, &canon_dir, &paths, stem, ext)
}

/// Validates filename and size (`<= 256 KiB`), then writes `bytes` atomically
/// to a unique non-overwriting file in `~/Downloads` with mode `0o600` on Unix.
#[allow(dead_code)]
pub(crate) fn save_bytes_to_downloads(filename: &str, bytes: &[u8]) -> Result<PathBuf, String> {
   let dir = resolve_downloads_dir()?;
   save_bytes_to_downloads_in_dir(&dir, filename, bytes)
}

pub(super) fn is_valid_download_url(url: &str) -> bool {
   attachment_fetch::is_valid_attachment_url(url)
}

fn filename_from_url(url: &str) -> Result<String, String> {
   let without_frag = url.split('#').next().unwrap_or(url);
   let without_query = without_frag.split('?').next().unwrap_or(without_frag);
   let Some(after_scheme) = without_query.strip_prefix("https://") else {
      return Err("attachment URL must use https://".to_owned());
   };
   let Some((_, path)) = after_scheme.split_once('/') else {
      return Err("attachment URL has no path filename".to_owned());
   };
   let last = path.rsplit('/').next().unwrap_or("");
   validate_safe_download_filename(last)?;
   Ok(last.to_owned())
}

pub(super) fn is_blocked_download_ip(ip: IpAddr) -> bool {
   if attachment_fetch::is_blocked_ip(ip) {
      return true;
   }
   if let IpAddr::V6(v6) = ip {
      let segs = v6.segments();
      // Teredo (2001:0000::/32), doc (2001:0db8::/32), benchmarking
      // (2001:0002::/48), discard (0100::/64), ORCHIDv2 (2001:0020::/28).
      return (segs[0] == 0x2001 && segs[1] == 0x0000)
         || (segs[0] == 0x2001 && segs[1] == 0x0DB8)
         || (segs[0] == 0x2001 && segs[1] == 0x0002 && segs[2] == 0)
         || (segs[0..4] == [0x0100, 0, 0, 0])
         || (segs[0] == 0x2001 && (segs[1] & 0xFFF0) == 0x0020);
   }
   false
}

pub(super) fn filter_public_download_addrs(
   addrs: impl IntoIterator<Item = SocketAddr>,
) -> io::Result<Vec<SocketAddr>> {
   let resolved: Vec<SocketAddr> = addrs.into_iter().collect();
   if resolved.is_empty() {
      return Err(io::Error::new(
         io::ErrorKind::NotFound,
         "host resolved to no addresses",
      ));
   }
   if resolved
      .iter()
      .any(|addr| is_blocked_download_ip(addr.ip()))
   {
      return Err(io::Error::new(
         io::ErrorKind::PermissionDenied,
         "host resolved to a blocked IP address",
      ));
   }
   Ok(resolved)
}

fn resolve_public_download_addrs(netloc: &str) -> io::Result<Vec<SocketAddr>> {
   filter_public_download_addrs(netloc.to_socket_addrs()?)
}

fn build_download_agent_builder<R>(resolver: R) -> ureq::AgentBuilder
where
   R: Fn(&str) -> io::Result<Vec<SocketAddr>> + Send + Sync + 'static,
{
   ureq::AgentBuilder::new()
      .resolver(resolver)
      .https_only(true)
      .try_proxy_from_env(false)
      .timeout(DOWNLOAD_TIMEOUT)
      .timeout_connect(CONNECT_TIMEOUT)
      .timeout_read(READ_TIMEOUT)
      .timeout_write(WRITE_TIMEOUT)
      .redirects(0)
}

fn build_download_agent() -> ureq::Agent {
   build_download_agent_builder(resolve_public_download_addrs).build()
}

/// Builds the production download agent with a caller-supplied resolver for
/// unit tests so `.redirects(0)` and timeouts share a single definition.
#[cfg(test)]
pub(super) fn build_download_agent_with_resolver<R>(resolver: R) -> ureq::Agent
where
   R: Fn(&str) -> io::Result<Vec<SocketAddr>> + Send + Sync + 'static,
{
   build_download_agent_builder(resolver)
      .https_only(false)
      .build()
}

fn stream_bounded_to_file<R: Read>(
   mut reader: R,
   file: &mut File,
   max_bytes: u64,
   deadline: Instant,
) -> Result<u64, String> {
   let mut total = 0u64;
   let mut chunk = [0u8; CHUNK_BYTES];
   loop {
      if Instant::now() >= deadline {
         return Err("attachment download timed out".to_owned());
      }
      let n = match reader.read(&mut chunk) {
         Ok(0) => break,
         Ok(n) => n,
         Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
         Err(e) => return Err(format!("failed reading attachment stream: {e}")),
      };
      total = total
         .checked_add(n as u64)
         .ok_or_else(|| "attachment size overflow".to_owned())?;
      if total > max_bytes {
         return Err(format!("attachment exceeds {max_bytes} byte cap"));
      }
      file
         .write_all(&chunk[..n])
         .map_err(|e| format!("failed writing attachment chunk: {e}"))?;
   }
   file
      .flush()
      .map_err(|e| format!("failed flushing attachment file: {e}"))?;
   file
      .sync_all()
      .map_err(|e| format!("failed syncing attachment file: {e}"))?;
   Ok(total)
}

pub(super) fn save_attachment_with_agent(
   agent: &ureq::Agent,
   dir: &Path,
   url: &str,
   filename: &str,
   max_bytes: u64,
   deadline: Instant,
) -> Result<PathBuf, String> {
   let (stem, ext) = validate_safe_download_filename(filename)?;
   let (canon_dir, paths) = prepare_downloads_dir(dir)?;
   let resp = agent.get(url).call().map_err(|err| {
      match err {
         ureq::Error::Status(code, _) => format!("attachment download returned HTTP {code}"),
         ureq::Error::Transport(_) => "attachment download transport error".to_owned(),
      }
   })?;
   let status = resp.status();
   if !(200..300).contains(&status) {
      return Err(format!("attachment download returned HTTP {status}"));
   }
   if let Some(cl) = resp
      .header("Content-Length")
      .and_then(|v| v.trim().parse::<u64>().ok())
   {
      if cl > max_bytes {
         return Err(format!(
            "attachment Content-Length exceeds {max_bytes} bytes"
         ));
      }
   }
   let (mut file, guard) = create_part_file(&canon_dir, &paths)?;
   stream_bounded_to_file(resp.into_reader(), &mut file, max_bytes, deadline)?;
   drop(file);
   commit_unique_hard_link(&guard.path, &canon_dir, &paths, stem, ext)
}

/// Streams a validated Discord CDN URL (`cdn.discordapp.com` or
/// `media.discordapp.net`, `https://` port 443, `redirects(0)`, DNS SSRF
/// filtered, `<= 64 MiB`) directly to a `.part` file in `~/Downloads`, then
/// atomically links it to a unique non-overwriting filename.
#[allow(dead_code)]
pub(crate) fn save_attachment_to_downloads(
   url: &str,
   filename_hint: Option<&str>,
) -> Result<PathBuf, String> {
   if !is_valid_download_url(url) {
      return Err("disallowed attachment URL".to_owned());
   }
   let filename = match filename_hint {
      Some(hint) => {
         validate_safe_download_filename(hint)?;
         hint.to_owned()
      },
      None => filename_from_url(url)?,
   };
   let dir = resolve_downloads_dir()?;
   let agent = build_download_agent();
   save_attachment_with_agent(
      &agent,
      &dir,
      url,
      &filename,
      MAX_DOWNLOAD_ATTACHMENT_BYTES,
      Instant::now() + DOWNLOAD_TIMEOUT,
   )
}
