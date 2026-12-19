//! Collision-free, symlink-safe, bounded persistent KV store for WASM plugins.
//!
//! Files live under `<phencord_home>/plugin-data/wasm/<base32(plugin_id)>.json`
//! with `0o700` directories and `0o600` files on Unix. Both reads and writes
//! verify containment via [`PhencordPaths::resolve_contained`], reject symlink
//! path components, and avoid TOCTOU races by inspecting metadata on the open
//! file descriptor.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   fs::{
      self,
      File,
      OpenOptions,
   },
   io::{
      ErrorKind,
      Read as _,
      Write as _,
   },
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Condvar,
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
   time::Duration,
};

use phencord_common::PhencordPaths;
use phencord_sdk::types::HostError;
use phencord_wasm_host::{
   MAX_PLUGIN_ID_LEN,
   MAX_STORE_KEY_BYTES,
   MAX_STORE_KEYS,
   MAX_STORE_TOTAL_BYTES,
   MAX_STORE_VALUE_BYTES,
};

/// Upper bound on raw serialized JSON bytes read from disk (2x logical KV limit
/// for formatting/escapes).
const MAX_STORE_FILE_BYTES: u64 = (MAX_STORE_TOTAL_BYTES as u64) * 2;
const STORE_SUBDIR: &str = "plugin-data";
const WASM_STORE_SUBDIR: &str = "wasm";
const BASE32_ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct AsyncStoreQueue {
   pending: BTreeMap<PathBuf, (PhencordPaths, String, BTreeMap<String, String>)>,
   started: bool,
}

static ASYNC_STORE_WRITER: LazyLock<(Mutex<AsyncStoreQueue>, Condvar)> =
   LazyLock::new(|| (Mutex::new(AsyncStoreQueue::default()), Condvar::new()));

/// Bijectively encodes `plugin_id` into a lowercase RFC 4648 Base32 filename
/// (`<encoded>.json`).
///
/// Pure lowercase `[a-z2-7]` avoids collisions between distinct IDs (such as
/// `foo.bar`, `foo/bar`, and `foo_bar`) and remains collision-free on
/// case-insensitive filesystems (APFS/NTFS). For `plugin_id.len() <= 128`, the
/// output length is at most `210` bytes (under the 255-byte limit).
pub(crate) fn encode_store_filename(plugin_id: &str) -> Result<String, HostError> {
   if plugin_id.is_empty() || plugin_id.len() > MAX_PLUGIN_ID_LEN {
      return Err(HostError::InvalidArgument);
   }
   let bytes = plugin_id.as_bytes();
   let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5) + 5);
   let mut acc: u32 = 0;
   let mut bits: u32 = 0;
   for &b in bytes {
      acc = (acc << 8) | u32::from(b);
      bits += 8;
      while bits >= 5 {
         bits -= 5;
         let idx = ((acc >> bits) & 0x1F) as usize;
         out.push(BASE32_ALPHABET[idx] as char);
      }
   }
   if bits > 0 {
      let idx = ((acc << (5 - bits)) & 0x1F) as usize;
      out.push(BASE32_ALPHABET[idx] as char);
   }
   out.push_str(".json");
   Ok(out)
}

/// Validates key count, key length, value length, and total logical bytes
/// against host limits.
pub(crate) fn validate_store_entries(entries: &BTreeMap<String, String>) -> Result<(), HostError> {
   if entries.len() > MAX_STORE_KEYS {
      return Err(HostError::LimitExceeded);
   }
   let mut total: usize = 0;
   for (k, v) in entries {
      if k.is_empty() || k.len() > MAX_STORE_KEY_BYTES || v.len() > MAX_STORE_VALUE_BYTES {
         return Err(HostError::LimitExceeded);
      }
      total = total
         .checked_add(k.len())
         .and_then(|n| n.checked_add(v.len()))
         .ok_or(HostError::LimitExceeded)?;
      if total > MAX_STORE_TOTAL_BYTES {
         return Err(HostError::LimitExceeded);
      }
   }
   Ok(())
}

/// Rejects any existing symlink along `plugin-data/wasm/<filename>` beneath the
/// canonicalized root.
fn reject_symlink_components(canon_root: &Path, filename: &str) -> Result<PathBuf, HostError> {
   let mut cur = canon_root.to_path_buf();
   for segment in [STORE_SUBDIR, WASM_STORE_SUBDIR, filename] {
      cur.push(segment);
      match fs::symlink_metadata(&cur) {
         Ok(meta) if meta.file_type().is_symlink() => return Err(HostError::PermissionDenied),
         Ok(_) => {},
         Err(e) if e.kind() == ErrorKind::NotFound => {},
         Err(_) => return Err(HostError::Internal),
      }
   }
   Ok(cur)
}

