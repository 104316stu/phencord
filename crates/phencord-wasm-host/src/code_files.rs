//! Compiled plugins, each in a file of its own that is mapped when the plugin
//! starts. So its code takes memory only where it runs, and none that the
//! system could not have back.
//!
//! Wasmtime maps files as well, but keeps every one of them open. macOS gives a
//! program 256 files, and Discord needs a hundred itself.

use std::{
   collections::HashSet,
   fs::{
      self,
      File,
   },
   hash::{
      Hash,
      Hasher,
   },
   io::{
      BufRead,
      BufReader,
      Read,
   },
   mem,
   path::{
      Path,
      PathBuf,
   },
   ptr::NonNull,
   sync::{
      Mutex,
      MutexGuard,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      Duration,
      SystemTime,
   },
};

use anyhow::{
   Context,
   Result,
   ensure,
};
use memmap2::Mmap;
use phencord_common::private_file::{
   is_symlink,
   write_private_atomic,
};
use sha2::{
   Digest,
   Sha256,
};
use wasmtime::{
   Engine,
   component::Component,
};

/// Part of every file's name, goes up when the files get another layout.
const FORMAT_VERSION: u32 = 1;
/// SHA-256 of the compiled plugin, it ends the file.
const DIGEST_LEN: usize = 32;
/// A file is checked in pieces, all of it at once would take fresh memory.
const PIECE_LEN: usize = 64 * 1024;
/// Above this size the longest unused files go.
pub(crate) const SIZE_LIMIT: u64 = 256 * 1024 * 1024;
/// Every update leaves the files of the plugins before it.
const UNUSED_LIMIT: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// A file in use says so once in a while, with the time of its last change.
const TOUCH_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

pub(crate) struct CodeFiles {
   dir:                 PathBuf,
   /// What runs in this process, maybe for weeks.
   in_use:              Mutex<HashSet<PathBuf>>,
   has_warned:          AtomicBool,
   #[cfg(test)]
   pub(crate) compiled: std::sync::atomic::AtomicUsize,
}

impl CodeFiles {
   /// Keeps the files in `dir`, private to the user, because what lies there
   /// is run. Therefore a symlink in its place is refused.
   pub(crate) fn open(dir: &Path) -> Result<Self> {
      fs::create_dir_all(dir).with_context(|| format!("failed to create {}", dir.display()))?;
      let is_dir = fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir());
      ensure!(is_dir, "{} is no directory", dir.display());
      #[cfg(unix)]
      {
         use std::os::unix::fs::PermissionsExt;
         fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .with_context(|| format!("failed to set permissions on {}", dir.display()))?;
      }
      Ok(Self {
         dir:                   dir.to_path_buf(),
         in_use:                Mutex::default(),
         has_warned:            AtomicBool::new(false),
         #[cfg(test)]
         compiled:              Default::default(),
      })
   }

   /// The plugin with the bytes `wasm`, whose digest is `sha256`. It is
   /// compiled when there is no good file of it.
   pub(crate) fn load(
      &self,
      engine: &Engine,
      wasm: &[u8],
      sha256: &[u8; 32],
   ) -> wasmtime::Result<Component> {
      let path = self.path(engine, sha256);
      if let Ok(component) = self.map(engine, &path) {
         return Ok(component);
      }
      let compiled = self.compile(engine, wasm)?;
      let written = write(&path, &compiled);
      // Also when it could not be written: Windows may not let go of a file
      // that another Discord runs, which has just written the same.
      self.map(engine, &path).or_else(|unmapped| {
         if !self.has_warned.swap(true, Ordering::Relaxed) {
            let reason = written.err().unwrap_or(unmapped);
            log::warn!("compiled plugins stay in memory: {reason:#}");
         }
         from_memory(engine, &compiled)
      })
   }

   /// Compiles a plugin for the next start.
   pub(crate) fn prepare(&self, engine: &Engine, wasm: &[u8], sha256: &[u8; 32]) -> Result<()> {
      let path = self.path(engine, sha256);
      if open_whole(&path).is_err() {
         write(&path, &self.compile(engine, wasm)?)?;
      }
      Ok(())
   }

   /// Maps the compiled plugin at `path`. It stays mapped until Discord ends,
   /// as plugins do even when they are switched off.
   #[allow(unsafe_code)]
   fn map(&self, engine: &Engine, path: &Path) -> Result<Component> {
      let file = open_whole(path)?;
      mark_used(path);
      // SAFETY: only this user writes to the directory. Nobody changes a file
      // there, a new one takes its place, and that leaves the mapped one alone.
      let mapped = unsafe { Mmap::map(&file) }?;
      let code = mapped.split_last_chunk::<DIGEST_LEN>();
      let (code, _) = code.with_context(|| format!("{} is too short", path.display()))?;
      // SAFETY: nobody else has this mapping, and when it holds a plugin it is
      // there for good. It is what `write` has made of a compiled one. Wasmtime
      // itself refuses the code of an engine with other settings.
      let component = unsafe { Component::deserialize_raw(engine, NonNull::from(code)) }?;
      mem::forget(mapped);
      self.in_use().insert(path.to_path_buf());
      Ok(component)
   }

   /// Removes files that nobody has used for long, and those unused for the
   /// longest time until the rest takes `size_limit` bytes.
   pub(crate) fn prune(&self, size_limit: u64) {
      let entries = fs::read_dir(&self.dir).into_iter().flatten().flatten();
      let mut files: Vec<(Duration, u64, PathBuf)> = entries
         .filter_map(|entry| {
            let meta = entry.metadata().ok().filter(fs::Metadata::is_file)?;
            Some((age(&meta), meta.len(), entry.path()))
         })
         .collect();
      files.sort_unstable_by(|a, b| b.cmp(a));
      let mut size: u64 = files.iter().map(|(_, len, _)| len).sum();
      let in_use = self.in_use();
      for (age, len, path) in files {
         if age < UNUSED_LIMIT && size <= size_limit {
            break;
         }
         // Windows may keep a file that another Discord runs.
         if !in_use.contains(&path) && fs::remove_file(path).is_ok() {
            size -= len;
         }
      }
   }

   fn in_use(&self) -> MutexGuard<'_, HashSet<PathBuf>> {
      self.in_use.lock().unwrap_or_else(PoisonError::into_inner)
   }

   /// Where the plugin lies that `engine` compiles from the bytes with this
   /// digest.
   pub(crate) fn path(&self, engine: &Engine, sha256: &[u8; 32]) -> PathBuf {
      let mut key = Key(Sha256::new());
      FORMAT_VERSION.hash(&mut key);
      sha256.hash(&mut key);
      engine.precompile_compatibility_hash().hash(&mut key);
      let digest = key.0.finalize();
      let name: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
      self.dir.join(name + ".cwasm")
   }

   fn compile(&self, engine: &Engine, wasm: &[u8]) -> wasmtime::Result<Vec<u8>> {
      #[cfg(test)]
      self.compiled.fetch_add(1, Ordering::Relaxed);
      engine.precompile_component(wasm)
   }
}

