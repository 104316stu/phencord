//! Hot-reload file watcher for Phencord config and themes (explicitly excluding
//! `plugin-data/`).

use std::{
   fs,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      mpsc::{
         Receiver,
         RecvTimeoutError,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use notify::{
   Event,
   RecommendedWatcher,
   RecursiveMode,
   Watcher,
};
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   paths::{
      file_sha256_bytes,
      sha256_bytes,
   },
};

/// Quiet interval after the last relevant config/asset event before
/// triggering a hot-reload.
pub(crate) const DEBOUNCE_QUIET: Duration = Duration::from_millis(150);
/// Upper bound on how long continuous config/asset bursts may defer a reload.
pub(crate) const DEBOUNCE_MAX_DELAY: Duration = Duration::from_millis(600);
/// Longer quiet interval for `plugins/*.wasm` so multi-megabyte copies finish
/// before `wasmparser` inspects them.
pub(crate) const PLUGIN_DEBOUNCE_QUIET: Duration = Duration::from_millis(300);
/// Upper bound on how long continuous plugin-dir bursts may defer a rescan.
pub(crate) const PLUGIN_DEBOUNCE_MAX_DELAY: Duration = Duration::from_millis(1000);

/// Bitmask describing which subsystems need reloading after filesystem events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReloadScope(u8);

impl ReloadScope {
   pub(crate) const NONE: Self = Self(0);
   pub(crate) const CONFIG: Self = Self(1 << 0);
   pub(crate) const ASSETS: Self = Self(1 << 1);
   pub(crate) const PLUGINS: Self = Self(1 << 2);
   pub(crate) const ALL: Self = Self(Self::CONFIG.0 | Self::ASSETS.0 | Self::PLUGINS.0);

   pub(crate) const fn is_empty(self) -> bool {
      self.0 == 0
   }

   pub(crate) const fn contains(self, other: Self) -> bool {
      (self.0 & other.0) == other.0
   }

   #[allow(dead_code)]
   pub(crate) const fn union(self, other: Self) -> Self {
      Self(self.0 | other.0)
   }
}

impl std::ops::BitOr for ReloadScope {
   type Output = Self;

   fn bitor(self, rhs: Self) -> Self {
      Self(self.0 | rhs.0)
   }
}

impl std::ops::BitOrAssign for ReloadScope {
   fn bitor_assign(&mut self, rhs: Self) {
      self.0 |= rhs.0;
   }
}

/// Tracks the SHA-256 digest of the bytes Phencord last wrote to `config.json`
/// so the watcher suppresses duplicate reloads of our own saves without
/// swallowing subsequent external edits.
pub(crate) struct OwnWriteTracker {
   last_hash: Mutex<Option<[u8; 32]>>,
}

impl OwnWriteTracker {
   pub(crate) fn new() -> Self {
      Self {
         last_hash: Mutex::new(None),
      }
   }

   pub(crate) fn record_config(&self, cfg: &PhencordConfig) -> Option<[u8; 32]> {
      let digest = config_payload_hash(cfg);
      let mut guard = self
         .last_hash
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let prev = *guard;
      if let Some(hash) = digest {
         *guard = Some(hash);
      }
      prev
   }

   pub(crate) fn restore(&self, prev: Option<[u8; 32]>) {
      *self
         .last_hash
         .lock()
         .unwrap_or_else(PoisonError::into_inner) = prev;
   }

   pub(crate) fn current(&self) -> Option<[u8; 32]> {
      *self
         .last_hash
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
   }

   fn matches_file(&self, config_file: &Path) -> bool {
      let Some(expected) = self.current() else {
         return false;
      };
      file_sha256_bytes(config_file).ok() == Some(expected)
   }

   pub(crate) fn clear_if_matches(&self, expected: [u8; 32]) {
      let mut guard = self
         .last_hash
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      if *guard == Some(expected) {
         *guard = None;
      }
   }
}

static OWN_CONFIG_WRITE: LazyLock<OwnWriteTracker> = LazyLock::new(OwnWriteTracker::new);

fn config_payload_hash(cfg: &PhencordConfig) -> Option<[u8; 32]> {
   let mut payload = serde_json::to_string_pretty(cfg).ok()?;
   payload.push('\n');
   Some(sha256_bytes(payload.as_bytes()))
}

/// Records the digest of `cfg` right before Phencord saves `config.json` so the
/// watcher skips reloading while `config.json` still contains those exact
/// bytes. Returns the previous digest so callers can restore it if `save`
/// fails.
pub(crate) fn mark_self_config_write(cfg: &PhencordConfig) -> Option<[u8; 32]> {
   OWN_CONFIG_WRITE.record_config(cfg)
}

/// Restores the previously recorded own-write digest after a failed
/// `PhencordConfig::save`.
pub(crate) fn restore_self_config_write(prev: Option<[u8; 32]>) {
   OWN_CONFIG_WRITE.restore(prev);
}

fn is_config_atomic_tmp(p: &Path, root: &Path) -> bool {
   if p.parent() != Some(root) {
      return false;
   }
   p.file_name().and_then(|n| n.to_str()).is_some_and(|name| {
      name.starts_with("config.") && (name.ends_with(".tmp") || name.ends_with(".bak"))
   })
}

fn is_ignored_plugin_filename(name: &str) -> bool {
   name.starts_with(".plugins-builtin-")
      || name.starts_with('~')
      || name.starts_with('.')
      || name.eq_ignore_ascii_case("desktop.ini")
      || name.ends_with(".tmp")
      || name.ends_with(".part")
      || name.ends_with(".crdownload")
      || name.ends_with(".swp")
      || name.ends_with(".swx")
      || !name.ends_with(".wasm")
}

fn is_ignored_plugin_entry(p: &Path, plugins_dir: &Path) -> bool {
   let Ok(rel) = p.strip_prefix(plugins_dir) else {
      return false;
   };
   if rel.as_os_str().is_empty() {
      return false;
   }
   let mut comps = rel.components();
   let Some(first) = comps.next().and_then(|c| c.as_os_str().to_str()) else {
      return true;
   };
   match comps.next() {
      None => first != "builtin" && is_ignored_plugin_filename(first),
      Some(second) => {
         if comps.next().is_some() || first != "builtin" {
            return true;
         }
         second
            .as_os_str()
            .to_str()
            .is_none_or(is_ignored_plugin_filename)
      },
   }
}

struct RootPaths {
   paths:           PhencordPaths,
   plugin_data_dir: PathBuf,
   config_tmp:      PathBuf,
}

impl RootPaths {
   fn new(paths: PhencordPaths) -> Self {
      let plugin_data_dir = paths.root.join("plugin-data");
      let config_tmp = paths.config_file.with_extension("json.tmp");
      Self {
         paths,
         plugin_data_dir,
         config_tmp,
      }
   }

   fn ignores(&self, p: &Path) -> bool {
      is_ignored_under_root(p, &self.paths, &self.plugin_data_dir, &self.config_tmp)
   }

   fn is_config_or_root(&self, p: &Path) -> bool {
      p == self.paths.config_file || p == self.paths.root
   }

   fn is_plugins_path(&self, p: &Path) -> bool {
      let builtin = self.paths.builtin_plugins_dir();
      p == self.paths.plugins_dir
         || p.parent() == Some(&self.paths.plugins_dir)
         || p == builtin
         || p.parent() == Some(builtin.as_path())
   }
}

fn canonical_root_paths(paths: &PhencordPaths) -> Vec<RootPaths> {
   let Ok(canon_root) = fs::canonicalize(&paths.root) else {
      return Vec::new();
   };
   let mut out = Vec::new();
   if canon_root != paths.root {
      out.push(RootPaths::new(PhencordPaths::from_root(canon_root.clone())));
   }
   let stripped = phencord_common::windows_shell::strip_verbatim_prefix(&canon_root);
   if stripped != canon_root && stripped != paths.root {
      out.push(RootPaths::new(PhencordPaths::from_root(stripped)));
   }
   out
}

fn is_builtin_plugin_temp(p: &Path, plugins_dir: &Path) -> bool {
   let Ok(rel) = p.strip_prefix(plugins_dir) else {
      return false;
   };
   let Some(std::path::Component::Normal(first)) = rel.components().next() else {
      return false;
   };
   first.to_str().is_some_and(|name| {
      name.starts_with(".plugins-builtin-new.") || name.starts_with(".plugins-builtin-old.")
   })
}

fn is_ignored_under_root(
   p: &Path,
   paths: &PhencordPaths,
   plugin_data_dir: &Path,
   config_tmp: &Path,
) -> bool {
   p.starts_with(&paths.logs_dir)
      || p.starts_with(&paths.cache_dir)
      || p.starts_with(&paths.shadow_dir)
      || p.starts_with(plugin_data_dir)
      || is_builtin_plugin_temp(p, &paths.plugins_dir)
      || p == config_tmp
      || is_config_atomic_tmp(p, &paths.root)
      || is_ignored_plugin_entry(p, &paths.plugins_dir)
}

#[cfg(test)]
pub(crate) fn is_ignored_watcher_path(
   p: &Path,
   paths: &PhencordPaths,
   plugin_data_dir: &Path,
   config_tmp: &Path,
) -> bool {
   if is_ignored_under_root(p, paths, plugin_data_dir, config_tmp) {
      return true;
   }
   canonical_root_paths(paths).iter().any(|r| r.ignores(p))
}

fn classify_event(
   event: &Event,
   paths: &PhencordPaths,
   plugin_data_dir: &Path,
   config_tmp: &Path,
   alt_roots: &[RootPaths],
   own_writes: &OwnWriteTracker,
) -> ReloadScope {
   if event.need_rescan() {
      return ReloadScope::ALL;
   }

   let mut scope = ReloadScope::NONE;
   for p in &event.paths {
      if is_ignored_under_root(p, paths, plugin_data_dir, config_tmp)
         || alt_roots.iter().any(|r| r.ignores(p))
      {
         continue;
      }
      let is_plugins = p == &paths.plugins_dir
         || p.parent() == Some(&paths.plugins_dir)
         || alt_roots.iter().any(|r| r.is_plugins_path(p));
      if is_plugins {
         scope |= ReloadScope::PLUGINS;
         continue;
      }
      let is_cfg_or_root = p == &paths.config_file
         || p == &paths.root
         || alt_roots.iter().any(|r| r.is_config_or_root(p));
      if is_cfg_or_root {
         scope |= ReloadScope::CONFIG;
      } else {
         scope |= ReloadScope::ASSETS;
      }
   }

   if scope == ReloadScope::CONFIG && own_writes.matches_file(&paths.config_file) {
      return ReloadScope::NONE;
   }
   scope
}

#[cfg(test)]
pub(crate) fn classify_event_for_tests(
   event: &Event,
   paths: &PhencordPaths,
   own_writes: &OwnWriteTracker,
) -> ReloadScope {
   let plugin_data_dir = paths.root.join("plugin-data");
   let config_tmp = paths.config_file.with_extension("json.tmp");
   let alt_roots = canonical_root_paths(paths);
   classify_event(
      event,
      paths,
      &plugin_data_dir,
      &config_tmp,
      &alt_roots,
      own_writes,
   )
}

#[derive(Clone, Copy)]
struct PendingReload {
   first_event: Instant,
   last_event:  Instant,
   scope:       ReloadScope,
}

impl PendingReload {
   fn effective_window(self, quiet: Duration, max_delay: Duration) -> (Duration, Duration) {
      if self.scope.contains(ReloadScope::PLUGINS) {
         (
            PLUGIN_DEBOUNCE_QUIET.max(quiet),
            PLUGIN_DEBOUNCE_MAX_DELAY.max(max_delay),
         )
      } else {
         (quiet, max_delay)
      }
   }

   fn deadline(self, quiet: Duration, max_delay: Duration) -> Instant {
      let (eff_quiet, eff_max) = self.effective_window(quiet, max_delay);
      (self.last_event + eff_quiet).min(self.first_event + eff_max)
   }
}

pub(crate) trait EventStream {
   fn now(&self) -> Instant;
   fn recv(&mut self) -> Result<notify::Result<Event>, RecvTimeoutError>;
   fn recv_timeout(&mut self, timeout: Duration)
   -> Result<notify::Result<Event>, RecvTimeoutError>;
}

struct ChannelEventStream<'a> {
   rx: &'a Receiver<notify::Result<Event>>,
}