fn resolve_store_path(
   paths: &PhencordPaths,
   plugin_id: &str,
) -> Result<(PathBuf, String), HostError> {
   let filename = encode_store_filename(plugin_id)?;
   let rel = format!("{STORE_SUBDIR}/{WASM_STORE_SUBDIR}/{filename}");
   let resolved = paths
      .resolve_contained(&rel)
      .ok_or(HostError::PermissionDenied)?;
   let canon_root = fs::canonicalize(&paths.root).map_err(|e| {
      if e.kind() == ErrorKind::NotFound {
         HostError::Unavailable
      } else {
         HostError::Internal
      }
   })?;
   let expected = reject_symlink_components(&canon_root, &filename)?;
   if resolved != expected {
      return Err(HostError::PermissionDenied);
   }
   Ok((expected, filename))
}

fn open_read_nofollow(path: &Path) -> Result<Option<File>, HostError> {
   let mut opts = OpenOptions::new();
   opts.read(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt as _;
      opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
   }
   match opts.open(path) {
      Ok(f) => Ok(Some(f)),
      Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
      #[cfg(unix)]
      Err(e) if e.raw_os_error() == Some(libc::ELOOP) => Err(HostError::PermissionDenied),
      Err(_) => Err(HostError::Internal),
   }
}

/// Loads and validates a WASM plugin's store from
/// `<paths.root>/plugin-data/wasm/<base32>.json`.
///
/// Must only be called off hot hooks (during reload/sync/preload). Rejects
/// symlinks explicitly.
pub(crate) fn load_store_file_from(
   paths: &PhencordPaths,
   plugin_id: &str,
) -> Result<BTreeMap<String, String>, HostError> {
   let filename = encode_store_filename(plugin_id)?;
   let rel = format!("{STORE_SUBDIR}/{WASM_STORE_SUBDIR}/{filename}");
   let Some(resolved) = paths.resolve_contained(&rel) else {
      return Err(HostError::PermissionDenied);
   };
   let canon_root = match fs::canonicalize(&paths.root) {
      Ok(p) => p,
      Err(e) if e.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
      Err(_) => return Err(HostError::Internal),
   };
   let expected = reject_symlink_components(&canon_root, &filename)?;
   if resolved != expected {
      return Err(HostError::PermissionDenied);
   }
   let Some(file) = open_read_nofollow(&expected)? else {
      return Ok(BTreeMap::new());
   };
   // Inspect metadata on the open fd to avoid fs::metadata -> File::open
   // TOCTOU.
   let meta = file.metadata().map_err(|_| HostError::Internal)?;
   if !meta.is_file() {
      return Err(HostError::PermissionDenied);
   }
   if meta.len() > MAX_STORE_FILE_BYTES {
      return Err(HostError::LimitExceeded);
   }

   let mut raw = String::new();
   file
      .take(MAX_STORE_FILE_BYTES + 1)
      .read_to_string(&mut raw)
      .map_err(|_| HostError::Internal)?;
   if raw.len() as u64 > MAX_STORE_FILE_BYTES {
      return Err(HostError::LimitExceeded);
   }
   let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&raw) else {
      return Ok(BTreeMap::new());
   };
   let mut out = BTreeMap::new();
   for (k, v) in map {
      if let serde_json::Value::String(s) = v {
         out.insert(k, s);
      }
   }
   validate_store_entries(&out)?;
   Ok(out)
}

fn ensure_private_dir(dir: &Path) -> Result<(), HostError> {
   match fs::symlink_metadata(dir) {
      Ok(meta) if meta.file_type().is_symlink() => return Err(HostError::PermissionDenied),
      Ok(meta) if !meta.is_dir() => return Err(HostError::PermissionDenied),
      Ok(_) => {},
      Err(e) if e.kind() == ErrorKind::NotFound => {
         fs::create_dir(dir).map_err(|_| HostError::Internal)?;
      },
      Err(_) => return Err(HostError::Internal),
   }
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt as _;
      let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
   }
   Ok(())
}

/// Ensures `root` exists as a directory and returns its canonical path.
/// Tolerates a symlinked root (matching [`PhencordPaths::resolve_contained`]
/// and [`load_store_file_from`]); only symlinks beneath `plugin-data/wasm/` are
/// rejected.
fn ensure_root_dir(root: &Path) -> Result<PathBuf, HostError> {
   match fs::canonicalize(root) {
      Ok(canon) => {
         if !canon.is_dir() {
            return Err(HostError::PermissionDenied);
         }
         Ok(canon)
      },
      Err(e) if e.kind() == ErrorKind::NotFound => {
         if fs::symlink_metadata(root).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(HostError::PermissionDenied);
         }
         fs::create_dir(root).map_err(|_| HostError::Internal)?;
         #[cfg(unix)]
         {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = fs::set_permissions(root, fs::Permissions::from_mode(0o700));
         }
         fs::canonicalize(root).map_err(|_| HostError::Internal)
      },
      Err(_) => Err(HostError::Internal),
   }
}

