//! Hardened HTTP client, SSRF URL validation, filename sanitizers, and settings
//! bundle I/O.

use std::{
   fs::{
      self,
      OpenOptions,
   },
   io::{
      self,
      Read as _,
      Write as _,
   },
   net::{
      IpAddr,
      Ipv4Addr,
      Ipv6Addr,
      SocketAddr,
      ToSocketAddrs,
   },
   path::{
      Path,
      PathBuf,
   },
   sync::{
      PoisonError,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
   time::Duration,
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_updater::CURRENT_VERSION;
use serde::{
   Deserialize,
   Serialize,
};

use super::cache::{
   CONFIG_DIRTY,
   CONFIG_LOCK,
   cached_config,
   flush_pending_config_save,
   update_cached_config,
};

pub(super) const MAX_HTTP_BODY_BYTES: u64 = 2 * 1024 * 1024;
pub(super) const MAX_QUICKCSS_BYTES: usize = 2 * 1024 * 1024;
pub(super) const MAX_SETTINGS_IMPORT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ONLINE_THEMES: usize = 64;
const MAX_ONLINE_THEME_URL_LEN: usize = 2048;

static TMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

fn is_forbidden_ipv4(ip: Ipv4Addr) -> bool {
   let oct = ip.octets();
   let is_this_network = oct[0] == 0;
   let is_cgnat = oct[0] == 100 && (oct[1] & 0xC0) == 64;
   let is_reserved = oct[0] >= 240;
   is_this_network
      || ip.is_loopback()
      || ip.is_private()
      || ip.is_link_local()
      || ip.is_unspecified()
      || ip.is_broadcast()
      || ip.is_multicast()
      || is_cgnat
      || is_reserved
}

fn is_forbidden_ipv6(ip: Ipv6Addr) -> bool {
   if let Some(v4) = ip.to_ipv4_mapped() {
      return is_forbidden_ipv4(v4);
   }
   let seg = ip.segments();
   // Block deprecated IPv4-compatible `::/96` range (`::`, `::1`,
   // `::127.0.0.1`, etc.).
   let is_compat_v4 = seg[..6] == [0; 6];
   // Block NAT64 well-known prefix `64:ff9b::/96` when it embeds a forbidden
   // IPv4 address.
   if seg[..6] == [0x0064, 0xFF9B, 0, 0, 0, 0] {
      let embedded = Ipv4Addr::from((u32::from(seg[6]) << 16) | u32::from(seg[7]));
      if is_forbidden_ipv4(embedded) {
         return true;
      }
   }
   let is_unique_local = (seg[0] & 0xFE00) == 0xFC00;
   let is_link_local = (seg[0] & 0xFFC0) == 0xFE80;
   ip.is_loopback()
      || ip.is_unspecified()
      || ip.is_multicast()
      || is_compat_v4
      || is_unique_local
      || is_link_local
}

fn is_forbidden_ip(ip: IpAddr) -> bool {
   match ip {
      IpAddr::V4(v4) => is_forbidden_ipv4(v4),
      IpAddr::V6(v6) => is_forbidden_ipv6(v6),
   }
}

/// Validates every resolved socket address against SSRF IP blocks so callers
/// can hand the checked addresses directly to `ureq` without a second DNS
/// lookup (preventing DNS rebinding).
pub(super) fn filter_public_socket_addrs(
   addrs: impl IntoIterator<Item = SocketAddr>,
) -> io::Result<Vec<SocketAddr>> {
   let resolved: Vec<SocketAddr> = addrs.into_iter().collect();
   if resolved.is_empty() {
      return Err(io::Error::new(
         io::ErrorKind::NotFound,
         "host resolved to no addresses",
      ));
   }
   if resolved.iter().any(|addr| is_forbidden_ip(addr.ip())) {
      return Err(io::Error::new(
         io::ErrorKind::PermissionDenied,
         "host resolved to a private, loopback, or link-local IP address",
      ));
   }
   Ok(resolved)
}

fn resolve_public_socket_addrs(netloc: &str) -> io::Result<Vec<SocketAddr>> {
   let iter = netloc.to_socket_addrs()?;
   filter_public_socket_addrs(iter)
}

/// Validates that `url` is strictly `https://` and does not target loopback, link-local,
/// RFC1918 private, CGNAT, ULA, IPv4-mapped IPv6, single-label, or local host
/// literals.
pub(crate) fn validate_public_https_url(url: &str) -> Result<(), &'static str> {
   if url.is_empty() || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
      return Err("URL must be a valid https:// address");
   }
   let Some(rest) = url.strip_prefix("https://") else {
      return Err("URL must use https://");
   };
   let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
   if authority.is_empty() || authority.contains('@') {
      return Err("URL authority is invalid");
   }
   if let Some(after_bracket) = authority.strip_prefix('[') {
      let Some(end) = after_bracket.find(']') else {
         return Err("invalid IPv6 literal");
      };
      let host = &after_bracket[..end];
      let trailing = &after_bracket[end + 1..];
      if !trailing.is_empty()
         && !trailing
            .strip_prefix(':')
            .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
      {
         return Err("invalid port in URL");
      }
      let ip: Ipv6Addr = host.parse().map_err(|_| "invalid IPv6 address")?;
      if is_forbidden_ipv6(ip) {
         return Err("private or loopback IPv6 addresses are not allowed");
      }
      return Ok(());
   }

   let (host_raw, port_opt) = match authority.split_once(':') {
      Some((h, p)) => (h, Some(p)),
      None => (authority, None),
   };
   if let Some(p) = port_opt {
      if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
         return Err("invalid port in URL");
      }
   }
   let host = host_raw.trim_end_matches('.').to_ascii_lowercase();
   if host.is_empty()
      || host == "localhost"
      || host.ends_with(".localhost")
      || host.ends_with(".local")
      || host.ends_with(".internal")
   {
      return Err("localhost and local hosts are not allowed");
   }
   if let Ok(ip) = host.parse::<Ipv4Addr>() {
      if is_forbidden_ipv4(ip) {
         return Err("private, loopback, or link-local IP addresses are not allowed");
      }
      return Ok(());
   }
   if !host.contains('.') {
      return Err("single-label internal hostnames are not allowed");
   }
   // Reject obfuscated numeric/octal/hex IPv4 host forms (e.g. `2130706433`,
   // `0x7f000001`, `0177.0.0.1`).
   if host.split('.').all(|part| {
      !part.is_empty()
         && (part.bytes().all(|b| b.is_ascii_digit())
            || part
               .strip_prefix("0x")
               .is_some_and(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit())))
   }) {
      return Err("numeric host literals are not allowed");
   }
   Ok(())
}