impl EventStream for ChannelEventStream<'_> {
   fn now(&self) -> Instant {
      Instant::now()
   }

   fn recv(&mut self) -> Result<notify::Result<Event>, RecvTimeoutError> {
      self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
   }

   fn recv_timeout(
      &mut self,
      timeout: Duration,
   ) -> Result<notify::Result<Event>, RecvTimeoutError> {
      self.rx.recv_timeout(timeout)
   }
}

fn flush_pending<F: FnMut(ReloadScope)>(
   paths: &PhencordPaths,
   own_writes: &OwnWriteTracker,
   scope: ReloadScope,
   on_reload: &mut F,
) {
   let mut effective = scope;
   if let Some(expected) = own_writes.current() {
      let disk = file_sha256_bytes(&paths.config_file).ok();
      if disk == Some(expected) {
         if effective == ReloadScope::CONFIG {
            return;
         }
         effective = ReloadScope(effective.0 & !ReloadScope::CONFIG.0);
      } else {
         own_writes.clear_if_matches(expected);
      }
   }
   if !effective.is_empty() {
      on_reload(effective);
   }
}

/// Trailing-debounce event loop with scoped reload bitmasks and bounded
/// maximum waits.
pub(crate) fn run_watcher_loop_with_stream_scoped<S, F>(
   stream: &mut S,
   paths: &PhencordPaths,
   own_writes: &OwnWriteTracker,
   quiet: Duration,
   max_delay: Duration,
   mut on_reload: F,
) where
   S: EventStream,
   F: FnMut(ReloadScope),
{
   let plugin_data_dir = paths.root.join("plugin-data");
   let config_tmp = paths.config_file.with_extension("json.tmp");
   let alt_roots = canonical_root_paths(paths);
   let mut pending: Option<PendingReload> = None;

   loop {
      let received = match pending {
         None => stream.recv(),
         Some(p) => {
            let wait = p
               .deadline(quiet, max_delay)
               .saturating_duration_since(stream.now());
            if wait.is_zero() {
               Err(RecvTimeoutError::Timeout)
            } else {
               stream.recv_timeout(wait)
            }
         },
      };

      match received {
         Ok(Ok(event)) => {
            let scope = classify_event(
               &event,
               paths,
               &plugin_data_dir,
               &config_tmp,
               &alt_roots,
               own_writes,
            );
            if scope.is_empty() {
               continue;
            }
            let now = stream.now();
            let next = match pending {
               Some(mut prev) => {
                  prev.last_event = now;
                  prev.scope |= scope;
                  prev
               },
               None => {
                  PendingReload {
                     first_event: now,
                     last_event: now,
                     scope,
                  }
               },
            };
            let (_, eff_max) = next.effective_window(quiet, max_delay);
            if now >= next.first_event + eff_max {
               pending = None;
               flush_pending(paths, own_writes, next.scope, &mut on_reload);
            } else {
               pending = Some(next);
            }
         },
         Ok(Err(err)) => {
            log::warn!("watcher: filesystem watch error: {err}");
         },
         Err(RecvTimeoutError::Timeout) => {
            if let Some(p) = pending.take() {
               flush_pending(paths, own_writes, p.scope, &mut on_reload);
            }
         },
         Err(RecvTimeoutError::Disconnected) => break,
      }
   }
}

