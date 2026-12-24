//! Lazy host-owned monotonic timer thread for ABI v2 `host-system::set-timer`
//! / `guest-timers::on-timer`.
//!
//! Spawns zero background threads until a WASM plugin registers a timer, and
//! parks on a `Condvar` with zero wakeups whenever no timers are active.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   sync::{
      Condvar,
      Mutex,
      OnceLock,
      PoisonError,
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_sdk::types::HostError;
use phencord_wasm_host::security_v2_ops::{
   MAX_TIMER_INTERVAL_MS,
   MAX_TIMERS_PER_PLUGIN,
   MIN_TIMER_INTERVAL_MS,
};

struct TimerEntry {
   plugin_id: String,
   timer_id:  u64,
   interval:  Duration,
   repeating: bool,
   next_fire: Instant,
}

struct TimerState {
   next_id: u64,
   entries: BTreeMap<u64, TimerEntry>,
   started: bool,
}

impl Default for TimerState {
   fn default() -> Self {
      Self {
         next_id: 1,
         entries: BTreeMap::new(),
         started: false,
      }
   }
}

/// Owns the timer behind `host-time::on-tick`; no plugin has an empty id.
const TICKS: &str = "";
/// Twice a second, as a second that starts late would otherwise be left out.
const TICK_INTERVAL_MS: u64 = 500;

static TIMERS: OnceLock<(Mutex<TimerState>, Condvar)> = OnceLock::new();
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
type TestDispatchFn = Box<dyn Fn(&str, u64, u64) + Send + Sync>;

#[cfg(test)]
static TEST_DISPATCH: OnceLock<Mutex<Option<TestDispatchFn>>> = OnceLock::new();

fn timer_cell() -> &'static (Mutex<TimerState>, Condvar) {
   TIMERS.get_or_init(|| (Mutex::new(TimerState::default()), Condvar::new()))
}

fn dispatch_due(plugin_id: &str, timer_id: u64) {
   let now_ms = super::host_impl::monotonic_now_ms();
   #[cfg(test)]
   if let Some(lock) = TEST_DISPATCH.get() {
      let guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
      if let Some(cb) = guard.as_ref() {
         cb(plugin_id, timer_id, now_ms);
         return;
      }
   }
   if plugin_id == TICKS {
      super::dispatch_tick(now_ms);
   } else {
      super::dispatch_timer(plugin_id, timer_id, now_ms);
   }
}

fn checked_deadline(now: Instant, interval: Duration) -> Result<Instant, HostError> {
   now.checked_add(interval).ok_or(HostError::InvalidArgument)
}

fn ensure_worker_started() -> std::io::Result<()> {
   // Lock ordering invariant: SPAWN_LOCK -> TIMERS.0 (never reversed).
   let _spawn_guard = SPAWN_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   let (lock, _) = timer_cell();
   if lock.lock().unwrap_or_else(PoisonError::into_inner).started {
      return Ok(());
   }
   std::thread::Builder::new()
      .name("phencord-wasm-timers".to_owned())
      .spawn(timer_loop)?;
   lock.lock().unwrap_or_else(PoisonError::into_inner).started = true;
   Ok(())
}

fn timer_loop() {
   let (lock, cv) = timer_cell();
   loop {
      let due: Vec<(String, u64)> = {
         let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
         loop {
            let Some(next_at) = st.entries.values().map(|e| e.next_fire).min() else {
               // Park indefinitely with zero wakeups while empty.
               st = cv.wait(st).unwrap_or_else(PoisonError::into_inner);
               continue;
            };
            let now = Instant::now();
            if next_at > now {
               let (guard, _) = cv
                  .wait_timeout(st, next_at.saturating_duration_since(now))
                  .unwrap_or_else(PoisonError::into_inner);
               st = guard;
               continue;
            }
            let mut ready = Vec::new();
            let mut remove_ids = Vec::new();
            for (&id, entry) in &mut st.entries {
               if entry.next_fire <= now {
                  ready.push((entry.plugin_id.clone(), entry.timer_id));
                  if entry.repeating {
                     match checked_deadline(now, entry.interval) {
                        Ok(next) => entry.next_fire = next,
                        Err(_) => {
                           log::warn!(
                              "wasm_timers: stopping repeating timer `{}` id={} after Instant overflow",
                              entry.plugin_id,
                              entry.timer_id
                           );
                           remove_ids.push(id);
                        },
                     }
                  } else {
                     remove_ids.push(id);
                  }
               }
            }
            for id in remove_ids {
               st.entries.remove(&id);
            }
            break ready;
         }
      };

      for (plugin_id, timer_id) in due {
         if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            dispatch_due(&plugin_id, timer_id);
         })) {
            let msg = payload
               .downcast_ref::<&str>()
               .copied()
               .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
               .unwrap_or("non-string panic payload");
            log::error!("wasm_timers: dispatch panicked for `{plugin_id}` timer={timer_id}: {msg}");
         }
      }
   }
}

