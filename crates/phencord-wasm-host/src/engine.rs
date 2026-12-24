//! Lazy Pulley64 Wasmtime engine builder and idle-parked epoch watchdog.

#![forbid(unsafe_code)]

use std::{
   fs,
   path::Path,
   sync::{
      Arc,
      Condvar,
      Mutex,
      atomic::{
         AtomicBool,
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
   thread::{
      self,
      JoinHandle,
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
use phencord_common::private_file::is_symlink;
use wasmtime::{
   Cache,
   CacheConfig,
   Config,
   Engine,
};

use crate::limits::MAX_DISCOVERED_PLUGINS;

/// Wall-clock interval between epoch increments while at least one WASM call is
/// in flight.
pub const EPOCH_TICK_INTERVAL: Duration = Duration::from_millis(10);
/// How long the watchdog stays awake after the last call.
const EPOCH_LINGER: Duration = Duration::from_millis(50);

/// Compiled plugins above this size are dropped, the longest unused first.
const COMPILE_CACHE_SOFT_LIMIT_BYTES: u64 = 256 * 1024 * 1024;
/// Zstandard level of compiled plugins.
const COMPRESSION_LEVEL: i32 = 3;

/// Builds a Wasmtime `Engine` targeting the `pulley64` optimizing bytecode
/// interpreter.
///
/// Zero executable memory mappings, zero process-wide signal handlers, zero
/// WASI/async fibers.
pub fn build_pulley_engine() -> Result<Engine> {
   build_pulley_engine_with_cache(None)
}

/// Same as [`build_pulley_engine`], and keeps compiled components in
/// `cache_dir`, so that a plugin is compiled once and loaded from then on.
///
/// Without a usable directory the engine compiles every time.
pub fn build_pulley_engine_with_cache(cache_dir: Option<&Path>) -> Result<Engine> {
   build_engine(usable_compile_cache(cache_dir))
}

fn usable_compile_cache(dir: Option<&Path>) -> Option<Cache> {
   open_compile_cache(dir?)
      .inspect_err(|e| {
         log::warn!("wasm compile cache is off: {e:#}");
      })
      .ok()
}

/// Opens the compile cache in `dir`, private to the user.
///
/// Wasmtime trusts what it reads from there, therefore a symlink in place of
/// the directory is refused. Its cache worker lowers its own priority with
/// `nice(3)`, which on macOS raises the nice value of the whole process.
pub(crate) fn open_compile_cache(dir: &Path) -> Result<Cache> {
   if is_symlink(dir) {
      bail!("{} is a symlink", dir.display());
   }
   fs::create_dir_all(dir).with_context(|| format!("failed to create {}", dir.display()))?;
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
         .with_context(|| format!("failed to set permissions on {}", dir.display()))?;
   }
   let mut cfg = CacheConfig::new();
   cfg.with_directory(dir)
      .with_files_total_size_soft_limit(COMPILE_CACHE_SOFT_LIMIT_BYTES)
      // One usage event per plugin at start-up, the default of 16 drops them.
      .with_worker_event_queue_size(MAX_DISCOVERED_PLUGINS as u64)
      // The default would compress all plugins again at the 256th start-up, and
      // they would load slower from then on.
      .with_optimized_compression_level(COMPRESSION_LEVEL)
      .with_baseline_compression_level(COMPRESSION_LEVEL);
   Ok(Cache::new(cfg)?)
}

pub(crate) fn build_engine(cache: Option<Cache>) -> Result<Engine> {
   let mut cfg = Config::new();
   cfg.target("pulley64")?;
   cfg.wasm_component_model(true);
   cfg.consume_fuel(true);
   cfg.epoch_interruption(true);
   cfg.signals_based_traps(false);
   cfg.memory_guard_size(0);
   cfg.memory_reservation(0);
   cfg.memory_reservation_for_growth(1024 * 1024);
   cfg.memory_init_cow(false);
   cfg.memory_guaranteed_dense_image_size(0);
   cfg.max_wasm_stack(256 * 1024);
   // The `threads` Wasmtime feature is intentionally omitted, disabling core
   // wasm threads.
   cfg.wasm_shared_everything_threads(false);
   cfg.wasm_multi_memory(false);
   cfg.wasm_memory64(false);
   cfg.wasm_relaxed_simd(false);
   cfg.wasm_tail_call(false);
   cfg.debug_info(false);
   cfg.cache(cache);
   Ok(Engine::new(&cfg)?)
}

#[derive(Default)]
struct WatchdogState {
   stop: bool,
}

struct WatchdogShared {
   engine:     Engine,
   state:      Mutex<WatchdogState>,
   in_flight:  AtomicUsize,
   /// The thread waits to be woken for the next call.
   is_parked:  AtomicBool,
   cv:         Condvar,
   tick_count: AtomicU64,
}

/// Lazily spawned watchdog thread that ticks the engine epoch only while calls
/// are active.
///
/// Parks on a `Condvar` once no call was active for [`EPOCH_LINGER`] (zero idle
/// wakeups/sec). Calls that follow each other closely, as in a frame, do not
/// wake it each time.
pub struct EpochWatchdog {
   shared: Arc<WatchdogShared>,
   thread: Option<JoinHandle<()>>,
}

impl EpochWatchdog {
   /// Spawns the `"phencord-wasm-epoch"` watchdog thread bound to `engine`.
   pub fn new(engine: Engine) -> Result<Self> {
      let shared = Arc::new(WatchdogShared {
         engine,
         state: Mutex::new(WatchdogState::default()),
         in_flight: AtomicUsize::new(0),
         is_parked: AtomicBool::new(false),
         cv: Condvar::new(),
         tick_count: AtomicU64::new(0),
      });
      let worker_shared = Arc::clone(&shared);
      let thread = thread::Builder::new()
         .name("phencord-wasm-epoch".to_owned())
         .spawn(move || watchdog_loop(worker_shared))?;
      Ok(Self {
         shared,
         thread: Some(thread),
      })
   }

   /// Marks one guest call as in-flight and wakes the watchdog if it was idle.
   pub fn enter(&self) -> InFlightGuard<'_> {
      self.shared.in_flight.fetch_add(1, Ordering::SeqCst);
      if self.shared.is_parked.load(Ordering::SeqCst) {
         // The thread holds the lock from before it looks at `in_flight` for
         // the last time until it waits, so this cannot come too early.
         let _guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
         self.shared.cv.notify_one();
      }
      InFlightGuard {
         shared: &self.shared,
      }
   }

   /// Returns the current number of active in-flight guest calls.
   pub fn in_flight(&self) -> usize {
      self.shared.in_flight.load(Ordering::SeqCst)
   }

   /// Returns the total number of epoch increments performed by this watchdog.
   pub fn tick_count(&self) -> u64 {
      self.shared.tick_count.load(Ordering::Relaxed)
   }
}

impl Drop for EpochWatchdog {
   fn drop(&mut self) {
      let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
      guard.stop = true;
      self.shared.cv.notify_all();
      drop(guard);

      if let Some(handle) = self.thread.take() {
         let _ = handle.join();
      }
   }
}

/// RAII guard decrementing the watchdog `in_flight` count when a guest call
/// finishes or unwinds.
pub struct InFlightGuard<'a> {
   shared: &'a WatchdogShared,
}

impl Drop for InFlightGuard<'_> {
   fn drop(&mut self) {
      self.shared.in_flight.fetch_sub(1, Ordering::SeqCst);
   }
}

