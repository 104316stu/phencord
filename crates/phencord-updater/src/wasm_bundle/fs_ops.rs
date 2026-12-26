//! Contained filesystem helpers, atomic directory swap with rollback, stale
//! temp cleanup, and safe built-in removal for `plugins/builtin/`.

use std::{
   collections::hash_map::RandomState,
   fs::{
      self,
      OpenOptions,
   },
   hash::{
      BuildHasher,
      Hasher,
   },
   io::{
      self,
      Read as _,
      Write as _,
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

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_common::PhencordPaths;

pub(super) const BUILTIN_TEMP_NEW_PREFIX: &str = ".plugins-builtin-new.";
pub(super) const BUILTIN_TEMP_OLD_PREFIX: &str = ".plugins-builtin-old.";
const SWAP_RETRY_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_TEMP_ATTEMPTS: usize = 16;

pub(super) static STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

fn strip_trailing_separators(path: &Path) -> PathBuf {
   #[cfg(unix)]
   {
      use std::os::unix::ffi::OsStrExt;
      let bytes = path.as_os_str().as_bytes();
      let mut end = bytes.len();
      while end > 1 && bytes[end - 1] == b'/' {
         end -= 1;
      }
      PathBuf::from(std::ffi::OsStr::from_bytes(&bytes[..end]))
   }
   #[cfg(not(unix))]
   {
      let raw = path.as_os_str().to_string_lossy();
      let trimmed = raw.trim_end_matches(['/', '\\']);
      if trimmed.is_empty() {
         PathBuf::from("\\")
      } else if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
         PathBuf::from(format!("{trimmed}\\"))
      } else {
         PathBuf::from(trimmed)
      }
   }
}

fn random_temp_name(prefix: &str) -> String {
   let pid = std::process::id();
   let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
   let nonce = RandomState::new().build_hasher().finish();
   format!("{prefix}{pid}.{seq}.{nonce:016x}")
}

pub(super) fn create_unique_staging_dir(paths: &PhencordPaths) -> Result<PathBuf> {
   for _ in 0..MAX_TEMP_ATTEMPTS {
      let name = random_temp_name(BUILTIN_TEMP_NEW_PREFIX);
      let staging_dir = paths
         .resolve_contained(&format!("plugins/{name}"))
         .context("staging directory escaped Phencord root")?;
      match fs::create_dir(&staging_dir) {
         Ok(()) => return Ok(staging_dir),
         Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
         Err(e) => {
            return Err(e)
               .with_context(|| format!("failed to create staging dir {}", staging_dir.display()));
         },
      }
   }
   bail!("failed to allocate unique built-in plugin staging directory")
}

pub(super) fn ensure_real_dir(path: &Path, label: &str) -> Result<()> {
   let clean = strip_trailing_separators(path);
   match fs::symlink_metadata(&clean) {
      Ok(meta) => {
         if meta.file_type().is_symlink() {
            bail!("refusing to follow symlink {label}: {}", clean.display());
         }
         if !meta.is_dir() {
            bail!("{label} is not a directory: {}", clean.display());
         }
      },
      Err(e) if e.kind() == io::ErrorKind::NotFound => {
         fs::create_dir_all(&clean)
            .with_context(|| format!("failed to create {label} {}", clean.display()))?;
         set_dir_mode_0700(&clean)?;
      },
      Err(e) => return Err(e).with_context(|| format!("failed to inspect {label}")),
   }
   Ok(())
}

pub(super) fn check_dest_is_absent_or_real_dir(dest: &Path) -> Result<bool> {
   match fs::symlink_metadata(dest) {
      Ok(meta) => {
         if meta.file_type().is_symlink() {
            bail!(
               "refusing to touch symlinked builtin plugins directory: {}",
               dest.display()
            );
         }
         if !meta.is_dir() {
            bail!(
               "builtin plugins path is not a directory: {}",
               dest.display()
            );
         }
         Ok(true)
      },
      Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
      Err(e) => {
         Err(e).with_context(|| format!("failed to inspect builtin plugins dir {}", dest.display()))
      },
   }
}

pub(super) fn ensure_contained_plugins_and_dest(
   paths: &PhencordPaths,
) -> Result<(PathBuf, PathBuf, bool)> {
   ensure_real_dir(&paths.root, "Phencord root")?;
   ensure_real_dir(&paths.plugins_dir, "plugins directory")?;
   contained_plugins_and_dest(paths)
}

/// The folder with the built-in plugins, when no link leads to it.
pub(super) fn real_builtin_dir(paths: &PhencordPaths) -> Option<PathBuf> {
   let is_real = |dir: &Path| {
      matches!(
         check_dest_is_absent_or_real_dir(&strip_trailing_separators(dir)),
         Ok(true)
      )
   };
   if !is_real(&paths.root) || !is_real(&paths.plugins_dir) {
      return None;
   }
   let (_, dest_dir, is_there) = contained_plugins_and_dest(paths).ok()?;
   is_there.then_some(dest_dir)
}

fn contained_plugins_and_dest(paths: &PhencordPaths) -> Result<(PathBuf, PathBuf, bool)> {
   let canon_plugins = paths
      .resolve_contained("plugins")
      .context("plugins directory escaped Phencord root")?;
   let raw_dest = paths.builtin_plugins_dir();
   let had_dest = check_dest_is_absent_or_real_dir(&raw_dest)?;
   let dest_dir = canon_plugins.join("builtin");
   let resolved_dest = paths
      .resolve_contained("plugins/builtin")
      .context("builtin plugins directory escaped Phencord root")?;
   if resolved_dest != dest_dir {
      bail!(
         "builtin plugins directory resolved unexpectedly: {}",
         resolved_dest.display()
      );
   }
   Ok((canon_plugins, dest_dir, had_dest))
}

pub(super) fn read_regular_capped(path: &Path, cap: usize) -> Option<Vec<u8>> {
   let meta = fs::symlink_metadata(path).ok()?;
   if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > cap as u64 {
      return None;
   }
   let file = fs::File::open(path).ok()?;
   let mut out = Vec::with_capacity((meta.len() as usize).min(64 * 1024));
   file
      .take((cap as u64).saturating_add(1))
      .read_to_end(&mut out)
      .ok()?;
   if out.len() > cap {
      return None;
   }
   Some(out)
}

#[cfg(unix)]
pub(super) fn set_dir_mode_0700(path: &Path) -> Result<()> {
   use std::os::unix::fs::PermissionsExt;
   fs::set_permissions(path, fs::Permissions::from_mode(0o700))
      .with_context(|| format!("failed to chmod 0700 {}", path.display()))
}

#[cfg(not(unix))]
pub(super) fn set_dir_mode_0700(_path: &Path) -> Result<()> {
   Ok(())
}

pub(super) fn write_exclusive_0600(path: &Path, bytes: &[u8]) -> Result<()> {
   let mut opts = OpenOptions::new();
   opts.write(true).create_new(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt;
      opts.mode(0o600);
   }
   let mut file = opts
      .open(path)
      .with_context(|| format!("failed to create {}", path.display()))?;
   file
      .write_all(bytes)
      .with_context(|| format!("failed to write {}", path.display()))?;
   file
      .sync_all()
      .with_context(|| format!("failed to sync {}", path.display()))?;
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      fs::set_permissions(path, fs::Permissions::from_mode(0o600))
         .with_context(|| format!("failed to chmod 0600 {}", path.display()))?;
   }
   Ok(())
}