fn set_timer_inner(
   plugin_id: &str,
   interval_ms: u64,
   repeating: bool,
   min_ms: u64,
) -> Result<u64, HostError> {
   if !(min_ms..=MAX_TIMER_INTERVAL_MS).contains(&interval_ms) {
      return Err(HostError::InvalidArgument);
   }
   let interval = Duration::from_millis(interval_ms);
   let next_fire = checked_deadline(Instant::now(), interval)?;
   let (lock, cv) = timer_cell();
   let timer_id = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      let owned = st
         .entries
         .values()
         .filter(|e| e.plugin_id == plugin_id)
         .count();
      if owned >= MAX_TIMERS_PER_PLUGIN {
         return Err(HostError::LimitExceeded);
      }
      let timer_id = st.next_id;
      st.next_id = st.next_id.wrapping_add(1).max(1);
      st.entries.insert(timer_id, TimerEntry {
         plugin_id: plugin_id.to_owned(),
         timer_id,
         interval,
         repeating,
         next_fire,
      });
      timer_id
   };

   if let Err(err) = ensure_worker_started() {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      st.entries.remove(&timer_id);
      log::warn!("wasm_timers: failed to spawn timer thread: {err}");
      return Err(HostError::Unavailable);
   }
   cv.notify_one();
   Ok(timer_id)
}

/// Registers a one-shot or repeating monotonic timer owned by `plugin_id`.
pub(super) fn set_timer(
   plugin_id: &str,
   interval_ms: u64,
   repeating: bool,
) -> Result<u64, HostError> {
   set_timer_inner(plugin_id, interval_ms, repeating, MIN_TIMER_INTERVAL_MS)
}

/// Starts or stops the ticks for plugins with `Grant::Time`.
pub(super) fn set_ticking(on: bool) {
   cancel_all_for_plugin(TICKS);
   if on {
      let _ = set_timer_inner(TICKS, TICK_INTERVAL_MS, true, TICK_INTERVAL_MS);
   }
}

/// Cancels `timer_id` only if owned by `plugin_id`.
pub(super) fn cancel_timer(plugin_id: &str, timer_id: u64) -> Result<(), HostError> {
   let Some((lock, cv)) = TIMERS.get() else {
      return Ok(());
   };
   let removed = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      let matches = st
         .entries
         .get(&timer_id)
         .is_some_and(|e| e.plugin_id == plugin_id);
      if matches {
         st.entries.remove(&timer_id);
      }
      matches
   };
   if removed {
      cv.notify_one();
   }
   Ok(())
}

/// Cancels every timer owned by `plugin_id` (called on disable/trap).
pub(super) fn cancel_all_for_plugin(plugin_id: &str) {
   let Some((lock, cv)) = TIMERS.get() else {
      return;
   };
   let changed = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      let before = st.entries.len();
      st.entries.retain(|_, e| e.plugin_id != plugin_id);
      st.entries.len() != before
   };
   if changed {
      cv.notify_one();
   }
}

#[cfg(test)]
pub(super) fn active_timer_count(plugin_id: &str) -> usize {
   let Some((lock, _)) = TIMERS.get() else {
      return 0;
   };
   lock
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .entries
      .values()
      .filter(|e| e.plugin_id == plugin_id)
      .count()
}

#[cfg(test)]
pub(super) fn checked_deadline_for_tests(
   now: Instant,
   interval: Duration,
) -> Result<Instant, HostError> {
   checked_deadline(now, interval)
}

#[cfg(test)]
pub(super) fn has_started_for_tests() -> bool {
   TIMERS
      .get()
      .is_some_and(|(lock, _)| lock.lock().unwrap_or_else(PoisonError::into_inner).started)
}

#[cfg(test)]
pub(super) fn set_timer_short_for_tests(
   plugin_id: &str,
   interval_ms: u64,
   repeating: bool,
) -> Result<u64, HostError> {
   set_timer_inner(plugin_id, interval_ms, repeating, 10)
}

#[cfg(test)]
pub(super) fn set_dispatch_hook_for_tests(hook: Option<TestDispatchFn>) {
   let slot = TEST_DISPATCH.get_or_init(|| Mutex::new(None));
   *slot.lock().unwrap_or_else(PoisonError::into_inner) = hook;
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   if let Some((lock, cv)) = TIMERS.get() {
      lock
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .entries
         .clear();
      cv.notify_one();
   }
   set_dispatch_hook_for_tests(None);
}