pub(crate) fn hardened_http_agent_with_timeout(timeout: Duration) -> ureq::Agent {
   ureq::AgentBuilder::new()
      .resolver(resolve_public_socket_addrs)
      .timeout(timeout)
      .redirects(0)
      .build()
}

pub(super) fn hardened_http_agent() -> ureq::Agent {
   hardened_http_agent_with_timeout(Duration::from_secs(10))
}

pub(super) fn read_response_capped(resp: ureq::Response, max_bytes: u64) -> Result<String, String> {
   let mut buf = Vec::new();
   resp
      .into_reader()
      .take(max_bytes.saturating_add(1))
      .read_to_end(&mut buf)
      .map_err(|e| e.to_string())?;
   if buf.len() as u64 > max_bytes {
      return Err(format!(
         "response exceeds {} MiB limit",
         max_bytes / (1024 * 1024)
      ));
   }
   String::from_utf8(buf).map_err(|e| format!("response is not valid UTF-8: {e}"))
}

pub(super) fn sanitize_online_theme_filename(url: &str, idx: usize) -> String {
   let raw_seg = url
      .split(['?', '#'])
      .next()
      .unwrap_or("")
      .rsplit('/')
      .next()
      .unwrap_or("");
   let cleaned: String = raw_seg
      .chars()
      .map(|c| {
         if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
            c
         } else {
            '_'
         }
      })
      .collect();
   let trimmed = cleaned.trim_start_matches('.');
   if trimmed.is_empty() || trimmed == "theme.css" {
      format!("online-{idx}.theme.css")
   } else if trimmed.ends_with(".theme.css") {
      trimmed.to_owned()
   } else {
      format!("{trimmed}.theme.css")
   }
}