/// Unscoped compatibility wrapper around
/// [`run_watcher_loop_with_stream_scoped`].
#[cfg(test)]
pub(crate) fn run_watcher_loop_with_stream<S, F>(
   stream: &mut S,
   paths: &PhencordPaths,
   own_writes: &OwnWriteTracker,
   quiet: Duration,
   max_delay: Duration,
   mut on_reload: F,
) where
   S: EventStream,
   F: FnMut(),
{
   run_watcher_loop_with_stream_scoped(stream, paths, own_writes, quiet, max_delay, |_| {
      on_reload();
   });
}

pub(crate) fn run_watcher_loop_scoped<F>(
   rx: &Receiver<notify::Result<Event>>,
   paths: &PhencordPaths,
   own_writes: &OwnWriteTracker,
   quiet: Duration,
   max_delay: Duration,
   on_reload: F,
) where
   F: FnMut(ReloadScope),
{
   let mut stream = ChannelEventStream { rx };
   run_watcher_loop_with_stream_scoped(&mut stream, paths, own_writes, quiet, max_delay, on_reload);
}

#[cfg(test)]
pub(crate) fn run_watcher_loop<F>(
   rx: &Receiver<notify::Result<Event>>,
   paths: &PhencordPaths,
   own_writes: &OwnWriteTracker,
   quiet: Duration,
   max_delay: Duration,
   mut on_reload: F,
) where
   F: FnMut(),
{
   run_watcher_loop_scoped(rx, paths, own_writes, quiet, max_delay, |_| on_reload());
}

