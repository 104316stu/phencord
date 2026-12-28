//! Cross-platform detection of the running Discord Phoenix version and release
//! channel.
#![forbid(unsafe_code)]

use std::{
   env,
   fs::{
      self,
      File,
   },
   io::{
      Read,
      Seek,
      SeekFrom,
   },
   path::Path,
};

use phencord_common::{
   PhencordPaths,
   discord::DISCORD_CHANNEL,
   exe_hash::file_sha256_cached,
   health,
};
use phencord_updater::{
   installed_build,
   parse_phoenix_version,
};

const MAX_PE_RSRC_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InstalledPhoenixInfo {
   pub(crate) version: Option<String>,
   pub(crate) channel: String,
   pub(crate) sha:     Option<String>,
}

fn parse_plist_short_version(raw: &str) -> Option<String> {
   let key = "<key>CFBundleShortVersionString</key>";
   let idx = raw.find(key)?;
   let rest = &raw[idx + key.len()..];
   let s_start = rest.find("<string>")? + "<string>".len();
   let after = &rest[s_start..];
   let s_end = after.find("</string>")?;
   let ver = after[..s_end].trim();
   parse_phoenix_version(ver).map(|_| ver.to_owned())
}

/// Extracts `"FileVersion"` from a PE `.rsrc` byte slice (UTF-16LE
/// `StringFileInfo` block).
pub(super) fn extract_utf16_file_version(rsrc: &[u8]) -> Option<String> {
   const NEEDLE: &[u8] = &[
      b'F', 0, b'i', 0, b'l', 0, b'e', 0, b'V', 0, b'e', 0, b'r', 0, b's', 0, b'i', 0, b'o', 0,
      b'n', 0, 0, 0,
   ];
   let mut start = 0usize;
   while start + NEEDLE.len() < rsrc.len() {
      let rel = rsrc[start..]
         .windows(NEEDLE.len())
         .position(|w| w == NEEDLE)?;
      let mut pos = start + rel + NEEDLE.len();
      // Skip up to 4 zero padding bytes (DWORD alignment between key and
      // value).
      let mut skipped = 0usize;
      while pos + 1 < rsrc.len() && rsrc[pos] == 0 && rsrc[pos + 1] == 0 && skipped < 4 {
         pos += 2;
         skipped += 2;
      }
      let mut chars = String::new();
      while pos + 1 < rsrc.len() && chars.len() < 32 {
         let cu = u16::from_le_bytes([rsrc[pos], rsrc[pos + 1]]);
         if cu == 0 {
            break;
         }
         if let Some(ch) = char::from_u32(u32::from(cu)) {
            chars.push(ch);
         } else {
            break;
         }
         pos += 2;
      }
      let trimmed = chars.trim();
      if parse_phoenix_version(trimmed).is_some() {
         return Some(trimmed.to_owned());
      }
      start = start + rel + 2;
   }
   None
}

fn read_pe_file_version(exe: &Path) -> Option<String> {
   let mut f = File::open(exe).ok()?;
   let mut hdr = vec![0u8; 4096];
   let n = f.read(&mut hdr).ok()?;
   hdr.truncate(n);
   if hdr.len() < 0x40 || &hdr[0..2] != b"MZ" {
      return None;
   }
   let pe_off = u32::from_le_bytes([hdr[0x3C], hdr[0x3D], hdr[0x3E], hdr[0x3F]]) as usize;
   if pe_off + 24 > hdr.len() || &hdr[pe_off..pe_off + 4] != b"PE\0\0" {
      return None;
   }
   let num_sections = u16::from_le_bytes([hdr[pe_off + 6], hdr[pe_off + 7]]) as usize;
   let opt_size = u16::from_le_bytes([hdr[pe_off + 20], hdr[pe_off + 21]]) as usize;
   let sec_start = pe_off + 24 + opt_size;
   for i in 0..num_sections.min(64) {
      let off = sec_start + i * 40;
      if off + 40 > hdr.len() {
         break;
      }
      if &hdr[off..off + 6] == b".rsrc\0" {
         let raw_size =
            u32::from_le_bytes([hdr[off + 16], hdr[off + 17], hdr[off + 18], hdr[off + 19]])
               as usize;
         let raw_ptr =
            u32::from_le_bytes([hdr[off + 20], hdr[off + 21], hdr[off + 22], hdr[off + 23]]) as u64;
         let to_read = raw_size.min(MAX_PE_RSRC_BYTES);
         if to_read == 0 {
            return None;
         }
         f.seek(SeekFrom::Start(raw_ptr)).ok()?;
         let mut buf = vec![0u8; to_read];
         f.read_exact(&mut buf).ok()?;
         return extract_utf16_file_version(&buf);
      }
   }
   None
}