pub(super) fn sanitize_dialog_filename(default_name: &str) -> String {
   let cleaned: String = default_name
      .chars()
      .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
      .collect();
   let trimmed = cleaned.trim_start_matches('.');
   if trimmed.is_empty() {
      "phencord-settings.json".to_owned()
   } else {
      trimmed.to_owned()
   }
}

pub(super) fn reject_symlink_or_non_file(path: &Path) -> Result<(), String> {
   match fs::symlink_metadata(path) {
      Ok(meta) => {
         if meta.file_type().is_symlink() {
            return Err(format!("refusing symlink path: {}", path.display()));
         }
         if !meta.file_type().is_file() {
            return Err(format!("path is not a regular file: {}", path.display()));
         }
         Ok(())
      },
      Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
      Err(e) => Err(e.to_string()),
   }
}

pub(super) fn read_file_bounded(path: &Path, max_bytes: u64) -> Result<String, String> {
   let pre_meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
   if pre_meta.file_type().is_symlink() {
      return Err(format!("refusing symlink path: {}", path.display()));
   }
   if !pre_meta.file_type().is_file() {
      return Err(format!("path is not a regular file: {}", path.display()));
   }
   let mut opts = OpenOptions::new();
   opts.read(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt as _;
      opts.custom_flags(libc::O_NOFOLLOW);
   }
   let file = opts.open(path).map_err(|e| e.to_string())?;
   let meta = file.metadata().map_err(|e| e.to_string())?;
   if !meta.is_file() {
      return Err(format!("path is not a regular file: {}", path.display()));
   }
   if meta.len() > max_bytes {
      return Err(format!(
         "file exceeds {} MiB limit ({} bytes)",
         max_bytes / (1024 * 1024),
         meta.len()
      ));
   }
   let mut buf = Vec::with_capacity(meta.len().min(256 * 1024) as usize);
   file
      .take(max_bytes.saturating_add(1))
      .read_to_end(&mut buf)
      .map_err(|e| e.to_string())?;
   if buf.len() as u64 > max_bytes {
      return Err(format!(
         "file exceeds {} MiB limit",
         max_bytes / (1024 * 1024)
      ));
   }
   String::from_utf8(buf).map_err(|e| format!("file is not valid UTF-8: {e}"))
}

pub(super) fn write_file_atomic_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
   reject_symlink_or_non_file(path)?;
   let file_name = path
      .file_name()
      .map(|n| n.to_string_lossy())
      .unwrap_or_default();
   if file_name.is_empty() {
      return Err(format!("invalid destination path: {}", path.display()));
   }
   let parent_dir = path.parent().filter(|p| !p.as_os_str().is_empty());
   let pid = std::process::id();
   let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
   let tmp_name = format!(".{file_name}.{pid}.{seq}.tmp");
   let tmp = match parent_dir {
      Some(parent) => parent.join(tmp_name),
      None => PathBuf::from(tmp_name),
   };

   let write_res = (|| -> io::Result<()> {
      let mut opts = OpenOptions::new();
      opts.write(true).create_new(true);
      #[cfg(unix)]
      {
         use std::os::unix::fs::OpenOptionsExt as _;
         opts.mode(0o600);
      }
      let mut file = opts.open(&tmp)?;
      file.write_all(bytes)?;
      file.sync_all()?;
      #[cfg(unix)]
      {
         use std::os::unix::fs::PermissionsExt as _;
         fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
      }
      Ok(())
   })();
   if let Err(err) = write_res {
      let _ = fs::remove_file(&tmp);
      return Err(err.to_string());
   }

   // Re-check before rename so a concurrent symlink swap is rejected.
   if let Err(err) = reject_symlink_or_non_file(path) {
      let _ = fs::remove_file(&tmp);
      return Err(err);
   }

   #[cfg(unix)]
   {
      if let Err(err) = fs::rename(&tmp, path) {
         let _ = fs::remove_file(&tmp);
         return Err(err.to_string());
      }
   }
   #[cfg(windows)]
   {
      if path.exists() {
         let bak_name = format!(".{file_name}.{pid}.{seq}.bak");
         let backup = match parent_dir {
            Some(parent) => parent.join(bak_name),
            None => PathBuf::from(bak_name),
         };
         if let Err(err) = fs::rename(path, &backup) {
            let _ = fs::remove_file(&tmp);
            return Err(err.to_string());
         }
         if let Err(err) = fs::rename(&tmp, path) {
            let _ = fs::rename(&backup, path);
            let _ = fs::remove_file(&tmp);
            return Err(err.to_string());
         }
         let _ = fs::remove_file(&backup);
      } else if let Err(err) = fs::rename(&tmp, path) {
         let _ = fs::remove_file(&tmp);
         return Err(err.to_string());
      }
   }
   Ok(())
}