pub(crate) fn handle_plugins_only_reload(paths: &PhencordPaths) {
   let load_gen = crate::wasm_bridge::next_config_gen();
   match PhencordConfig::load_or_default(&paths.config_file) {
      Ok(cfg) => {
         crate::wasm_bridge::enqueue_rescan(
            paths.clone(),
            Some((load_gen, std::sync::Arc::new(cfg))),
         );
      },
      Err(err) => {
         log::warn!(
            "watcher: config read failed during plugin rescan, keeping last known good config: {err}"
         );
         crate::wasm_bridge::enqueue_rescan(paths.clone(), None);
      },
   }
}

pub(crate) fn spawn_file_watcher(paths: PhencordPaths) {
   let _ = std::thread::Builder::new()
      .name("phencord-watcher".to_owned())
      .spawn(move || {
         let (tx, rx) = std::sync::mpsc::channel();
         let Ok(mut watcher) = RecommendedWatcher::new(
            move |res| {
               let _ = tx.send(res);
            },
            notify::Config::default(),
         ) else {
            log::warn!("watcher: failed to create file watcher");
            return;
         };

         let _ = watcher.watch(&paths.root, RecursiveMode::Recursive);
         log::info!("watcher: watching {} for hot-reload", paths.root.display());

         run_watcher_loop_scoped(
            &rx,
            &paths,
            &OWN_CONFIG_WRITE,
            DEBOUNCE_QUIET,
            DEBOUNCE_MAX_DELAY,
            |scope| {
               log::info!("watcher: change detected ({scope:?}), hot-reloading");
               if scope.contains(ReloadScope::CONFIG) || scope.contains(ReloadScope::ASSETS) {
                  crate::apply_all_user_config_scoped(&paths, scope);
                  crate::ui_tap::request_theme_repaint();
                  crate::native_input::schedule_ui_refresh();
               } else if scope.contains(ReloadScope::PLUGINS) {
                  handle_plugins_only_reload(&paths);
               }
            },
         );
      });
}