/// SHA-256 of the running Discord executable.
///
/// `phencord-bootstrap` computes it after the start. Whoever asks earlier
/// computes it here, and `health` keeps it for the rest.
pub(crate) fn running_binary_sha256(paths: &PhencordPaths) -> Option<String> {
   binary_sha256_of(paths, &env::current_exe().ok()?)
}

fn binary_sha256_of(paths: &PhencordPaths, exe: &Path) -> Option<String> {
   let known = health::snapshot();
   if known.binary_sha256.is_some() {
      return known.binary_sha256;
   }
   let sha = file_sha256_cached(paths, exe).ok()?;
   health::set_binary_info(Some(sha.clone()), known.safe_mode);
   Some(sha)
}

/// Detects the installed Discord Phoenix version and release channel from
/// bundle metadata or PE `.rsrc`.
pub(crate) fn detect_installed_phoenix(
   exe_path: Option<&Path>,
   sha: Option<String>,
) -> InstalledPhoenixInfo {
   let (mut version, channel) = exe_path.map(installed_build).unwrap_or_default();
   if let (None, Some(exe)) = (&version, exe_path) {
      version = exe
         .parent()
         .and_then(Path::parent)
         .and_then(|contents| fs::read_to_string(contents.join("Info.plist")).ok())
         .and_then(|raw| parse_plist_short_version(&raw))
         .or_else(|| read_pe_file_version(exe));
   }

   InstalledPhoenixInfo {
      version,
      channel: channel.unwrap_or_else(|| DISCORD_CHANNEL.to_owned()),
      sha,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn binary_digest_is_computed_on_demand_and_kept_in_health() {
      let root = env::temp_dir().join(format!("phencord-binary-sha-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      let paths = PhencordPaths::from_root(root.join("home"));
      paths.ensure_dirs().unwrap();
      let exe = root.join("Discord");
      assert_eq!(health::snapshot().binary_sha256, None);
      assert_eq!(binary_sha256_of(&paths, &exe), None);

      fs::write(&exe, b"abc").unwrap();
      let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
      assert_eq!(binary_sha256_of(&paths, &exe).as_deref(), Some(sha));
      assert_eq!(health::snapshot().binary_sha256.as_deref(), Some(sha));
      assert!(paths.cache_dir.join("exe-sha256.json").is_file());

      // Known by now, the file is not needed.
      fs::remove_file(&exe).unwrap();
      assert_eq!(binary_sha256_of(&paths, &exe).as_deref(), Some(sha));

      health::set_binary_info(None, health::snapshot().safe_mode);
      let _ = fs::remove_dir_all(&root);
   }

   #[test]
   fn parses_macos_plist() {
      let plist = "<dict><key>CFBundleShortVersionString</key><string>2.0.101686</string></dict>";
      assert_eq!(
         parse_plist_short_version(plist).as_deref(),
         Some("2.0.101686")
      );
   }

   #[test]
   fn parses_utf16_pe_file_version() {
      let mut rsrc = vec![0u8; 16];
      for ch in "FileVersion\0\u{0000}2.0.101686\0".encode_utf16() {
         rsrc.extend_from_slice(&ch.to_le_bytes());
      }
      assert_eq!(
         extract_utf16_file_version(&rsrc).as_deref(),
         Some("2.0.101686")
      );
   }

   #[test]
   fn detects_macos_bundle_layout_from_temp_dir() {
      let root = std::env::temp_dir().join(format!("phencord-phx-info-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      let macos = root.join("Contents/MacOS");
      let res = root.join("Contents/Resources");
      fs::create_dir_all(&macos).unwrap();
      fs::create_dir_all(&res).unwrap();
      let exe = macos.join("Discord Development");
      fs::write(&exe, b"stub").unwrap();
      fs::write(
         res.join("build_info.json"),
         r#"{"releaseChannel":"development","version":"2.0.101686"}"#,
      )
      .unwrap();

      let info = detect_installed_phoenix(Some(&exe), Some("abc123".to_owned()));
      assert_eq!(info.version.as_deref(), Some("2.0.101686"));
      assert_eq!(info.channel, "development");
      assert_eq!(info.sha.as_deref(), Some("abc123"));

      // Without metadata files, fallback channel is DISCORD_CHANNEL ("stable").
      fs::remove_file(res.join("build_info.json")).unwrap();
      let fallback = detect_installed_phoenix(Some(&exe), None);
      assert_eq!(fallback.channel, DISCORD_CHANNEL);

      let _ = fs::remove_dir_all(&root);
   }
}