/// Strips a single leading `@dark` or `@light` prefix only when followed by
/// ASCII whitespace, rejecting malformed prefixes such as `@darkhttps://...` or
/// `@dark@dark`.
pub(super) fn strip_online_theme_mode_prefix(entry: &str) -> (Option<bool>, &str) {
   let trimmed = entry.trim();
   for (prefix, is_dark) in [("@dark", true), ("@light", false)] {
      if let Some(rest) = trimmed.strip_prefix(prefix) {
         if rest.bytes().next().is_some_and(|b| b.is_ascii_whitespace()) {
            return (Some(is_dark), rest.trim_start());
         }
         return (Some(is_dark), "");
      }
   }
   (None, trimmed)
}

fn is_valid_online_theme_entry(raw: &str) -> bool {
   let trimmed = raw.trim();
   if trimmed.is_empty()
      || trimmed.len() > MAX_ONLINE_THEME_URL_LEN
      || trimmed.chars().any(char::is_control)
   {
      return false;
   }
   let (_, url) = strip_online_theme_mode_prefix(trimmed);
   validate_public_https_url(url).is_ok()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct SettingsBundle {
   pub(super) version:          String,
   pub(super) exported_at_unix: u64,
   pub(super) config:           PhencordConfig,
   #[serde(default, skip_serializing_if = "Option::is_none")]
   pub(super) quickcss:         Option<String>,
}

pub(super) fn build_settings_bundle(paths: &PhencordPaths) -> SettingsBundle {
   flush_pending_config_save();
   let config = (*cached_config(paths)).clone();
   let quickcss =
      read_file_bounded(&paths.root.join("quickcss.css"), MAX_QUICKCSS_BYTES as u64).ok();
   let exported_at_unix = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .map(|d| d.as_secs())
      .unwrap_or(0);
   SettingsBundle {
      version: CURRENT_VERSION.to_owned(),
      exported_at_unix,
      config,
      quickcss,
   }
}

fn sanitize_imported_config(
   paths: &PhencordPaths,
   local: &PhencordConfig,
   mut imported: PhencordConfig,
) -> PhencordConfig {
   // Preserve local-only security-critical and host-build state so untrusted
   // imports cannot hijack the updater repository, safe mode, or local Phoenix
   // tracking.
   imported.updates.github_repo = local.updates.github_repo.clone();
   imported.updates.last_phoenix_sha = local.updates.last_phoenix_sha.clone();
   imported.updates.dismissed_phoenix_sha = local.updates.dismissed_phoenix_sha.clone();
   imported.updates.dismissed_phoenix_version = local.updates.dismissed_phoenix_version.clone();
   imported.safe_mode = local.safe_mode;
   imported.holiday = phencord_common::holiday::Holiday {
      year: local.holiday.year,
      ..Default::default()
   };

   // Require `backdrop.image` to stay strictly contained inside Phencord's root
   // directory.
   if let Some(ref img) = imported.backdrop.image {
      let trimmed = img.trim();
      if trimmed.is_empty() || paths.resolve_contained(trimmed).is_none() {
         imported.backdrop.image = None;
         imported.backdrop.enabled = false;
      } else {
         imported.backdrop.image = Some(trimmed.to_owned());
      }
   }

   imported.sanitize();
   imported.online_themes = imported
      .online_themes
      .into_iter()
      .map(|u| u.trim().to_owned())
      .filter(|u| is_valid_online_theme_entry(u))
      .take(MAX_ONLINE_THEMES)
      .collect();
   imported
}

pub(super) fn apply_settings_json(paths: &PhencordPaths, raw: &str) -> Result<(), String> {
   let raw_val: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
   let (imported_cfg, imported_quickcss) =
      match serde_json::from_value::<SettingsBundle>(raw_val.clone()) {
         Ok(bundle) => {
            let mut cfg = bundle.config;
            if let Some(cfg_val) = raw_val.get("config") {
               cfg.migrate_legacy_from_json(cfg_val);
            }
            (cfg, bundle.quickcss)
         },
         Err(_) => {
            let mut cfg = serde_json::from_value::<PhencordConfig>(raw_val.clone())
               .map_err(|e| e.to_string())?;
            cfg.migrate_legacy_from_json(&raw_val);
            (cfg, None)
         },
      };

   let qcss_path = paths.root.join("quickcss.css");
   if let Some(ref qcss) = imported_quickcss {
      if qcss.len() > MAX_QUICKCSS_BYTES {
         return Err(format!(
            "quickcss exceeds {} MiB limit",
            MAX_QUICKCSS_BYTES / (1024 * 1024)
         ));
      }
      reject_symlink_or_non_file(&qcss_path)?;
   }

   let active_theme = {
      let _guard = CONFIG_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      let local = PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default();
      let had_open_holiday = local.is_holiday_open();
      let sanitized = sanitize_imported_config(paths, &local, imported_cfg);
      CONFIG_DIRTY.store(false, Ordering::Release);
      let prev_write = crate::mark_self_config_write(&sanitized);
      if let Err(e) = sanitized.save(&paths.config_file) {
         crate::restore_self_config_write(prev_write);
         return Err(e.to_string());
      }
      if had_open_holiday {
         crate::holiday::withdraw();
      }
      update_cached_config(&sanitized);
      super::cache::set_cached_config_gen(crate::wasm_bridge::next_config_gen());
      if let Some(qcss) = imported_quickcss {
         if let Err(e) = write_file_atomic_private(&qcss_path, qcss.as_bytes()) {
            log::error!("settings import: failed to write quickcss.css: {e}");
            return Err(format!("failed to write quickcss.css: {e}"));
         }
      }
      sanitized.active_theme
   };

   if let Some(theme) = active_theme.as_deref() {
      if let Err(e) = crate::gallery::unpack(paths, theme) {
         log::warn!("settings import: failed to unpack built-in theme {theme}: {e:#}");
      }
   }

   #[cfg(not(test))]
   crate::apply_all_user_config(paths);
   #[cfg(test)]
   super::cache::invalidate_ui_caches();
   Ok(())
}

#[cfg(test)]
mod tests {
   use phencord_common::{
      BackdropConfig,
      holiday::{
         Before,
         Holiday,
      },
   };

   use super::*;

   #[test]
   fn apply_settings_json_ignores_imported_holiday_and_clears_open_local_question() {
      let dir = std::env::temp_dir().join(format!(
         "phencord-import-holiday-test-{}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&dir);
      let paths = PhencordPaths::from_root(dir.clone());
      paths.ensure_dirs().unwrap();

      // 1. Fresh local config (holiday year 0) must not adopt foreign holiday
      //    year or `before` from an imported settings bundle.
      let foreign = PhencordConfig {
         active_theme: Some("midnight.theme.css".to_owned()),
         holiday: Holiday {
            year:   2027,
            before: Some(Before {
               theme:    Some("foreign-old.theme.css".to_owned()),
               backdrop: BackdropConfig {
                  enabled: true,
                  image: Some("backgrounds/foreign.png".to_owned()),
                  ..BackdropConfig::default()
               },
            }),
            after:  Some(Before::default()),
         },
         ..PhencordConfig::default()
      };
      let bundle = SettingsBundle {
         version:          "0.3.9".to_owned(),
         exported_at_unix: 1,
         config:           foreign.clone(),
         quickcss:         None,
      };
      apply_settings_json(&paths, &serde_json::to_string(&bundle).unwrap()).unwrap();
      let saved = PhencordConfig::load_or_default(&paths.config_file).unwrap();
      assert_eq!(saved.holiday, Holiday::default());
      assert_eq!(saved.active_theme.as_deref(), Some("midnight.theme.css"));

      // 2. Existing local holiday year is kept, while an open local `before` is
      //    cleared so the next start does not revert the imported look.
      let mut local = saved;
      local.holiday = Holiday {
         year:   2027,
         before: Some(Before {
            theme:    Some("old.theme.css".to_owned()),
            backdrop: BackdropConfig::default(),
         }),
         after:  Some(Before::default()),
      };
      local.save(&paths.config_file).unwrap();

      let import2 = PhencordConfig {
         active_theme: Some("gruvbox-dark.theme.css".to_owned()),
         holiday: Holiday {
            year:   2030,
            before: Some(Before {
               theme:    Some("other.theme.css".to_owned()),
               backdrop: BackdropConfig::default(),
            }),
            after:  None,
         },
         ..PhencordConfig::default()
      };
      apply_settings_json(&paths, &serde_json::to_string(&import2).unwrap()).unwrap();
      let saved2 = PhencordConfig::load_or_default(&paths.config_file).unwrap();
      assert_eq!(saved2.holiday, Holiday {
         year: 2027,
         ..Holiday::default()
      });
      assert_eq!(
         saved2.active_theme.as_deref(),
         Some("gruvbox-dark.theme.css")
      );

      // Also verify ChooseWallpaperImage ends an open holiday question.
      let mut cfg_wp = PhencordConfig::default();
      cfg_wp.start_in_holidays(Some(2027), "new-year.theme.css");
      assert!(cfg_wp.is_holiday_open());
      super::super::dispatch::apply_chosen_wallpaper(&mut cfg_wp, "backgrounds/cat.png".to_owned());
      assert!(!cfg_wp.is_holiday_open());
      assert!(cfg_wp.backdrop.enabled);
      assert_eq!(
         cfg_wp.backdrop.image.as_deref(),
         Some("backgrounds/cat.png")
      );

      let _ = fs::remove_dir_all(&dir);
   }

   #[test]
   fn apply_settings_json_unpacks_missing_built_in_theme_files() {
      let dir = std::env::temp_dir().join(format!(
         "phencord-import-builtin-theme-test-{}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&dir);
      let paths = PhencordPaths::from_root(dir.clone());
      paths.ensure_dirs().unwrap();

      let imported = PhencordConfig {
         active_theme: Some("northern-lights.theme.css".to_owned()),
         ..PhencordConfig::default()
      };
      let bundle = SettingsBundle {
         version:          "0.3.9".to_owned(),
         exported_at_unix: 1,
         config:           imported,
         quickcss:         None,
      };

      assert!(!paths.themes_dir.join("northern-lights.theme.css").exists());
      assert!(!paths.backgrounds_dir.join("northern-lights.webp").exists());

      apply_settings_json(&paths, &serde_json::to_string(&bundle).unwrap()).unwrap();

      assert!(
         paths.themes_dir.join("northern-lights.theme.css").is_file(),
         "imported built-in theme css must be unpacked onto disk"
      );
      assert!(
         paths.backgrounds_dir.join("northern-lights.webp").is_file(),
         "imported built-in theme wallpaper must be unpacked onto disk"
      );

      // Importing a non-built-in theme succeeds without creating files.
      let custom = PhencordConfig {
         active_theme: Some("user-custom-only.theme.css".to_owned()),
         ..PhencordConfig::default()
      };
      apply_settings_json(&paths, &serde_json::to_string(&custom).unwrap()).unwrap();
      assert!(!paths.themes_dir.join("user-custom-only.theme.css").exists());

      let _ = fs::remove_dir_all(&dir);
   }
}
