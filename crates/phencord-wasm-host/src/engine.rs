//! Lazy Pulley64 Wasmtime engine builder and idle-parked epoch watchdog.

#![forbid(unsafe_code)]

use std::{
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

use anyhow::Result;
use wasmtime::{
   Config,
   Engine,
};

use crate::{
   code_files::CodeFiles,
   limits::MAX_MEMORY_BYTES,
};

/// Wall-clock interval between epoch increments while at least one WASM call is
/// in flight.
pub const EPOCH_TICK_INTERVAL: Duration = Duration::from_millis(10);
/// How long the watchdog stays awake after the last call.
const EPOCH_LINGER: Duration = Duration::from_millis(50);

/// Builds a Wasmtime `Engine` targeting the `pulley64` optimizing bytecode
/// interpreter.
///
/// Zero executable memory mappings, zero process-wide signal handlers, zero
/// WASI/async fibers.
pub fn build_pulley_engine() -> Result<Engine> {
   let mut cfg = Config::new();
   cfg.target("pulley64")?;
   cfg.wasm_component_model(true);
   cfg.consume_fuel(true);
   cfg.epoch_interruption(true);
   cfg.signals_based_traps(false);
   cfg.memory_guard_size(0);
   // With no reservation the memory of a plugin would come from the heap and be
   // zeroed, more than 1 MiB each. Reserved, it is there only where the plugin
   // has written.
   cfg.memory_reservation(MAX_MEMORY_BYTES as u64);
   cfg.memory_reservation_for_growth(0);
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
   Ok(Engine::new(&cfg)?)
}

#[derive(Default)]
struct WatchdogState {
   stop: bool,
}

struct WatchdogShared {
   engine:     Engine,
   tick:       Duration,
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
   /// Spawns the `"phencord-wasm-epoch"` watchdog thread bound to `engine`,
   /// which it ticks every `tick`.
   pub fn new(engine: Engine, tick: Duration) -> Result<Self> {
      let shared = Arc::new(WatchdogShared {
         engine,
         tick,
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
      let mut next_tick = last_call + shared.tick;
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
            next_tick = now + shared.tick;
         }
         // Every round gives the lock back, or a call could never end.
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
   /// Keeps the compiled plugins for the next run. Without a usable directory
   /// they are compiled every time.
   pub code_files: Option<CodeFiles>,
}

impl EngineRuntime {
   pub fn new(code_dir: Option<&Path>, tick: Duration) -> Result<Self> {
      let code_files = code_dir.and_then(|dir| {
         CodeFiles::open(dir)
            .inspect_err(|e| log::warn!("wasm compile cache is off: {e:#}"))
            .ok()
      });
      let engine = build_pulley_engine()?;
      let watchdog = EpochWatchdog::new(engine.clone(), tick)?;
      Ok(Self {
         engine,
         watchdog,
         code_files,
      })
   }
}
