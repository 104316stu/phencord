//! macOS `Contents/Info.plist` identity rewrite for Discord Stable copies.
//!
//! Discord Stable ships with `CFBundleIdentifier = com.hnc.Discord` and
//! `CFBundleName` / `CFBundleDisplayName = Discord`, which match the regular
//! Electron Discord app. Rewriting a Stable Phoenix copy before signing keeps
//! TCC permissions, Keychain ACLs, and Launch Services separate from the
//! regular Discord and continuous with existing `Discord Development` installs.
#![forbid(unsafe_code)]

use std::{
   fs::{
      self,
      OpenOptions,
   },
   io::Write,
   path::Path,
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
use phencord_common::discord::DISCORD_COPY_NAME;

pub(crate) const STOCK_STABLE_BUNDLE_ID: &str = "com.hnc.Discord";
pub(crate) const PHENCORD_MACOS_BUNDLE_ID: &str = "com.hnc.DiscordDevelopment";

static PLIST_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
struct TopLevelString {
   value: String,
   /// Byte span of the entire `<string>...</string>` or `<string/>` tag.
   span:  std::ops::Range<usize>,
}

fn xml_escape(raw: &str) -> String {
   let mut out = String::with_capacity(raw.len());
   for ch in raw.chars() {
      match ch {
         '&' => out.push_str("&amp;"),
         '<' => out.push_str("&lt;"),
         '>' => out.push_str("&gt;"),
         other => out.push(other),
      }
   }
   out
}

fn skip_ws_and_comments(xml: &str, mut pos: usize) -> Result<usize> {
   let bytes = xml.as_bytes();
   loop {
      while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
         pos += 1;
      }
      if xml[pos..].starts_with("<!--") {
         let end = xml[pos + 4..]
            .find("-->")
            .context("unterminated XML comment in Info.plist")?;
         pos += 4 + end + 3;
         continue;
      }
      return Ok(pos);
   }
}

struct ScannedPlist {
   entries:    Vec<(String, TopLevelString)>,
   root_close: Option<usize>,
}

fn scan_top_level_strings(xml: &str) -> Result<ScannedPlist> {
   let bytes = xml.as_bytes();
   let mut pos = 0usize;
   let mut depth = 0usize;
   let mut entries: Vec<(String, TopLevelString)> = Vec::new();
   let mut root_close: Option<usize> = None;

   while pos < bytes.len() {
      let Some(rel_lt) = xml[pos..].find('<') else {
         break;
      };
      pos += rel_lt;

      if xml[pos..].starts_with("<!--") {
         let end = xml[pos + 4..]
            .find("-->")
            .context("unterminated XML comment in Info.plist")?;
         pos += 4 + end + 3;
         continue;
      }

      if xml[pos..].starts_with("<?") || xml[pos..].starts_with("<!") {
         let end = xml[pos + 2..]
            .find('>')
            .context("unterminated XML declaration in Info.plist")?;
         pos += 2 + end + 1;
         continue;
      }

      let rel_gt = xml[pos + 1..]
         .find('>')
         .context("unterminated XML tag in Info.plist")?;
      let tag_end = pos + 1 + rel_gt + 1;
      let inner = xml[pos + 1..tag_end - 1].trim();

      if let Some(closing) = inner.strip_prefix('/') {
         if closing.trim() == "dict" {
            if depth == 1 && root_close.is_none() {
               root_close = Some(pos);
            }
            depth = depth.saturating_sub(1);
         }
         pos = tag_end;
         continue;
      }

      if inner.ends_with('/') {
         pos = tag_end;
         continue;
      }

      let tag_name = inner.split_whitespace().next().unwrap_or("");
      if tag_name == "dict" {
         depth += 1;
         pos = tag_end;
         continue;
      }

      if depth == 1 && tag_name == "key" {
         let rel_close = xml[tag_end..]
            .find("</key>")
            .context("unterminated <key> element in Info.plist")?;
         let key_name = xml[tag_end..tag_end + rel_close].trim().to_owned();
         let after_key = tag_end + rel_close + "</key>".len();
         let val_pos = skip_ws_and_comments(xml, after_key)?;

         if xml[val_pos..].starts_with("<string>") {
            let content_start = val_pos + "<string>".len();
            let rel_end = xml[content_start..]
               .find("</string>")
               .context("unterminated <string> element in Info.plist")?;
            let value = xml[content_start..content_start + rel_end].to_owned();
            let val_end = content_start + rel_end + "</string>".len();
            entries.push((key_name, TopLevelString {
               value,
               span: val_pos..val_end,
            }));
            pos = val_end;
            continue;
         }

         if xml[val_pos..].starts_with("<string") {
            if let Some(rel_vgt) = xml[val_pos + 1..].find('>') {
               let val_end = val_pos + 1 + rel_vgt + 1;
               let vinner = xml[val_pos + 1..val_end - 1].trim();
               if vinner.ends_with('/') {
                  entries.push((key_name, TopLevelString {
                     value: String::new(),
                     span:  val_pos..val_end,
                  }));
                  pos = val_end;
                  continue;
               }
            }
         }

         pos = val_pos;
         continue;
      }

      pos = tag_end;
   }

   Ok(ScannedPlist {
      entries,
      root_close,
   })
}

