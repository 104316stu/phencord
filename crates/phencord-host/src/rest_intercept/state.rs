//! Pure-safe in-flight request tracking (`MAX_IN_FLIGHT = 512`, `120 s` TTL),
//! bounded observed event queue (`cap = 64`, drop-oldest), and panic circuit
//! breaker (`3` panics -> disable permanently).

#![forbid(unsafe_code)]

use std::{
   collections::{
      HashMap,
      VecDeque,
   },
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU32,
         AtomicUsize,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_common::health::{
   self,
   HookState,
};

use super::filter::{
   ALL_CLASSES_MASK,
   ClassifiedRequest,
   ObservedRestEvent,
};

pub(super) const MAX_IN_FLIGHT: usize = 512;
pub(super) const IN_FLIGHT_TTL: Duration = Duration::from_secs(120);
pub(super) const MAX_OBSERVED_QUEUE: usize = 64;
pub(super) const PANIC_BREAKER_THRESHOLD: u32 = 3;

pub(super) static SUBSCRIBED_CLASSES: AtomicU32 = AtomicU32::new(0);
pub(super) static IN_FLIGHT_COUNT: AtomicUsize = AtomicUsize::new(0);
pub(super) static POISONED: AtomicBool = AtomicBool::new(false);
static PANIC_COUNT: AtomicU32 = AtomicU32::new(0);

struct TrackedRequest {
   meta:       ClassifiedRequest,
   started_at: Instant,
}

static IN_FLIGHT: LazyLock<Mutex<HashMap<usize, TrackedRequest>>> =
   LazyLock::new(|| Mutex::new(HashMap::new()));
static OBSERVED_QUEUE: LazyLock<Mutex<VecDeque<ObservedRestEvent>>> =
   LazyLock::new(|| Mutex::new(VecDeque::new()));

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn set_subscribed_classes(mask: u32) {
   if POISONED.load(Ordering::Acquire) {
      return;
   }
   let masked = mask & ALL_CLASSES_MASK;
   let mut map = IN_FLIGHT.lock().unwrap_or_else(PoisonError::into_inner);
   if POISONED.load(Ordering::Acquire) {
      SUBSCRIBED_CLASSES.store(0, Ordering::Release);
      map.clear();
      IN_FLIGHT_COUNT.store(0, Ordering::Release);
      return;
   }
   SUBSCRIBED_CLASSES.store(masked, Ordering::Release);
   map.retain(|_, entry| (masked & entry.meta.class.bit()) != 0);
   IN_FLIGHT_COUNT.store(map.len(), Ordering::Release);
}

pub(super) fn insert_in_flight(fut_addr: usize, meta: ClassifiedRequest) {
   insert_in_flight_at(fut_addr, meta, Instant::now());
}

pub(super) fn insert_in_flight_at(fut_addr: usize, meta: ClassifiedRequest, now: Instant) {
   let mut map = IN_FLIGHT.lock().unwrap_or_else(PoisonError::into_inner);
   if POISONED.load(Ordering::Acquire)
      || (SUBSCRIBED_CLASSES.load(Ordering::Acquire) & meta.class.bit()) == 0
   {
      return;
   }
   if map.len() >= MAX_IN_FLIGHT && !map.contains_key(&fut_addr) {
      map.retain(|_, entry| now.saturating_duration_since(entry.started_at) < IN_FLIGHT_TTL);
      if map.len() >= MAX_IN_FLIGHT {
         if let Some((&oldest_key, _)) = map.iter().min_by_key(|(_, entry)| entry.started_at) {
            map.remove(&oldest_key);
         }
      }
   }
   map.insert(fut_addr, TrackedRequest {
      meta,
      started_at: now,
   });
   IN_FLIGHT_COUNT.store(map.len(), Ordering::Release);
}

pub(super) fn remove_in_flight(fut_addr: usize) -> Option<ClassifiedRequest> {
   let mut map = IN_FLIGHT.lock().unwrap_or_else(PoisonError::into_inner);
   let removed = map.remove(&fut_addr).map(|entry| entry.meta);
   IN_FLIGHT_COUNT.store(map.len(), Ordering::Release);
   removed
}

pub(super) fn push_observed(event: ObservedRestEvent) {
   let mut queue = OBSERVED_QUEUE
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   while queue.len() >= MAX_OBSERVED_QUEUE {
      queue.pop_front();
   }
   queue.push_back(event);
}

/// Drains all queued read-only REST observation events for off-Tokio dispatch.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn drain_observed_events() -> Vec<ObservedRestEvent> {
   let mut queue = OBSERVED_QUEUE
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   queue.drain(..).collect()
}

#[cfg(test)]
pub(crate) fn push_observed_for_tests(event: ObservedRestEvent) {
   push_observed(event);
}

/// Records a caught panic inside either detour. Three panics trip the circuit
/// breaker permanently for this session and clear tracked state.
pub(super) fn record_panic() {
   let count = PANIC_COUNT.fetch_add(1, Ordering::AcqRel).saturating_add(1);
   if count >= PANIC_BREAKER_THRESHOLD && !POISONED.load(Ordering::Acquire) {
      let mut map = IN_FLIGHT.lock().unwrap_or_else(PoisonError::into_inner);
      if POISONED.swap(true, Ordering::AcqRel) {
         return;
      }
      SUBSCRIBED_CLASSES.store(0, Ordering::Release);
      map.clear();
      IN_FLIGHT_COUNT.store(0, Ordering::Release);
      drop(map);
      health::set_subsystem(
         "rest_intercept",
         HookState::Failed,
         format!("circuit breaker tripped after {count} panics"),
      );
      log::error!("rest_intercept: disabling observer after {count} caught panics");
   }
}

#[cfg(test)]
pub(super) fn in_flight_len() -> usize {
   IN_FLIGHT
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .len()
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   SUBSCRIBED_CLASSES.store(0, Ordering::Release);
   POISONED.store(false, Ordering::Release);
   PANIC_COUNT.store(0, Ordering::Release);
   {
      let mut map = IN_FLIGHT.lock().unwrap_or_else(PoisonError::into_inner);
      map.clear();
      IN_FLIGHT_COUNT.store(0, Ordering::Release);
   }
   OBSERVED_QUEUE
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
}
