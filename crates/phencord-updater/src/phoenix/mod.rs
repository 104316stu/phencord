#[cfg(feature = "phoenix-download")] mod extract;
#[cfg(all(test, feature = "phoenix-download"))]
mod extract_tests;
#[cfg(feature = "phoenix-download")] mod fs_copy;
#[cfg(all(feature = "phoenix-download", target_os = "macos"))]
mod macos_install;
#[cfg(feature = "phoenix-download")] mod paths;
#[cfg(all(test, feature = "phoenix-download"))] mod tests;

#[cfg(feature = "phoenix-download")]
use std::path::{
   Path,
   PathBuf,
};
#[cfg(feature = "phoenix-download")]
use std::sync::atomic::{
   AtomicU64,
   Ordering,
};
use std::{
   io::Read,
   time::Duration,
};

use anyhow::{
   Context,
   Result,
   bail,
};
#[cfg(feature = "phoenix-download")]
use extract::verify_extract_and_swap_from_reader_with_progress;
#[cfg(feature = "phoenix-download")]
pub use fs_copy::{
   copy_dir_recursive,
   is_cross_device,
};
#[cfg(all(feature = "phoenix-download", target_os = "macos"))]
pub use macos_install::find_staged_macos_app_bundle;
use phencord_common::discord::DISCORD_CHANNEL;
use serde::{
   Deserialize,
   Serialize,
};

const MAX_MANIFEST_JSON_BYTES: u64 = 1024 * 1024;
pub(super) const MAX_COMPRESSED_BYTES: u64 = 512 * 1024 * 1024;
#[cfg(feature = "phoenix-download")]
pub(super) const MAX_DECOMPRESSED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
#[cfg(feature = "phoenix-download")]
pub(super) const MAX_ARCHIVE_ENTRIES: usize = 100_000;
const MAX_REDIRECT_HOPS: usize = 5;

#[cfg(feature = "phoenix-download")]
static UNIQUE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoenixManifest {
   pub version:  String,
   pub platform: String,
   pub arch:     String,
   pub url:      String,
   pub sha256:   String,
   pub size:     u64,
}

#[derive(Deserialize)]
struct ManifestResponse {
   full: FullPackage,
}

#[derive(Deserialize)]
struct FullPackage {
   host_version:   Vec<u64>,
   package_sha256: String,
   package_size:   u64,
   url:            String,
}

pub fn current_discord_platform() -> &'static str {
   #[cfg(target_os = "macos")]
   {
      "osx"
   }
   #[cfg(target_os = "windows")]
   {
      "win"
   }
   #[cfg(all(unix, not(target_os = "macos")))]
   {
      "linux"
   }
}

pub fn current_discord_arch() -> &'static str {
   #[cfg(target_arch = "aarch64")]
   {
      "arm64"
   }
   #[cfg(target_arch = "x86_64")]
   {
      "x64"
   }
}

pub fn validate_platform_arch(platform: &str, arch: &str) -> Result<()> {
   if !matches!(platform, "osx" | "win" | "linux") {
      bail!("unsupported Discord Phoenix platform: {platform:?}");
   }
   if !matches!(arch, "arm64" | "x64") {
      bail!("unsupported Discord Phoenix arch: {arch:?}");
   }
   Ok(())
}

/// Normalizes and validates a Discord Phoenix release channel (`development`,
/// `stable`, `ptb`, `canary`).
pub fn validate_discord_channel(channel: &str) -> Result<&'static str> {
   match channel.trim().to_ascii_lowercase().as_str() {
      "development" | "dev" => Ok("development"),
      "stable" => Ok("stable"),
      "ptb" => Ok("ptb"),
      "canary" => Ok("canary"),
      other => bail!("unsupported Discord Phoenix channel: {other:?}"),
   }
}