#[cfg(all(test, unix))]
mod tests {
   use std::os::unix::fs::symlink;

   use notify::{
      EventKind,
      event::ModifyKind,
   };

   use super::*;
   use crate::watcher_tests::{
      FakeEventStream,
      cfg_with_plugin,
      path_event,
   };

   struct SymlinkTempHome {
      base:  PathBuf,
      canon: PhencordPaths,
      paths: PhencordPaths,
   }

   impl SymlinkTempHome {
      fn new() -> Self {
         use std::sync::atomic::{
            AtomicU64,
            Ordering,
         };
         static SEQ: AtomicU64 = AtomicU64::new(1);
         let seq = SEQ.fetch_add(1, Ordering::Relaxed);
         let base = std::env::temp_dir().join(format!(
            "phencord-watcher-symlink-{}-{seq}",
            std::process::id()
         ));
         let _ = fs::remove_dir_all(&base);
         let real_root = base.join("real");
         let link_root = base.join("link");
         let real_paths = PhencordPaths::from_root(real_root.clone());
         real_paths.ensure_dirs().expect("create real dirs");
         fs::create_dir_all(real_root.join("plugin-data")).expect("create plugin-data");
         symlink(&real_root, &link_root).expect("create symlink root");
         let canon_root = fs::canonicalize(&link_root).expect("canonicalize link root");
         assert_ne!(canon_root, link_root);
         Self {
            base,
            canon: PhencordPaths::from_root(canon_root),
            paths: PhencordPaths::from_root(link_root),
         }
      }
   }