/// Takes in what tells two engines apart. Rust's own hasher may give other
/// numbers in the next version.
struct Key(Sha256);

impl Hasher for Key {
   fn write(&mut self, bytes: &[u8]) {
      self.0.update(bytes.len().to_le_bytes());
      self.0.update(bytes);
   }

   /// Nobody asks, the whole digest is the key.
   fn finish(&self) -> u64 {
      0
   }
}

fn write(path: &Path, compiled: &[u8]) -> Result<()> {
   write_private_atomic(path, &[compiled, &Sha256::digest(compiled)].concat())
}

#[allow(unsafe_code)]
fn from_memory(engine: &Engine, compiled: &[u8]) -> wasmtime::Result<Component> {
   // SAFETY: `engine` has just compiled it.
   unsafe { Component::deserialize(engine, compiled) }
}

/// Opens the file at `path` if it still holds all that was written to it.
fn open_whole(path: &Path) -> Result<File> {
   // Windows has no flag for that.
   ensure!(!is_symlink(path), "{} is a symlink", path.display());
   let mut options = File::options();
   options.read(true);
   #[cfg(unix)]
   {
      use std::os::unix::fs::OpenOptionsExt;
      options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
   }
   let file = options.open(path)?;
   // Of this file, another one may have taken its place by now.
   let meta = file.metadata()?;
   ensure!(meta.is_file(), "{} is no file", path.display());
   let mut left = (meta.len() as usize).saturating_sub(DIGEST_LEN);
   let mut pieces = BufReader::with_capacity(PIECE_LEN, &file);
   let mut digest = Sha256::new();
   while left > 0 {
      let piece = pieces.fill_buf()?;
      let len = piece.len().min(left);
      ensure!(len > 0, "{} is too short", path.display());
      digest.update(&piece[..len]);
      pieces.consume(len);
      left -= len;
   }
   let mut written = Vec::new();
   pieces.read_to_end(&mut written)?;
   let is_whole = written == digest.finalize().as_slice();
   ensure!(is_whole, "{} is damaged", path.display());
   Ok(file)
}

fn mark_used(path: &Path) {
   let marked = fs::metadata(path).and_then(|meta| {
      if age(&meta) < TOUCH_INTERVAL {
         return Ok(());
      }
      let file = File::options().write(true).open(path)?;
      file.set_modified(SystemTime::now())
   });
   if let Err(e) = marked {
      log::debug!("{} is not marked as used: {e}", path.display());
   }
}

/// Time since the last change, none if that lies in the future.
fn age(meta: &fs::Metadata) -> Duration {
   let changed = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
   changed.elapsed().unwrap_or_default()
}
