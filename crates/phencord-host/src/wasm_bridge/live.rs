//! Hook calls into running plugins.
//!
//! They never wait for `BRIDGE`, which is held while plugins are scanned,
//! stopped or reconfigured. Only a call that stopped or restarted a plugin
//! takes it afterwards, to publish that.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   PoisonError,
   RwLock,
   atomic::{
      AtomicBool,
      AtomicU64,
      Ordering,
   },
};

use phencord_wasm_host::LivePlugins;

use super::{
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
   if !STARTING.load(Ordering::Acquire) {
      publish(&plugins);
   }
   out
}

/// Publishes a changed state of `plugins` and runs the side effects their calls
/// left.
fn publish(plugins: &LivePlugins) {
   let mut transition = None;
   if plugins.state_revision() != PUBLISHED_REVISION.load(Ordering::Acquire) {
      if let Some(lock) = bridge_get() {
         let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
         transition = publish_after_dispatch(&mut st);
      }
   }
   flush_dispatch_transition(transition);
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
      publish(self.0);
   }

   pub(super) fn finish(self) {
      let plugins = self.0;
      drop(self);
      publish(plugins);
   }
}

impl Drop for StartPublisher<'_> {
   fn drop(&mut self) {
      STARTING.store(false, Ordering::Release);
   }
}