/// Windows lets go of the files of a closed program a little later.
pub(crate) fn rename_with_retry(from: &Path, to: &Path) -> Result<()> {
   let deadline = Instant::now() + SWAP_RETRY_TIMEOUT;
   loop {
      match fs::rename(from, to) {
         Ok(()) => return Ok(()),
         Err(_) if cfg!(target_os = "windows") && Instant::now() < deadline => {
            std::thread::sleep(Duration::from_millis(100));
         },
         Err(e) => {
            return Err(e)
               .with_context(|| format!("failed renaming {} -> {}", from.display(), to.display()));
         },
      }
   }
}

pub(super) fn swap_dir_with_rename<F>(
   staging_dir: &Path,
   dest_dir: &Path,
   backup_dir: &Path,
   mut rename_fn: F,
) -> Result<bool>
where
   F: FnMut(&Path, &Path) -> Result<()>,
{
   let had_dest = check_dest_is_absent_or_real_dir(dest_dir)?;
   if had_dest {
      rename_fn(dest_dir, backup_dir)?;
   }
   if let Err(err) = rename_fn(staging_dir, dest_dir) {
      if had_dest {
         let _ = rename_with_retry(backup_dir, dest_dir);
      }
      return Err(err);
   }
   if had_dest {
      let _ = fs::remove_dir_all(backup_dir);
   }
   Ok(had_dest)
}