   impl Drop for SymlinkTempHome {
      fn drop(&mut self) {
         let _ = fs::remove_dir_all(&self.base);
      }
   }

   #[test]
   fn symlinked_home_ignores_canonical_excluded_paths_and_suppresses_own_save() {
      let tmp = SymlinkTempHome::new();
      let plugin_data = tmp.paths.root.join("plugin-data");
      let config_tmp = tmp.paths.config_file.with_extension("json.tmp");

      for ignored in [
         tmp.canon.root.join("plugin-data").join("state.json"),
         tmp.canon.logs_dir.join("phencord.log"),
         tmp.canon.cache_dir.join("sigscan.json"),
         tmp.canon.shadow_dir.join("copy.bin"),
         tmp.canon.config_file.with_extension("json.tmp"),
         tmp.canon.root.join("config.42.1.tmp"),
         tmp.canon.root.join("config.42.1.bak"),
         tmp.canon.plugins_dir.join(".plugins-builtin-new.1.2.abcd"),
         tmp.canon
            .plugins_dir
            .join(".plugins-builtin-new.1.2.abcd")
            .join("vcNarrator.wasm"),
         tmp.canon
            .plugins_dir
            .join(".plugins-builtin-old.1.3.ef01")
            .join("plugins-manifest.json"),
      ] {
         assert!(
            is_ignored_watcher_path(&ignored, &tmp.paths, &plugin_data, &config_tmp),
            "expected canonical {} to be ignored under symlinked root {}",
            ignored.display(),
            tmp.paths.root.display()
         );
      }

      for watched in [
         tmp.canon.config_file.clone(),
         tmp.canon.themes_dir.join("custom.theme.css"),
         tmp.canon.plugins_dir.join("builtin").join("demo.wasm"),
         tmp.canon.plugins_dir.join("user.wasm"),
      ] {
         assert!(
            !is_ignored_watcher_path(&watched, &tmp.paths, &plugin_data, &config_tmp),
            "expected canonical {} to remain watched",
            watched.display()
         );
      }

      let own = OwnWriteTracker::new();
      let own_cfg = cfg_with_plugin("clearURLs", true);
      own.record_config(&own_cfg);
      own_cfg.save(&tmp.paths.config_file).unwrap();

      let mut stream = FakeEventStream::new(1500);
      stream.push(
         10,
         path_event(
            EventKind::Modify(ModifyKind::Any),
            tmp.canon.root.join("plugin-data").join("state.json"),
         ),
      );
      stream.push(
         20,
         path_event(
            EventKind::Modify(ModifyKind::Any),
            tmp.canon.config_file.clone(),
         ),
      );
      stream.push(
         500,
         path_event(
            EventKind::Modify(ModifyKind::Any),
            tmp.canon.themes_dir.join("custom.theme.css"),
         ),
      );

      let mut reloads = 0usize;
      run_watcher_loop_with_stream(
         &mut stream,
         &tmp.paths,
         &own,
         DEBOUNCE_QUIET,
         DEBOUNCE_MAX_DELAY,
         || reloads += 1,
      );
      assert_eq!(reloads, 1);
   }