fn is_valid_rfc_label(label: &str) -> bool {
   let bytes = label.as_bytes();
   !bytes.is_empty()
      && bytes.len() <= 63
      && bytes[0].is_ascii_alphanumeric()
      && bytes[bytes.len() - 1].is_ascii_alphanumeric()
      && bytes
         .iter()
         .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_discord_distro_host(host: &str) -> bool {
   if host == "dl.discordapp.net" {
      return true;
   }
   if let Some(sub) = host.strip_suffix(".discordapp.net") {
      if let Some(suffix) = sub.strip_prefix("dl-") {
         return is_valid_rfc_label(suffix);
      }
      if let Some(channel) = sub.strip_suffix(".dl2") {
         return is_valid_rfc_label(channel);
      }
   }
   false
}

fn validate_discord_url_with_policy(url: &str, allow_updates_host: bool) -> Result<()> {
   if url.is_empty() || url.bytes().any(|b| !(0x21..=0x7E).contains(&b)) {
      bail!("invalid Discord download URL: contains whitespace, control, or non-ASCII bytes");
   }
   let Some(rest) = url.strip_prefix("https://") else {
      bail!("Discord download URL must use https://: {url}");
   };
   let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
   let authority = &rest[..host_end];
   let tail = &rest[host_end..];
   if authority.is_empty() || authority.contains('@') || authority.contains(':') {
      bail!("invalid Discord download URL authority: {url}");
   }
   if !tail.starts_with('/') {
      bail!("Discord download URL must include a path: {url}");
   }
   if tail.contains('#') {
      bail!("Discord download URL must not contain a fragment: {url}");
   }
   let host = authority.to_ascii_lowercase();
   if host.len() > 253 || !host.split('.').all(is_valid_rfc_label) {
      bail!("malformed host in Discord download URL: {url}");
   }
   let valid_host =
      is_discord_distro_host(&host) || (allow_updates_host && host == "updates.discord.com");
   if !valid_host {
      bail!("unexpected Discord CDN host '{host}' in URL: {url}");
   }
   Ok(())
}

/// Validates that `url` is an `https://` URL on Discord's manifest or official distribution CDNs.
pub fn validate_discord_cdn_url(url: &str) -> Result<()> {
   validate_discord_url_with_policy(url, true)
}

/// Validates that `url` is an `https://` URL strictly on Discord's official distribution CDNs
/// (`dl.discordapp.net`, `dl-*.discordapp.net`, or
/// `<channel>.dl2.discordapp.net`).
pub fn validate_discord_distro_cdn_url(url: &str) -> Result<()> {
   validate_discord_url_with_policy(url, false)
}

/// Validates that `hex` is a 64-character ASCII hex SHA-256 digest and returns
/// it lowercased.
pub fn validate_sha256_hex(hex: &str) -> Result<String> {
   let trimmed = hex.trim();
   if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
      bail!("malformed SHA-256 hex digest in manifest");
   }
   Ok(trimmed.to_ascii_lowercase())
}

/// Validates explicit pinned-archive parameters and constructs a
/// `PhoenixManifest` without querying the `latest` endpoint. Enforces Discord
/// CDN host allowlist, `.../full.distro` path with no query/fragment, 64-hex
/// SHA-256, and `1..=MAX_COMPRESSED_BYTES` archive size.
pub fn build_pinned_manifest(
   version: &str,
   platform: &str,
   arch: &str,
   url: &str,
   sha256: &str,
   size: u64,
) -> Result<PhoenixManifest> {
   validate_platform_arch(platform, arch)?;
   validate_discord_distro_cdn_url(url)?;
   if url.contains(['?', '#']) || !url.ends_with("/full.distro") {
      bail!("unexpected pinned Discord download URL path (expected .../full.distro): {url}");
   }
   let norm_sha = validate_sha256_hex(sha256)?;
   if size == 0 || size > MAX_COMPRESSED_BYTES {
      bail!("pinned archive size {size} must be between 1 and {MAX_COMPRESSED_BYTES} bytes");
   }
   let norm_ver = if version.is_empty() {
      "pinned".to_owned()
   } else if version.len() > 64
      || !version
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
   {
      bail!("invalid pinned version string: {version:?}");
   } else {
      version.to_owned()
   };

   Ok(PhoenixManifest {
      version: norm_ver,
      platform: platform.to_owned(),
      arch: arch.to_owned(),
      url: url.to_owned(),
      sha256: norm_sha,
      size,
   })
}

#[cfg(feature = "phoenix-download")]
pub(super) fn unique_tag() -> String {
   let seq = UNIQUE_COUNTER.fetch_add(1, Ordering::Relaxed);
   format!("{}-{seq}", std::process::id())
}