fn watchdog_loop(shared: Arc<WatchdogShared>) {
   let mut guard = shared.state.lock().unwrap_or_else(|e| e.into_inner());
   loop {
      // Park indefinitely while idle so zero timer wakeups occur.
      shared.is_parked.store(true, Ordering::SeqCst);
      while shared.in_flight.load(Ordering::SeqCst) == 0 && !guard.stop {
         guard = shared.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
      }
      shared.is_parked.store(false, Ordering::SeqCst);

      let mut last_call = Instant::now();
      let mut next_tick = last_call + EPOCH_TICK_INTERVAL;
      loop {
         if guard.stop {
            return;
         }
         let now = Instant::now();
         if now >= next_tick {
            if shared.in_flight.load(Ordering::SeqCst) > 0 {
               shared.engine.increment_epoch();
               shared.tick_count.fetch_add(1, Ordering::Relaxed);
               last_call = now;
            } else if now.saturating_duration_since(last_call) >= EPOCH_LINGER {
               break;
            }
            next_tick = now + EPOCH_TICK_INTERVAL;
         }
         let wait_for = next_tick.saturating_duration_since(now);
         let (next_guard, _) = shared
            .cv
            .wait_timeout(guard, wait_for)
            .unwrap_or_else(|e| e.into_inner());
         guard = next_guard;
      }
   }
}

/// Shared lazy Wasmtime engine paired with its idle-parked epoch watchdog.
pub(crate) struct EngineRuntime {
   pub engine:     Engine,
   pub watchdog:   EpochWatchdog,
   /// Compiled plugins are kept for the next run.
   pub keeps_code: bool,
}

impl EngineRuntime {
   pub fn new(cache_dir: Option<&Path>) -> Result<Self> {
      let cache = usable_compile_cache(cache_dir);
      let keeps_code = cache.is_some();
      let engine = build_engine(cache)?;
      let watchdog = EpochWatchdog::new(engine.clone())?;
      Ok(Self {
         engine,
         watchdog,
         keeps_code,
      })
   }
}
