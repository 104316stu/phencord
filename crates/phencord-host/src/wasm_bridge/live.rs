//! Hook calls into running plugins.
//!
//! They never wait for `BRIDGE`, which is held while plugins are scanned,
//! stopped or reconfigured.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   MutexGuard,
   PoisonError,
   RwLock,
   TryLockError,
   atomic::{
      AtomicBool,
      AtomicU64,
      Ordering,
   },
};

use phencord_wasm_host::LivePlugins;

use super::{
   WasmBridgeState,
   background::wake_event_thread,
   bridge_get,
   dispatch::{
      flush_dispatch_transition,
      publish_after_dispatch,
   },
};

static LIVE: RwLock<Option<Arc<LivePlugins>>> = RwLock::new(None);
/// [`LivePlugins::state_revision`] that the atomics and the UI snapshot show.
static PUBLISHED_REVISION: AtomicU64 = AtomicU64::new(0);
/// The worker starts plugins and publishes for everybody.
static STARTING: AtomicBool = AtomicBool::new(false);

pub(super) fn set(plugins: Option<Arc<LivePlugins>>) {
   *LIVE.write().unwrap_or_else(PoisonError::into_inner) = plugins;
}

pub(super) fn get() -> Option<Arc<LivePlugins>> {
   LIVE.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Whether the plugin `id` runs, starts, or restarts after a trap.
pub(crate) fn takes_events(id: &str) -> bool {
   get().is_some_and(|plugins| plugins.takes_events(id))
}

pub(super) fn set_published(revision: u64) {
   PUBLISHED_REVISION.store(revision, Ordering::Release);
}

/// Runs `f` on the plugins and publishes what it changed. Callers must NOT
/// hold `BRIDGE`.
pub(super) fn with_plugins<R>(default: R, f: impl FnOnce(&LivePlugins) -> R) -> R {
   let Some(plugins) = get() else {
      return default;
   };
   let out = f(&plugins);
   if plugins.take_wake_up() {
      wake_event_thread();
   }
   if STARTING.load(Ordering::Acquire) {
      return out;
   }
   if is_published(&plugins) {
      flush_dispatch_transition(None);
      return out;
   }
   match bridge_get().map(|lock| lock.try_lock()) {
      Some(Ok(st)) => publish_with(st),
      Some(Err(TryLockError::Poisoned(poisoned))) => publish_with(poisoned.into_inner()),
      // The event thread publishes after every run, and may wait.
      Some(Err(TryLockError::WouldBlock)) => wake_event_thread(),
      None => {},
   }
   out
}

fn is_published(plugins: &LivePlugins) -> bool {
   plugins.state_revision() == PUBLISHED_REVISION.load(Ordering::Acquire)
}

fn publish_with(mut bridge: MutexGuard<'_, WasmBridgeState>) {
   let transition = publish_after_dispatch(&mut bridge);
   drop(bridge);
   flush_dispatch_transition(transition);
}

/// Publishes a changed state of `plugins` and runs the side effects their calls
/// left. Waits for `BRIDGE`.
fn publish_now(plugins: &LivePlugins) {
   match bridge_get() {
      Some(lock) if !is_published(plugins) => {
         publish_with(lock.lock().unwrap_or_else(PoisonError::into_inner));
      },
      _ => flush_dispatch_transition(None),
   }
}

/// Same as [`publish_now`], and leaves it to the worker while that starts
/// plugins.
pub(super) fn publish(plugins: &LivePlugins) {
   if !STARTING.load(Ordering::Acquire) {
      publish_now(plugins);
   }
}

/// Takes publishing over from the hook calls while plugins start. Every start
/// changes the state, and publishing takes longer than most calls.
pub(super) struct StartPublisher<'a>(&'a LivePlugins);

impl<'a> StartPublisher<'a> {
   pub(super) fn new(plugins: &'a LivePlugins) -> Self {
      STARTING.store(true, Ordering::Release);
      Self(plugins)
   }

   pub(super) fn publish(&self) {
      publish_now(self.0);
   }

   pub(super) fn finish(self) {
      let plugins = self.0;
      drop(self);
      publish_now(plugins);
   }
}

impl Drop for StartPublisher<'_> {
   fn drop(&mut self) {
      STARTING.store(false, Ordering::Release);
   }
}