/// Rewrites an XML `Info.plist` string when top-level `CFBundleIdentifier` is
/// `com.hnc.Discord`, setting `CFBundleIdentifier` to
/// `com.hnc.DiscordDevelopment` and both `CFBundleName` and
/// `CFBundleDisplayName` to `DISCORD_COPY_NAME`.
///
/// Returns `Ok(None)` when `CFBundleIdentifier` is anything else (including
/// already-rewritten bundles, legacy Development, Canary, or PTB).
pub(crate) fn rewrite_plist_identity_xml(xml: &str) -> Result<Option<String>> {
   let ScannedPlist {
      entries,
      root_close,
   } = scan_top_level_strings(xml)?;
   let Some((_, id_entry)) = entries.iter().find(|(k, _)| k == "CFBundleIdentifier") else {
      return Ok(None);
   };
   if id_entry.value.trim() != STOCK_STABLE_BUNDLE_ID {
      return Ok(None);
   }

   let escaped_id = xml_escape(PHENCORD_MACOS_BUNDLE_ID);
   let escaped_name = xml_escape(DISCORD_COPY_NAME);

   let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
   edits.push((
      id_entry.span.clone(),
      format!("<string>{escaped_id}</string>"),
   ));

   let mut missing_keys: Vec<&str> = Vec::new();
   for key in ["CFBundleName", "CFBundleDisplayName"] {
      if let Some((_, entry)) = entries.iter().find(|(k, _)| k == key) {
         edits.push((
            entry.span.clone(),
            format!("<string>{escaped_name}</string>"),
         ));
      } else {
         missing_keys.push(key);
      }
   }

   let mut out = xml.to_owned();
   if !missing_keys.is_empty() {
      let close_pos = root_close.context("missing root </dict> in Info.plist")?;
      let mut insert = String::new();
      if close_pos > 0 && !out.as_bytes()[close_pos - 1].is_ascii_whitespace() {
         insert.push('\n');
      }
      for key in missing_keys {
         insert.push_str(&format!(
            "\t<key>{key}</key>\n\t<string>{escaped_name}</string>\n"
         ));
      }
      edits.push((close_pos..close_pos, insert));
   }

   // Apply from highest offset downward so earlier byte ranges stay valid.
   edits.sort_by_key(|a| std::cmp::Reverse(a.0.start));
   for (range, replacement) in edits {
      out.replace_range(range, &replacement);
   }

   Ok(Some(out))
}

fn read_plist_as_xml(plist_path: &Path) -> Result<String> {
   let raw =
      fs::read(plist_path).with_context(|| format!("failed to read {}", plist_path.display()))?;
   #[cfg(target_os = "macos")]
   if raw.starts_with(b"bplist") {
      let out = std::process::Command::new("/usr/bin/plutil")
         .args(["-convert", "xml1", "-o", "-", "--"])
         .arg(plist_path)
         .output()
         .context("failed to run /usr/bin/plutil to read binary Info.plist")?;
      if !out.status.success() {
         bail!(
            "plutil failed to convert {}: {}",
            plist_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
         );
      }
      return String::from_utf8(out.stdout).context("non-UTF-8 output from plutil");
   }
   String::from_utf8(raw)
      .with_context(|| format!("{} is not UTF-8 XML plist", plist_path.display()))
}

fn write_plist_atomic(plist_path: &Path, contents: &str) -> Result<()> {
   let dir = plist_path
      .parent()
      .context("Info.plist has no parent directory")?;
   let orig_perms = fs::symlink_metadata(plist_path)?.permissions();
   let seq = PLIST_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
   let tmp = dir.join(format!(
      ".Info.plist.phencord.tmp.{}.{seq}",
      std::process::id()
   ));
   let res = (|| -> Result<()> {
      let mut file = OpenOptions::new()
         .write(true)
         .create_new(true)
         .open(&tmp)
         .with_context(|| format!("failed to create temp plist {}", tmp.display()))?;
      file.write_all(contents.as_bytes())?;
      file.sync_all()?;
      fs::set_permissions(&tmp, orig_perms)?;
      Ok(())
   })();
   if let Err(err) = res {
      let _ = fs::remove_file(&tmp);
      return Err(err);
   }
   if let Err(err) = fs::rename(&tmp, plist_path) {
      let _ = fs::remove_file(&tmp);
      return Err(err).with_context(|| format!("failed to replace {}", plist_path.display()));
   }
   Ok(())
}

/// Ensures a macOS `.app` bundle whose `CFBundleIdentifier` is
/// `com.hnc.Discord` is rewritten to `com.hnc.DiscordDevelopment` with
/// `CFBundleName` and `CFBundleDisplayName` set to `DISCORD_COPY_NAME`.
///
/// Returns `Ok(true)` if `Contents/Info.plist` was updated, `Ok(false)` if no
/// change was needed.
pub fn ensure_macos_bundle_identity(bundle: &Path) -> Result<bool> {
   let plist_path = bundle.join("Contents").join("Info.plist");
   let meta = match fs::symlink_metadata(&plist_path) {
      Ok(m) => m,
      Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
      Err(err) => {
         return Err(err).with_context(|| format!("failed to stat {}", plist_path.display()));
      },
   };
   if meta.file_type().is_symlink() || !meta.is_file() {
      bail!(
         "refusing to rewrite non-regular or symlinked Info.plist at {}",
         plist_path.display()
      );
   }

   let xml = read_plist_as_xml(&plist_path)?;
   let Some(updated) = rewrite_plist_identity_xml(&xml)? else {
      return Ok(false);
   };
   write_plist_atomic(&plist_path, &updated)?;
   Ok(true)
}