fn fetch_with_verified_redirects(
   agent: &ureq::Agent,
   initial_url: &str,
   allow_updates_host: bool,
) -> Result<ureq::Response> {
   let mut current_url = initial_url.to_owned();
   for _ in 0..=MAX_REDIRECT_HOPS {
      validate_discord_url_with_policy(&current_url, allow_updates_host)?;
      let resp = agent
         .get(&current_url)
         .call()
         .with_context(|| format!("failed to request {current_url}"))?;
      let status = resp.status();
      if (200..300).contains(&status) {
         return Ok(resp);
      }
      if matches!(status, 301 | 302 | 303 | 307 | 308) {
         let location = resp
            .header("Location")
            .context("redirect response missing Location header")?;
         validate_discord_url_with_policy(location, allow_updates_host)?;
         current_url = location.to_owned();
         continue;
      }
      bail!("unexpected HTTP status {status} from {current_url}");
   }
   bail!("too many redirects while downloading from Discord CDN");
}

fn friendly_system_name(platform: &str, arch: &str) -> String {
   let os = match platform {
      "osx" => "macOS",
      "win" => "Windows",
      "linux" => "Linux",
      other => other,
   };
   let cpu = match arch {
      "arm64" => "ARM64",
      "x64" => "x64",
      other => other,
   };
   format!("{os} {cpu}")
}

fn friendly_channel_name(channel: &str) -> &str {
   match channel {
      "stable" => "Stable",
      "development" => "Development",
      "ptb" => "PTB",
      "canary" => "Canary",
      other => other,
   }
}

/// Turns a missing-target Discord manifest HTTP error (404 on any target, or
/// 500 on Linux ARM64 where Discord has no Stable build) into a plain-English
/// message rather than a raw "Internal Server Error".
pub(super) fn map_manifest_fetch_error(
   err: anyhow::Error,
   platform: &str,
   arch: &str,
   channel: &str,
) -> anyhow::Error {
   let status = err.downcast_ref::<ureq::Error>().and_then(|e| {
      match e {
         ureq::Error::Status(code, _) => Some(*code),
         ureq::Error::Transport(_) => None,
      }
   });
   let is_missing_build =
      status == Some(404) || (status == Some(500) && platform == "linux" && arch == "arm64");
   if is_missing_build {
      return anyhow::anyhow!(
         "Discord does not have a {} build of Discord Phoenix for {} yet.",
         friendly_channel_name(channel),
         friendly_system_name(platform, arch),
      );
   }
   err.context("failed to fetch Discord Phoenix manifest")
}

/// Queries Discord's official Phoenix manifest endpoint for a specific channel
/// and validates the URL.
pub fn fetch_phoenix_manifest_for_channel(
   platform: &str,
   arch: &str,
   channel: &str,
) -> Result<PhoenixManifest> {
   validate_platform_arch(platform, arch)?;
   let norm_channel = validate_discord_channel(channel)?;

   let url = format!(
      "https://updates.discord.com/distributions/phoenix/manifests/latest?platform={platform}&arch={arch}&channel={norm_channel}"
   );
   let agent = ureq::AgentBuilder::new()
      .timeout_connect(Duration::from_secs(10))
      .timeout_read(Duration::from_secs(10))
      .redirects(0)
      .user_agent(concat!("Phencord/", env!("CARGO_PKG_VERSION")))
      .build();

   let resp = fetch_with_verified_redirects(&agent, &url, true)
      .map_err(|err| map_manifest_fetch_error(err, platform, arch, norm_channel))?;

   let limited = resp.into_reader().take(MAX_MANIFEST_JSON_BYTES);
   let resp: ManifestResponse =
      serde_json::from_reader(limited).context("invalid JSON in Discord Phoenix manifest")?;

   let full = resp.full;
   if full.host_version.is_empty()
      || full.package_size == 0
      || full.package_size > MAX_COMPRESSED_BYTES
   {
      bail!("malformed full package metadata in Discord Phoenix manifest");
   }
   let sha256 = validate_sha256_hex(&full.package_sha256)?;
   validate_discord_distro_cdn_url(&full.url)?;
   if !full.url.ends_with("/full.distro") {
      bail!("unexpected Discord download URL path: {}", full.url);
   }

   let version = full
      .host_version
      .iter()
      .map(|n| n.to_string())
      .collect::<Vec<_>>()
      .join(".");

   Ok(PhoenixManifest {
      version,
      platform: platform.to_owned(),
      arch: arch.to_owned(),
      url: full.url,
      sha256,
      size: full.package_size,
   })
}

pub(super) fn fetch_phoenix_manifest_with<T>(
   platform: &str,
   arch: &str,
   fetch: impl FnOnce(&str, &str, &str) -> Result<T>,
) -> Result<T> {
   fetch(platform, arch, DISCORD_CHANNEL)
}