   #[test]
   fn symlinked_home_classifies_canonical_plugins_and_ignores_temp_files() {
      let tmp = SymlinkTempHome::new();
      let own = OwnWriteTracker::new();

      let wasm_ev = path_event(
         EventKind::Modify(ModifyKind::Any),
         tmp.canon.plugins_dir.join("demo.wasm"),
      );
      assert_eq!(
         classify_event_for_tests(&wasm_ev, &tmp.paths, &own),
         ReloadScope::PLUGINS
      );

      for ignored in [
         tmp.canon.plugins_dir.join("demo.wasm.tmp"),
         tmp.canon.plugins_dir.join(".plugins-builtin-abc"),
         tmp.canon
            .plugins_dir
            .join(".plugins-builtin-abc")
            .join("x.wasm"),
         tmp.canon.plugins_dir.join("sub").join("nested.wasm"),
         tmp.canon.root.join("plugin-data").join("demo.json"),
      ] {
         let ev = path_event(EventKind::Modify(ModifyKind::Any), ignored.clone());
         assert_eq!(
            classify_event_for_tests(&ev, &tmp.paths, &own),
            ReloadScope::NONE,
            "expected canonical {} to be ignored",
            ignored.display()
         );
      }
   }
}

#[cfg(test)]
mod scope_tests {
   use notify::{
      EventKind,
      event::{
         CreateKind,
         ModifyKind,
         RenameMode,
      },
   };

   use super::*;
   use crate::watcher_tests::{
      FakeEventStream,
      TempPaths,
      path_event,
   };

   #[test]
   fn reload_scope_isolates_assets_config_and_plugins() {
      let tmp = TempPaths::new("scope_isolate");
      let own = OwnWriteTracker::new();

      let theme_ev = path_event(
         EventKind::Modify(ModifyKind::Any),
         tmp.paths.themes_dir.join("foo.theme.css"),
      );
      assert_eq!(
         classify_event_for_tests(&theme_ev, &tmp.paths, &own),
         ReloadScope::ASSETS
      );

      let qcss_ev = path_event(
         EventKind::Modify(ModifyKind::Any),
         tmp.paths.root.join("quickcss.css"),
      );
      assert_eq!(
         classify_event_for_tests(&qcss_ev, &tmp.paths, &own),
         ReloadScope::ASSETS
      );

      let cfg_ev = path_event(
         EventKind::Modify(ModifyKind::Any),
         tmp.paths.config_file.clone(),
      );
      assert_eq!(
         classify_event_for_tests(&cfg_ev, &tmp.paths, &own),
         ReloadScope::CONFIG
      );

      let wasm_ev = path_event(
         EventKind::Create(CreateKind::Any),
         tmp.paths.plugins_dir.join("demo.wasm"),
      );
      assert_eq!(
         classify_event_for_tests(&wasm_ev, &tmp.paths, &own),
         ReloadScope::PLUGINS
      );

      let dir_ev = path_event(
         EventKind::Modify(ModifyKind::Any),
         tmp.paths.plugins_dir.clone(),
      );
      assert_eq!(
         classify_event_for_tests(&dir_ev, &tmp.paths, &own),
         ReloadScope::PLUGINS
      );

      for ignored in [
         tmp.paths.plugins_dir.join("demo.wasm.tmp"),
         tmp.paths.plugins_dir.join("demo.wasm.part"),
         tmp.paths.plugins_dir.join("demo.wasm.crdownload"),
         tmp.paths.plugins_dir.join("demo.wasm.swp"),
         tmp.paths.plugins_dir.join("demo.wasm.swx"),
         tmp.paths.plugins_dir.join("~demo.wasm"),
         tmp.paths.plugins_dir.join(".DS_Store"),
         tmp.paths.plugins_dir.join("desktop.ini"),
         tmp.paths.plugins_dir.join(".plugins-builtin-123"),
         tmp.paths
            .plugins_dir
            .join(".plugins-builtin-123")
            .join("a.wasm"),
         tmp.paths.plugins_dir.join("README.md"),
         tmp.paths.plugins_dir.join("sub").join("nested.wasm"),
         tmp.paths.root.join("plugin-data").join("demo.json"),
      ] {
         let ev = path_event(EventKind::Modify(ModifyKind::Any), ignored.clone());
         assert_eq!(
            classify_event_for_tests(&ev, &tmp.paths, &own),
            ReloadScope::NONE,
            "expected {} to be ignored",
            ignored.display()
         );
      }
   }

