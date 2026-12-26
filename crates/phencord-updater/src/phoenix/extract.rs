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
   path::{
      Component,
      Path,
      PathBuf,
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use brotli::Decompressor;
use sha2::{
   Digest,
   Sha256,
};
use tar::EntryType;

use super::{
   paths::{
      ClassifiedTarEntry,
      LimitedReader,
      TempPathGuard,
      classify_tar_path,
      prepare_contained_out_path,
      validate_symlink_target_lexical,
      verify_symlinks_canonical,
   },
   unique_tag,
   validate_sha256_hex,
};
use crate::wasm_bundle::rename_with_retry;

const PROGRESS_EMIT_STEP: u64 = 256 * 1024;

/// Streams a compressed archive from `reader` into `archive_tmp`, enforcing
/// `max_compressed_bytes` and exact `expected_size` (when > 0), and verifying
/// `SHA-256 == expected_sha256` strictly BEFORE any decompression occurs.
fn download_and_verify_archive_to_file<R: Read>(
   mut reader: R,
   archive_tmp: &Path,
   expected_sha256: &str,
   expected_size: u64,
   max_compressed_bytes: u64,
   on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<()> {
   let expected_sha = validate_sha256_hex(expected_sha256)?;
   if expected_size > max_compressed_bytes {
      bail!(
         "manifest package_size {} exceeds maximum allowed {} bytes",
         expected_size,
         max_compressed_bytes
      );
   }
   let hard_cap = if expected_size > 0 {
      expected_size
   } else {
      max_compressed_bytes
   };
   let total_hint = (expected_size > 0).then_some(expected_size);

   let mut out = OpenOptions::new()
      .write(true)
      .create_new(true)
      .open(archive_tmp)
      .with_context(|| format!("failed to create temp archive {}", archive_tmp.display()))?;

   let mut hasher = Sha256::new();
   let mut buf = vec![0u8; 64 * 1024];
   let mut total: u64 = 0;
   let mut last_reported: u64 = 0;

   loop {
      let n = reader
         .read(&mut buf)
         .context("failed while reading compressed Phoenix archive")?;
      if n == 0 {
         break;
      }
      total = total.saturating_add(n as u64);
      if total > hard_cap {
         bail!("compressed Phoenix archive exceeds size limit ({hard_cap} bytes)");
      }
      hasher.update(&buf[..n]);
      out.write_all(&buf[..n])
         .with_context(|| format!("failed writing temp archive {}", archive_tmp.display()))?;
      if total.saturating_sub(last_reported) >= PROGRESS_EMIT_STEP {
         last_reported = total;
         on_progress(total, total_hint);
      }
   }
   if total != last_reported || total == 0 {
      on_progress(total, total_hint);
   }
   out.flush()?;
   drop(out);

   if expected_size > 0 && total != expected_size {
      bail!("compressed archive size mismatch: expected {expected_size} bytes, got {total}");
   }

   let digest = hasher.finalize();
   let mut actual_hex = String::with_capacity(64);
   for b in digest {
      use std::fmt::Write as _;
      let _ = write!(actual_hex, "{b:02x}");
   }
   if actual_hex != expected_sha {
      bail!(
         "Discord Phoenix SHA-256 verification failed: expected {expected_sha}, got {actual_hex}"
      );
   }
   Ok(())
}

/// Decompresses a SHA-256-verified brotli tar archive into `staging`, enforcing
/// strict entry-type allowlist, canonical path containment, symlink safety,
/// decompressed byte cap, and entry cap.
fn extract_verified_brotli_tar(
   archive_path: &Path,
   staging: &Path,
   max_decompressed_bytes: u64,
   max_entries: usize,
) -> Result<()> {
   let canon_staging = fs::canonicalize(staging)?;
   let file = File::open(archive_path)
      .with_context(|| format!("failed to open verified archive {}", archive_path.display()))?;
   let decompressed = Decompressor::new(file, 64 * 1024);
   let limited = LimitedReader {
      inner:       decompressed,
      read_so_far: 0,
      limit:       max_decompressed_bytes,
   };
   let mut archive = tar::Archive::new(limited);

   let mut entry_count: usize = 0;
   let mut extracted_bytes: u64 = 0;
   let mut created_symlinks: Vec<PathBuf> = Vec::new();

   for entry in archive
      .entries()
      .context("failed to read Phoenix tar stream")?
   {
      entry_count += 1;
      if entry_count > max_entries {
         bail!("Phoenix archive exceeds maximum entry count ({max_entries})");
      }

      let mut entry = entry?;
      let entry_type = entry.header().entry_type();
      let raw_path = entry.path()?.into_owned();

      let rel = match classify_tar_path(&raw_path, entry_type)? {
         ClassifiedTarEntry::SkipMetadata => continue,
         ClassifiedTarEntry::ExtractRel(r) => r,
      };

      match entry_type {
         EntryType::Directory => {
            let out_path = prepare_contained_out_path(&canon_staging, &rel)?;
            match fs::symlink_metadata(&out_path) {
               Ok(meta) => {
                  if meta.file_type().is_symlink() || !meta.is_dir() {
                     bail!(
                        "cannot extract directory over non-directory {}",
                        out_path.display()
                     );
                  }
               },
               Err(e) if e.kind() == io::ErrorKind::NotFound => {
                  fs::create_dir(&out_path)?;
               },
               Err(e) => return Err(e.into()),
            }
            let canon_dir = fs::canonicalize(&out_path)?;
            if !canon_dir.starts_with(&canon_staging) {
               bail!(
                  "extracted directory escaped staging: {}",
                  out_path.display()
               );
            }
         },
         EntryType::Regular => {
            let declared_size = entry.size();
            if extracted_bytes.saturating_add(declared_size) > max_decompressed_bytes {
               bail!(
                  "extracted archive exceeds {} byte limit",
                  max_decompressed_bytes
               );
            }
            let out_path = prepare_contained_out_path(&canon_staging, &rel)?;
            if let Ok(meta) = fs::symlink_metadata(&out_path) {
               if meta.is_file() && !meta.file_type().is_symlink() {
                  fs::remove_file(&out_path)?;
               } else {
                  bail!(
                     "cannot overwrite non-regular file at {}",
                     out_path.display()
                  );
               }
            }

            let mut out_file = OpenOptions::new()
               .write(true)
               .create_new(true)
               .open(&out_path)
               .with_context(|| format!("failed to create {}", out_path.display()))?;
            let copied = io::copy(&mut entry, &mut out_file)?;
            extracted_bytes = extracted_bytes.saturating_add(copied);
            if extracted_bytes > max_decompressed_bytes {
               bail!(
                  "extracted archive exceeds {} byte limit",
                  max_decompressed_bytes
               );
            }
            drop(out_file);

            #[cfg(unix)]
            {
               use std::os::unix::fs::PermissionsExt;
               let raw_mode = entry.header().mode().unwrap_or(0o644);
               // Strip setuid/setgid/sticky and world-writable bits; keep owner
               // rw and exec bits.
               let safe_mode = (raw_mode & 0o755) | 0o600;
               fs::set_permissions(&out_path, fs::Permissions::from_mode(safe_mode))?;
            }

            let canon_out = fs::canonicalize(&out_path)?;
            if !canon_out.starts_with(&canon_staging) {
               bail!("extracted file escaped staging: {}", out_path.display());
            }
         },
         EntryType::Symlink => {
            let target = entry
               .link_name()?
               .context("symlink tar entry missing target")?
               .into_owned();
            validate_symlink_target_lexical(&rel, &target)?;
            let out_path = prepare_contained_out_path(&canon_staging, &rel)?;

            #[cfg(unix)]
            {
               std::os::unix::fs::symlink(&target, &out_path).with_context(|| {
                  format!(
                     "failed to create symlink {} -> {}",
                     out_path.display(),
                     target.display()
                  )
               })?;
            }
            #[cfg(windows)]
            {
               let win_target = PathBuf::from(target.to_string_lossy().replace('/', "\\"));
               let resolved_hint = out_path
                  .parent()
                  .map(|p| p.join(&win_target))
                  .unwrap_or_else(|| win_target.clone());
               if resolved_hint.is_dir() {
                  std::os::windows::fs::symlink_dir(&win_target, &out_path)?;
               } else {
                  std::os::windows::fs::symlink_file(&win_target, &out_path)?;
               }
            }
            created_symlinks.push(out_path);
         },
         other => {
            bail!(
               "disallowed tar entry type {:?} at {}",
               other,
               raw_path.display()
            );
         },
      }
   }

   verify_symlinks_canonical(&canon_staging, &created_symlinks)?;
   Ok(())
}

fn normalize_dest_path(dest_dir: &Path) -> Result<(PathBuf, PathBuf)> {
   if dest_dir.as_os_str().is_empty() {
      bail!("dest_dir must not be empty");
   }
   let raw = dest_dir.to_string_lossy();
   let is_sep = |c: char| c == '/' || (cfg!(windows) && c == '\\');
   let trimmed = raw.trim_end_matches(is_sep);
   if trimmed.is_empty() {
      bail!("dest_dir must not be a filesystem root");
   }
   let last_seg = trimmed.rsplit(is_sep).next().unwrap_or(trimmed);
   if matches!(last_seg, "." | "..") {
      bail!("dest_dir must not end with '.' or '..'");
   }
   // Rebuilding from components strips trailing slashes so POSIX rename()
   // cannot follow a symlink.
   let mut clean = PathBuf::new();
   for comp in dest_dir.components() {
      clean.push(comp.as_os_str());
   }
   if !matches!(clean.components().next_back(), Some(Component::Normal(_))) {
      bail!("dest_dir must refer to a directory path, not a root");
   }
   let parent = match clean.parent() {
      Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
      Some(_) => PathBuf::from("."),
      None => bail!("dest_dir must have a parent directory"),
   };
   Ok((clean, parent))
}

fn ensure_dest_replaceable(dest_dir: &Path) -> Result<bool> {
   match fs::symlink_metadata(dest_dir) {
      Ok(meta) => {
         if meta.file_type().is_symlink() {
            bail!(
               "refusing to replace symlink destination {}",
               dest_dir.display()
            );
         }
         if !meta.is_dir() {
            bail!(
               "refusing to replace non-directory destination {}",
               dest_dir.display()
            );
         }
         Ok(true)
      },
      Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
      Err(err) => {
         Err(err).with_context(|| format!("failed to inspect destination {}", dest_dir.display()))
      },
   }
}

pub(super) fn swap_staged_into_dest(staging: &Path, dest_dir: &Path, backup: &Path) -> Result<()> {
   let (clean_dest, _) = normalize_dest_path(dest_dir)?;
   let had_existing = ensure_dest_replaceable(&clean_dest)?;
   if had_existing {
      rename_with_retry(&clean_dest, backup).with_context(|| {
         format!(
            "failed to move existing {} to backup {}",
            clean_dest.display(),
            backup.display()
         )
      })?;
   }

   if let Err(err) = rename_with_retry(staging, &clean_dest) {
      if had_existing {
         let _ = rename_with_retry(backup, &clean_dest);
      }
      return Err(err).with_context(|| {
         format!(
            "failed to replace {} with staged build {}",
            clean_dest.display(),
            staging.display()
         )
      });
   }

   if had_existing {
      let _ = fs::remove_dir_all(backup);
   }
   Ok(())
}

#[cfg(test)]
pub(super) fn verify_extract_and_swap_from_reader<R: Read>(
   reader: R,
   expected_sha256: &str,
   expected_size: u64,
   dest_dir: &Path,
   max_compressed_bytes: u64,
   max_decompressed_bytes: u64,
   max_entries: usize,
) -> Result<PathBuf> {
   verify_extract_and_swap_from_reader_with_progress(
      reader,
      expected_sha256,
      expected_size,
      dest_dir,
      max_compressed_bytes,
      max_decompressed_bytes,
      max_entries,
      &mut |_, _| {},
      || Ok(()),
   )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn verify_extract_and_swap_from_reader_with_progress<R: Read>(
   reader: R,
   expected_sha256: &str,
   expected_size: u64,
   dest_dir: &Path,
   max_compressed_bytes: u64,
   max_decompressed_bytes: u64,
   max_entries: usize,
   on_progress: &mut dyn FnMut(u64, Option<u64>),
   before_swap: impl FnOnce() -> Result<()>,
) -> Result<PathBuf> {
   let (clean_dest, parent) = normalize_dest_path(dest_dir)?;
   let _ = ensure_dest_replaceable(&clean_dest)?;
   fs::create_dir_all(&parent)?;

   let tag = unique_tag();
   let archive_tmp = parent.join(format!(".phencord-phoenix-download-{tag}.tmp"));
   let staging = parent.join(format!(".phencord-phoenix-staging-{tag}"));
   let backup = parent.join(format!(".phencord-phoenix-old-{tag}"));

   let _archive_guard = TempPathGuard::file(archive_tmp.clone());

   // Step 1: Download compressed bytes to temp file, enforce size cap, verify
   // SHA-256 BEFORE decompressing.
   download_and_verify_archive_to_file(
      reader,
      &archive_tmp,
      expected_sha256,
      expected_size,
      max_compressed_bytes,
      on_progress,
   )?;

   // Step 2: Create unique fresh staging directory and extract verified archive
   // safely.
   fs::create_dir(&staging)
      .with_context(|| format!("failed to create staging dir {}", staging.display()))?;
   let mut staging_guard = TempPathGuard::dir(staging.clone());

   extract_verified_brotli_tar(&archive_tmp, &staging, max_decompressed_bytes, max_entries)?;

   // Step 3: Safe backup swap with rollback on failure.
   before_swap()?;
   swap_staged_into_dest(&staging, &clean_dest, &backup)?;
   staging_guard.disarm();

   Ok(clean_dest)
}