pub(super) fn commit_staged_dir(
   staging_dir: &Path,
   plugins_dir: &Path,
   dest_dir: &Path,
) -> Result<bool> {
   let mut backup_dir = None;
   for _ in 0..MAX_TEMP_ATTEMPTS {
      let cand = plugins_dir.join(random_temp_name(BUILTIN_TEMP_OLD_PREFIX));
      if fs::symlink_metadata(&cand).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
         backup_dir = Some(cand);
         break;
      }
   }
   let backup_dir = backup_dir.context("failed to allocate unique built-in backup directory")?;
   swap_dir_with_rename(staging_dir, dest_dir, &backup_dir, rename_with_retry)
}

/// Best-effort cleanup of stale `.plugins-builtin-{new,old}.*` staging/backup
/// directories strictly inside a real non-symlink `plugins/` directory.
pub fn cleanup_stale_builtin_plugin_temps(paths: &PhencordPaths) {
   let root = strip_trailing_separators(&paths.root);
   let Ok(root_meta) = fs::symlink_metadata(&root) else {
      return;
   };
   if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
      return;
   }
   let plugins_dir = strip_trailing_separators(&paths.plugins_dir);
   let Ok(plugins_meta) = fs::symlink_metadata(&plugins_dir) else {
      return;
   };
   if plugins_meta.file_type().is_symlink() || !plugins_meta.is_dir() {
      return;
   }
   let Some(canon_plugins) = paths.resolve_contained("plugins") else {
      return;
   };
   let Ok(rd) = fs::read_dir(&canon_plugins) else {
      return;
   };
   for entry in rd.flatten() {
      let name = entry.file_name();
      let Some(name_str) = name.to_str() else {
         continue;
      };
      if !name_str.starts_with(BUILTIN_TEMP_NEW_PREFIX)
         && !name_str.starts_with(BUILTIN_TEMP_OLD_PREFIX)
      {
         continue;
      }
      let p = entry.path();
      if let Ok(meta) = fs::symlink_metadata(&p) {
         if !meta.file_type().is_symlink()
            && meta.is_dir()
            && fs::canonicalize(&p).ok().as_deref() == Some(canon_plugins.join(&name).as_path())
         {
            let _ = fs::remove_dir_all(&p);
         }
      }
   }
}

/// Safely removes `<root>/plugins/builtin/` if it is a real non-symlink
/// directory contained under `<root>`, leaving user `<root>/plugins/*.wasm` and
/// `<root>/plugin-data/` completely untouched.
pub fn remove_builtin_plugins(paths: &PhencordPaths) -> Result<bool> {
   let root = strip_trailing_separators(&paths.root);
   match fs::symlink_metadata(&root) {
      Ok(meta) if meta.file_type().is_symlink() => {
         bail!(
            "refusing to traverse symlinked Phencord root: {}",
            root.display()
         );
      },
      Ok(meta) if !meta.is_dir() => {
         bail!("Phencord root is not a directory: {}", root.display());
      },
      Ok(_) => {},
      Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
      Err(e) => return Err(e).context("failed to inspect Phencord root"),
   }

   let plugins_dir = strip_trailing_separators(&paths.plugins_dir);
   match fs::symlink_metadata(&plugins_dir) {
      Ok(meta) if meta.file_type().is_symlink() => {
         bail!(
            "refusing to traverse symlinked plugins directory: {}",
            plugins_dir.display()
         );
      },
      Ok(meta) if !meta.is_dir() => {
         bail!("plugins path is not a directory: {}", plugins_dir.display());
      },
      Ok(_) => {},
      Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
      Err(e) => return Err(e).context("failed to inspect plugins directory"),
   }

   cleanup_stale_builtin_plugin_temps(paths);

   let dest = paths.builtin_plugins_dir();
   let exists = check_dest_is_absent_or_real_dir(&dest)?;
   if !exists {
      return Ok(false);
   }

   let canon_plugins = paths
      .resolve_contained("plugins")
      .context("plugins directory escaped Phencord root")?;
   let canon_dest = paths
      .resolve_contained("plugins/builtin")
      .context("builtin plugins directory escaped Phencord root")?;
   if canon_dest != canon_plugins.join("builtin") {
      bail!(
         "refusing to remove unexpected builtin plugins path: {}",
         canon_dest.display()
      );
   }

   fs::remove_dir_all(&canon_dest)
      .with_context(|| format!("failed to remove {}", canon_dest.display()))?;
   Ok(true)
}