   #[test]
   fn atomic_plugin_rename_uses_plugin_debounce_window() {
      let tmp = TempPaths::new("plugin_rename");
      let own = OwnWriteTracker::new();
      let mut stream = FakeEventStream::new(2000);
      let clock = stream.clock();

      stream.push(
         10,
         path_event(
            EventKind::Create(CreateKind::Any),
            tmp.paths.plugins_dir.join("demo.wasm.tmp"),
         ),
      );
      stream.push(
         50,
         path_event(
            EventKind::Modify(ModifyKind::Name(RenameMode::To)),
            tmp.paths.plugins_dir.join("demo.wasm"),
         ),
      );
      stream.push(
         120,
         path_event(
            EventKind::Modify(ModifyKind::Any),
            tmp.paths.plugins_dir.join("demo.wasm"),
         ),
      );

      let mut flushes = Vec::new();
      run_watcher_loop_with_stream_scoped(
         &mut stream,
         &tmp.paths,
         &own,
         DEBOUNCE_QUIET,
         DEBOUNCE_MAX_DELAY,
         |scope| flushes.push((clock.get(), scope)),
      );

      assert_eq!(flushes, vec![(420, ReloadScope::PLUGINS)]);
   }

   #[test]
   fn plugin_burst_flushes_at_plugin_max_delay() {
      let tmp = TempPaths::new("plugin_burst");
      let own = OwnWriteTracker::new();
      let mut stream = FakeEventStream::new(2500);
      let clock = stream.clock();

      // Continuous writes every 100 ms from t=0..1200ms should flush at 1000ms.
      for i in 0..=12u64 {
         stream.push(
            i * 100,
            path_event(
               EventKind::Modify(ModifyKind::Any),
               tmp.paths.plugins_dir.join("big.wasm"),
            ),
         );
      }

      let mut flushes = Vec::new();
      run_watcher_loop_with_stream_scoped(
         &mut stream,
         &tmp.paths,
         &own,
         DEBOUNCE_QUIET,
         DEBOUNCE_MAX_DELAY,
         |scope| flushes.push((clock.get(), scope)),
      );

      assert_eq!(flushes, vec![
         (1000, ReloadScope::PLUGINS),
         (1500, ReloadScope::PLUGINS)
      ]);
   }

   #[test]
   fn plugins_only_reload_preserves_enabled_config_on_corrupt_config_json() {
      let _lock = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      crate::plugins::reset_for_tests();
      crate::wasm_bridge::reset_for_tests();

      let tmp = TempPaths::new("corrupt_cfg_rescan");
      let mut cfg = PhencordConfig::default();
      cfg.plugins.insert("disableCallIdle".to_owned(), true);
      cfg.save(&tmp.paths.config_file).unwrap();
      fs::write(
         tmp.paths.plugins_dir.join("disableCallIdle.wasm"),
         b"\x00asm\x0d\x00\x01\x00",
      )
      .unwrap();

      // Seed bridge with valid config containing an enabled plugin.
      crate::wasm_bridge::enqueue_rescan(
         tmp.paths.clone(),
         Some((
            crate::wasm_bridge::next_config_gen(),
            std::sync::Arc::new(cfg),
         )),
      );
      crate::wasm_bridge::drain_worker_for_tests();
      assert_eq!(
         crate::wasm_bridge::current_config_for_tests()
            .plugins
            .get("disableCallIdle"),
         Some(&true)
      );

      // Corrupt config.json and trigger a PLUGINS-only watcher flush.
      fs::write(&tmp.paths.config_file, b"{corrupt json").unwrap();
      handle_plugins_only_reload(&tmp.paths);
      crate::wasm_bridge::drain_worker_for_tests();

      assert_eq!(
         crate::wasm_bridge::current_config_for_tests()
            .plugins
            .get("disableCallIdle"),
         Some(&true),
         "corrupt config.json must not wipe last known good plugin config"
      );

      crate::plugins::reset_for_tests();
      crate::wasm_bridge::reset_for_tests();
   }
}