/// Queries Discord's official Phoenix manifest endpoint for the supported
/// channel (`DISCORD_CHANNEL`) and validates the URL.
pub fn fetch_phoenix_manifest(platform: &str, arch: &str) -> Result<PhoenixManifest> {
   fetch_phoenix_manifest_with(platform, arch, fetch_phoenix_manifest_for_channel)
}

/// Downloads Discord's official brotli-compressed `full.distro`, verifies exact
/// `SHA-256` strictly before decompressing, and extracts into `dest_dir` safely
/// via backup swap, invoking `on_progress(downloaded, expected_total)` while
/// streaming.
#[cfg(feature = "phoenix-download")]
pub fn download_and_extract_phoenix_with_progress<F>(
   manifest: &PhoenixManifest,
   dest_dir: &Path,
   on_progress: F,
) -> Result<PathBuf>
where
   F: FnMut(u64, Option<u64>),
{
   download_and_extract(manifest, dest_dir, on_progress, || Ok(()))
}

#[cfg(feature = "phoenix-download")]
fn download_and_extract(
   manifest: &PhoenixManifest,
   dest_dir: &Path,
   mut on_progress: impl FnMut(u64, Option<u64>),
   before_swap: impl FnOnce() -> Result<()>,
) -> Result<PathBuf> {
   validate_platform_arch(&manifest.platform, &manifest.arch)?;
   validate_discord_distro_cdn_url(&manifest.url)?;
   let expected_sha = validate_sha256_hex(&manifest.sha256)?;
   if manifest.size > MAX_COMPRESSED_BYTES {
      bail!(
         "manifest package_size {} exceeds maximum allowed {} bytes",
         manifest.size,
         MAX_COMPRESSED_BYTES
      );
   }

   let agent = ureq::AgentBuilder::new()
      .timeout_connect(Duration::from_secs(15))
      .timeout_read(Duration::from_secs(60))
      .redirects(0)
      .user_agent(concat!("Phencord/", env!("CARGO_PKG_VERSION")))
      .build();

   let resp = fetch_with_verified_redirects(&agent, &manifest.url, false)
      .with_context(|| format!("failed to download {}", manifest.url))?;

   verify_extract_and_swap_from_reader_with_progress(
      resp.into_reader(),
      &expected_sha,
      manifest.size,
      dest_dir,
      MAX_COMPRESSED_BYTES,
      MAX_DECOMPRESSED_BYTES,
      MAX_ARCHIVE_ENTRIES,
      &mut on_progress,
      before_swap,
   )
}

/// Downloads Discord's official brotli-compressed `full.distro`, verifies exact
/// `SHA-256` strictly before decompressing, and extracts into `dest_dir` safely
/// via backup swap.
#[cfg(feature = "phoenix-download")]
pub fn download_and_extract_phoenix(
   manifest: &PhoenixManifest,
   dest_dir: &Path,
) -> Result<PathBuf> {
   download_and_extract_phoenix_with_progress(manifest, dest_dir, |_, _| {})
}

/// Downloads Discord's official `full.distro`, verifies exact `SHA-256`, and
/// installs it into the platform's default location. On macOS, installs the
/// extracted `.app` bundle into `/Applications` (falling back to
/// `~/Applications`, then `managed_dir`); on Windows and Linux, extracts
/// directly into `managed_dir`.
#[cfg(feature = "phoenix-download")]
pub fn download_and_install_phoenix(
   manifest: &PhoenixManifest,
   managed_dir: &Path,
) -> Result<PathBuf> {
   download_and_install_phoenix_with_progress(manifest, managed_dir, |_, _| {}, || Ok(()))
}

/// [`download_and_install_phoenix`] that also calls
/// `on_progress(downloaded, expected_total)` while streaming, and `before_swap`
/// when the new build is complete and is about to take the place of the old
/// one. An error from there leaves the old one as it is.
#[cfg(feature = "phoenix-download")]
pub fn download_and_install_phoenix_with_progress(
   manifest: &PhoenixManifest,
   managed_dir: &Path,
   on_progress: impl FnMut(u64, Option<u64>),
   before_swap: impl FnOnce() -> Result<()>,
) -> Result<PathBuf> {
   #[cfg(target_os = "macos")]
   {
      macos_install::download_and_install_macos(manifest, managed_dir, on_progress, before_swap)
   }
   #[cfg(not(target_os = "macos"))]
   {
      download_and_extract(manifest, managed_dir, on_progress, before_swap)
   }
}