/// Atomically writes a validated WASM plugin store under
/// `<paths.root>/plugin-data/wasm/`.
pub(crate) fn write_store_file_to(
   paths: &PhencordPaths,
   plugin_id: &str,
   entries: &BTreeMap<String, String>,
) -> Result<(), HostError> {
   validate_store_entries(entries)?;
   let filename = encode_store_filename(plugin_id)?;
   let rel = format!("{STORE_SUBDIR}/{WASM_STORE_SUBDIR}/{filename}");
   if paths.resolve_contained(&rel).is_none() {
      return Err(HostError::PermissionDenied);
   }

   let canon_root = ensure_root_dir(&paths.root)?;
   let plugin_data_dir = canon_root.join(STORE_SUBDIR);
   let wasm_dir = plugin_data_dir.join(WASM_STORE_SUBDIR);
   ensure_private_dir(&plugin_data_dir)?;
   ensure_private_dir(&wasm_dir)?;

   let (target, _) = resolve_store_path(paths, plugin_id)?;
   let mut obj = serde_json::Map::with_capacity(entries.len());
   for (k, v) in entries {
      obj.insert(k.clone(), serde_json::Value::String(v.clone()));
   }
   let text =
      serde_json::to_string(&serde_json::Value::Object(obj)).map_err(|_| HostError::Internal)?;

   let pid = std::process::id();
   let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
   let tmp = wasm_dir.join(format!("{filename}.{pid}.{seq}.tmp"));

   let mut opts = OpenOptions::new();
   opts.write(true).create_new(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt as _;
      opts.mode(0o600);
      opts.custom_flags(libc::O_NOFOLLOW);
   }
   let write_res = opts.open(&tmp).and_then(|mut f| {
      #[cfg(unix)]
      {
         use std::os::unix::fs::PermissionsExt as _;
         let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
      }
      f.write_all(text.as_bytes())
   });
   if write_res.is_err() {
      let _ = fs::remove_file(&tmp);
      return Err(HostError::Internal);
   }

   // Re-check target is not a symlink immediately before rename so we refuse
   // symlink replacement.
   if let Err(err) = reject_symlink_components(&canon_root, &filename) {
      let _ = fs::remove_file(&tmp);
      return Err(err);
   }
   if fs::rename(&tmp, &target).is_err() {
      let _ = fs::remove_file(&tmp);
      return Err(HostError::Internal);
   }
   Ok(())
}

fn queue_key(paths: &PhencordPaths, plugin_id: &str) -> Option<PathBuf> {
   let filename = encode_store_filename(plugin_id).ok()?;
   Some(
      paths
         .root
         .join(STORE_SUBDIR)
         .join(WASM_STORE_SUBDIR)
         .join(filename),
   )
}

/// Returns `true` when an async debounced write for `(paths.root, plugin_id)`
/// is still queued.
pub(crate) fn has_pending_write(paths: &PhencordPaths, plugin_id: &str) -> bool {
   let Some(key) = queue_key(paths, plugin_id) else {
      return false;
   };
   let (lock, _) = &*ASYNC_STORE_WRITER;
   lock
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .pending
      .contains_key(&key)
}

/// Enqueues a coalesced async disk write on a single lazy background writer
/// thread.
pub(crate) fn enqueue_async_store_write(
   paths: &PhencordPaths,
   plugin_id: &str,
   entries: BTreeMap<String, String>,
) -> Result<(), HostError> {
   validate_store_entries(&entries)?;
   let key = queue_key(paths, plugin_id).ok_or(HostError::InvalidArgument)?;
   // Symlink/containment checks are cached by `preload_stores` and re-verified
   // on the writer thread in `write_store_file_to`, keeping hot hooks strictly
   // zero-syscall.

   let (lock, cv) = &*ASYNC_STORE_WRITER;
   let should_spawn = {
      let mut q = lock.lock().unwrap_or_else(PoisonError::into_inner);
      q.pending
         .insert(key, (paths.clone(), plugin_id.to_owned(), entries));
      if q.started {
         false
      } else {
         q.started = true;
         true
      }
   };

   if should_spawn
      && std::thread::Builder::new()
         .name("phencord-wasm-store-writer".to_owned())
         .spawn(|| {
            let (lock, cv) = &*ASYNC_STORE_WRITER;
            loop {
               {
                  let mut q = lock.lock().unwrap_or_else(PoisonError::into_inner);
                  while q.pending.is_empty() {
                     q = cv.wait(q).unwrap_or_else(PoisonError::into_inner);
                  }
               }
               std::thread::sleep(Duration::from_millis(250));
               let batch = {
                  let mut q = lock.lock().unwrap_or_else(PoisonError::into_inner);
                  std::mem::take(&mut q.pending)
               };
               for (_, (p, id, data)) in batch {
                  if let Err(err) = write_store_file_to(&p, &id, &data) {
                     log::warn!("wasm_plugins: async store save failed for `{id}`: {err}");
                  }
               }
            }
         })
         .is_err()
   {
      let mut q = lock.lock().unwrap_or_else(PoisonError::into_inner);
      q.started = false;
      return Err(HostError::Internal);
   }
   cv.notify_one();
   Ok(())
}
