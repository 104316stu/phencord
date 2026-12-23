//! Running plugins as event dispatch sees them.
//!
//! Every plugin has its own lock, so a busy plugin holds up only the callers
//! that need it: Discord lays out frames while other threads start plugins or
//! hand them its `READY`. A frame does not even wait for the plugin it needs
//! when that is busy for long.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   hash::Hash,
   path::PathBuf,
   sync::{
      Arc,
      Mutex,
      MutexGuard,
      OnceLock,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicU64,
         AtomicUsize,
         Ordering,
      },
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use wasmtime::component::Component;

use super::{
   PluginSource,
   discovery_index,
   drawn::{
      Drawn,
      HeapBytes,
   },
   inbox::{
      Message,
      Waiting,
   },
   slot::{
      PluginSlot,
      lock,
   },
};
use crate::{
   backend::HostBackend,
   breaker::BreakerOutcome,
   engine::{
      EngineRuntime,
      EpochWatchdog,
   },
   instance::{
      ActiveInstance,
      instantiate_and_verify_discovered,
   },
   manifest::HostInitError,
   session::Session,
};

pub(super) type SlotMap = BTreeMap<String, Arc<PluginSlot>>;

/// How long the start of plugins takes before one more thread joins. Compiled
/// plugins load in about this time, on more threads only at the expense of
/// Discord, which starts as well.
const HELPER_INTERVAL: Duration = Duration::from_millis(100);

/// The plugins of a [`super::WasmPluginHost`], shared with the threads that
/// start them and hand them events.
pub struct LivePlugins {
   pub(super) backend:                        Arc<dyn HostBackend>,
   runtime:                                   OnceLock<EngineRuntime>,
   files:                                     Mutex<HostFiles>,
   slots:                                     RwLock<Arc<SlotMap>>,
   state_revision:                            Arc<AtomicU64>,
   /// What plugins that start later have to know.
   pub(super) session:                        Session,
   pub(super) last_oversized_gateway_warn_ms: Mutex<[Option<u64>; 3]>,
}

/// What a plugin took from its inbox.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Handed {
   News,
   /// See [`Message::Session`].
   Session,
}

/// Files the host keeps between runs.
#[derive(Default)]
pub(super) struct HostFiles {
   pub(super) cache_dir:       Option<PathBuf>,
   pub(super) discovery_index: Option<PathBuf>,
}

impl LivePlugins {
   pub(super) fn new(backend: Arc<dyn HostBackend>) -> Self {
      Self {
         backend,
         runtime: OnceLock::new(),
         files: Mutex::default(),
         slots: RwLock::default(),
         state_revision: Arc::new(AtomicU64::new(0)),
         session: Session::default(),
         last_oversized_gateway_warn_ms: Mutex::new([None; 3]),
      }
   }

   pub(super) fn files(&self) -> MutexGuard<'_, HostFiles> {
      self.files.lock().unwrap_or_else(PoisonError::into_inner)
   }

   /// All plugins as of now, sorted by id.
   pub(super) fn slots(&self) -> Arc<SlotMap> {
      Arc::clone(&self.slots.read().unwrap_or_else(PoisonError::into_inner))
   }

   pub(super) fn slot(&self, id: &str) -> Option<Arc<PluginSlot>> {
      self.slots().get(id).cloned()
   }

   pub(super) fn publish_slots(&self, slots: Arc<SlotMap>) {
      *self.slots.write().unwrap_or_else(PoisonError::into_inner) = slots;
      self.bump_revision();
   }

   pub(super) fn bump_revision(&self) {
      self.state_revision.fetch_add(1, Ordering::Release);
   }

   /// Returns the monotonic revision incremented on slot changes, active/health
   /// transitions, and permission denials.
   pub fn state_revision(&self) -> u64 {
      self.state_revision.load(Ordering::Acquire)
   }

   /// Returns `true` only after at least one plugin activation initialized the
   /// Pulley64 engine.
   pub fn has_engine(&self) -> bool {
      self.runtime.get().is_some()
   }

   fn ensure_runtime(&self) -> Result<&EngineRuntime, HostInitError> {
      if let Some(runtime) = self.runtime.get() {
         return Ok(runtime);
      }
      // Held until the engine is there, so that only one is created.
      let files = self.files();
      if let Some(runtime) = self.runtime.get() {
         return Ok(runtime);
      }
      let runtime = EngineRuntime::new(files.cache_dir.as_deref())
         .map_err(|e| HostInitError::EngineInit(format!("{e:#}")))?;
      Ok(self.runtime.get_or_init(|| runtime))
   }

   /// Starts the plugins left to start by [`super::WasmPluginHost::choose`],
   /// one after another on this thread. When that takes long, more threads join
   /// to compile them, `threads` with this one at most.
   ///
   /// `go_on` runs after every plugin and stops the work with `false`. The rest
   /// is left to the next call. Returns how many plugins were tried.
   pub fn start_chosen(&self, threads: usize, mut go_on: impl FnMut() -> bool) -> usize {
      let mut chosen: Vec<Arc<PluginSlot>> = self
         .slots()
         .values()
         .filter(|slot| slot.status().starting)
         .cloned()
         .collect();
      chosen.sort_by_key(|slot| slot.start_order());

      let next = AtomicUsize::new(0);
      let stopped = AtomicBool::new(false);
      let compile_ahead = || {
         while !stopped.load(Ordering::Relaxed) {
            let Some(slot) = chosen.get(next.fetch_add(1, Ordering::Relaxed)) else {
               return;
            };
            // `start` reports the error.
            let _ = self.compile(slot);
         }
      };
      let mut tried = 0;
      let began = Instant::now();
      let mut helpers = 1..threads;
      let mut next_helper_at = HELPER_INTERVAL;
      thread::scope(|scope| {
         for slot in &chosen {
            while began.elapsed() >= next_helper_at && helpers.next().is_some() {
               next_helper_at += HELPER_INTERVAL;
               let helper = thread::Builder::new()
                  .name("phencord-wasm-compile".to_owned())
                  .spawn_scoped(scope, compile_ahead);
               if let Err(err) = helper {
                  log::warn!("wasm plugins compile on fewer threads: {err}");
                  helpers = 0..0;
               }
            }
            if let Err(err) = self.start(slot) {
               log::warn!("failed to enable wasm plugin `{}`: {err}", slot.id());
            }
            tried += 1;
            if !go_on() {
               break;
            }
         }
         stopped.store(true, Ordering::Relaxed);
      });
      tried
   }

   fn compile(&self, slot: &PluginSlot) -> Result<Arc<Component>, HostInitError> {
      slot.compile(&self.ensure_runtime()?.engine)
   }

   /// Compiles the built-in plugins in use as `update` brings them, by id, on
   /// up to `threads` threads, and leaves them in the compile cache for the
   /// next start of Discord.
   ///
   /// `go_on` gets how many of how many are done and stops the work with
   /// `false`.
   pub fn precompile(
      &self,
      mut update: BTreeMap<String, Vec<u8>>,
      threads: usize,
      go_on: impl Fn(usize, usize) -> bool + Sync,
   ) -> Result<(), HostInitError> {
      update.retain(|id, _| {
         self.slot(id).is_some_and(|slot| {
            let status = slot.status();
            status.holds_grants() && status.source == PluginSource::Builtin
         })
      });
      if update.is_empty() {
         return Ok(());
      }
      let runtime = self.ensure_runtime()?;
      if !runtime.keeps_code {
         return Ok(());
      }
      let engine = &runtime.engine;
      let components: Vec<Vec<u8>> = update.into_values().collect();
      let next = AtomicUsize::new(0);
      let done = AtomicUsize::new(0);
      share_work(
         "phencord-wasm-compile",
         threads.min(components.len()),
         || {
            while let Some(wasm) = components.get(next.fetch_add(1, Ordering::Relaxed)) {
               // The version that runs it reports the error.
               let _ = Component::from_binary(engine, wasm);
               let done = done.fetch_add(1, Ordering::Relaxed) + 1;
               if !go_on(done, components.len()) {
                  next.store(components.len(), Ordering::Relaxed);
               }
            }
         },
      );
      Ok(())
   }

   /// Starts `slot` if it is chosen to run.
   pub(super) fn start(&self, slot: &PluginSlot) -> Result<(), HostInitError> {
      // Before `instance` is taken, hook calls would wait for it.
      let compiled = self.compile(slot);
      let mut instance = slot.instance();
      if !slot.status().starting {
         return Ok(());
      }
      self.launch(slot, &mut instance, compiled)
   }

   /// Creates the instance of `slot` and calls `enable()`.
   fn launch(
      &self,
      slot: &PluginSlot,
      instance: &mut Option<ActiveInstance>,
      compiled: Result<Arc<Component>, HostInitError>,
   ) -> Result<(), HostInitError> {
      let now_ms = self.backend.now_ms();
      slot.status().enabling = true;
      let launched = compiled
         .and_then(|component| Ok((self.ensure_runtime()?, component)))
         .map_err(|err| (err, true))
         .and_then(|(runtime, component)| {
            instantiate_and_verify_discovered(
               runtime,
               &component,
               &slot.manifest,
               slot.grants,
               Arc::clone(&self.backend),
               Arc::clone(&slot.permission_denials),
               Arc::clone(&self.state_revision),
            )
         });

      let mut status = slot.status();
      status.starting = false;
      status.enabling = false;
      let result = match launched {
         Ok(launched) => {
            *instance = Some(launched);
            status.running = true;
            status.breaker.mark_active();
            Ok(())
         },
         // Without an engine nothing is known about the plugin.
         Err((err @ HostInitError::EngineInit(_), _)) => Err(err),
         Err((err, trip)) => {
            if trip {
               status.breaker.record_enable_trap(err.to_string());
            } else if status.breaker.needs_restart() {
               status.breaker.record_trap(now_ms, err.to_string());
            } else {
               status.breaker.mark_enable_failed();
            }
            Err(err)
         },
      };
      if result.is_err() {
         status.drop_messages();
         drop(status);
         // The host may have set something up for a plugin about to start.
         self.revoke_resources(slot);
      } else {
         drop(status);
      }
      self.bump_revision();
      if let (Err(err), Some(wasm)) = (&result, &slot.source_path) {
         if !matches!(err, HostInitError::EngineInit(_)) {
            // The file is not what the index says, the next scan has to read
            // it.
            discovery_index::forget(self.files().discovery_index.as_deref(), wasm);
         }
      }
      result
   }

   /// Gracefully disables `slot`, drops its `Store`, and revokes all host
   /// resources. Waits for the guest call that runs now.
   pub(super) fn stop(&self, slot: &PluginSlot) {
      // First, so that the call that runs now is the last one.
      let was_off = slot.turn_off();
      let mut instance = slot.instance();
      let stopped = instance.take();
      let changed = !was_off || stopped.is_some();
      match (stopped, self.runtime.get()) {
         (Some(stopped), Some(runtime)) => stopped.shutdown(&runtime.watchdog),
         (Some(stopped), None) => stopped.cleanup_after_trap(),
         (None, _) => self.revoke_resources(slot),
      }
      // That call may have ended in a trap, or was the start.
      slot.turn_off();
      slot.forget_drawn();
      if changed {
         self.bump_revision();
      }
   }

   fn revoke_resources(&self, slot: &PluginSlot) {
      self.backend.revoke_plugin_resources(slot.id());
      self.backend.revoke_plugin_v2_resources(slot.id());
   }

   /// Restarts a plugin that trapped below the trip threshold. Returns whether
   /// the plugin runs.
   fn revive(&self, slot: &PluginSlot, instance: &mut Option<ActiveInstance>) -> bool {
      if instance.is_none() && slot.status().breaker.needs_restart() {
         if let Err(err) = self.launch(slot, instance, self.compile(slot)) {
            log::warn!("failed to restart wasm plugin `{}`: {err}", slot.id());
         }
      }
      instance.is_some()
   }

   fn invoke<R>(
      &self,
      slot: &PluginSlot,
      instance: &mut Option<ActiveInstance>,
      f: impl FnOnce(&mut ActiveInstance, &EpochWatchdog) -> Result<R, String>,
   ) -> Option<R> {
      let runtime = self.runtime.get()?;
      match f(instance.as_mut()?, &runtime.watchdog) {
         Ok(value) => Some(value),
         Err(reason) => {
            self.settle_trap(slot, instance, reason);
            None
         },
      }
   }

   /// Immediately drops the poisoned store and revokes all host resources.
   fn settle_trap(&self, slot: &PluginSlot, instance: &mut Option<ActiveInstance>, reason: String) {
      if let Some(poisoned) = instance.take() {
         poisoned.cleanup_after_trap();
      }
      let mut status = slot.status();
      status.running = false;
      let outcome = status
         .breaker
         .record_trap(self.backend.now_ms(), reason.clone());
      status.drop_messages();
      // What it failed on would only stop it for good.
      let starts_over = !status.reads_ready;
      drop(status);
      if starts_over && outcome == BreakerOutcome::NeedsRestart && slot.reads_session() {
         slot.catch_up(&self.session_events());
      }
      self.bump_revision();
      let id = slot.id();
      match outcome {
         BreakerOutcome::NeedsRestart => {
            log::warn!("wasm plugin `{id}` trapped (will restart): {reason}");
         },
         BreakerOutcome::Tripped => {
            log::error!("wasm plugin `{id}` circuit breaker tripped: {reason}");
         },
      }
   }

   /// Hands the plugin what waits for it, oldest first. Returns whether Discord
   /// has to lay out a new frame for it.
   fn hand_over(&self, slot: &PluginSlot, instance: &mut Option<ActiveInstance>) -> bool {
      let mut long_call = None;
      let mut caught_up = false;
      while let Some(waiting) = slot.waiting() {
         // Something long may come while short messages are handed over.
         if waiting == Waiting::Long && long_call.is_none() {
            long_call = Some(slot.begin_long_call());
         }
         match self.hand_over_next(slot, instance) {
            Some(handed) => caught_up |= handed == Handed::Session,
            None => break,
         }
      }
      (long_call.is_some() || caught_up) && slot.draws()
   }

   /// Returns `None` when the plugin takes no message now.
   fn hand_over_next(
      &self,
      slot: &PluginSlot,
      instance: &mut Option<ActiveInstance>,
   ) -> Option<Handed> {
      if !self.revive(slot, instance) {
         return None;
      }
      let message = slot.next_message()?;
      let handed = match message {
         Message::Session(_) => Handed::Session,
         _ => Handed::News,
      };
      match message {
         Message::Event(event) | Message::Session(event) => {
            let describes_account = handed == Handed::Session || event.name.starts_with("READY");
            slot.status().reads_ready = describes_account;
            let account = event.current_user_id.as_deref();
            self.backend.run_as_account(account, &mut || {
               self.invoke(slot, instance, |inst, wd| {
                  inst.call_on_gateway_event(wd, &event)
               });
            });
            slot.status().reads_ready = false;
         },
         Message::Rest(event) => {
            self.invoke(slot, instance, |inst, wd| {
               inst.call_on_rest_intercept(wd, &event)
            });
         },
         Message::Answer(answer) => {
            self.invoke(slot, instance, |inst, wd| answer.deliver(inst, wd));
         },
      }
      Some(handed)
   }

   /// Runs `f` on a plugin that runs, or that restarts after a trap. The plugin
   /// takes the messages that came before the call first.
   pub(super) fn call<R>(
      &self,
      slot: &PluginSlot,
      f: impl FnOnce(&mut ActiveInstance, &EpochWatchdog) -> Result<R, String>,
   ) -> Option<R> {
      self.call_locked(slot, slot.instance(), f)
   }

   /// Same as [`Self::call`], and drops the call when the instance that asked
   /// for it is gone.
   pub(super) fn call_running<R>(
      &self,
      slot: &PluginSlot,
      f: impl FnOnce(&mut ActiveInstance, &EpochWatchdog) -> Result<R, String>,
   ) -> Option<R> {
      let instance = slot.instance();
      if instance.is_none() {
         return None;
      }
      self.call_locked(slot, instance, f)
   }

   fn call_locked<R>(
      &self,
      slot: &PluginSlot,
      mut instance: MutexGuard<'_, Option<ActiveInstance>>,
      f: impl FnOnce(&mut ActiveInstance, &EpochWatchdog) -> Result<R, String>,
   ) -> Option<R> {
      let repaint = self.hand_over(slot, &mut instance);
      let answer = if self.revive(slot, &mut instance) {
         self.invoke(slot, &mut instance, f)
      } else {
         None
      };
      drop(instance);
      if repaint {
         let _ = self.backend.request_refresh(slot.id());
      }
      answer
   }

   /// Asks the plugin what to do with `element` of the frame Discord lays out
   /// now. While the plugin is busy for long the frame goes on with the last
   /// answer for the same element, and one more frame is asked for afterwards.
   pub(super) fn call_for_frame<Op: Clone + HeapBytes>(
      &self,
      slot: &PluginSlot,
      drawn: &Mutex<Drawn<Op>>,
      element: &impl Hash,
      f: impl FnOnce(&mut ActiveInstance, &EpochWatchdog) -> Result<Vec<Op>, String>,
   ) -> Vec<Op> {
      let Some(mut instance) = slot.instance_for_frame() else {
         return lock(drawn).repeat(element);
      };
      // Long messages are left to the thread that hands them over.
      let mut caught_up = false;
      while slot.waiting() == Some(Waiting::Short) {
         match self.hand_over_next(slot, &mut instance) {
            Some(handed) => caught_up |= handed == Handed::Session,
            None => break,
         }
      }
      let ops = if self.revive(slot, &mut instance) {
         self.invoke(slot, &mut instance, f).unwrap_or_default()
      } else {
         Vec::new()
      };
      drop(instance);
      lock(drawn).remember(element, &ops);
      if caught_up {
         // The plugin answered for the elements before this one without it.
         let _ = self.backend.request_refresh(slot.id());
      }
      ops
   }

   /// Hands every plugin what waits for it, on up to `threads` threads when it
   /// is long.
   pub fn run_waiting_events(&self, threads: usize) {
      let slots = self.slots();
      let mut waiting: Vec<(&Arc<PluginSlot>, Waiting)> = slots
         .values()
         .filter_map(|slot| Some((slot, slot.waiting()?)))
         .collect();
      // A plugin with little to read does not wait for one with much.
      waiting.sort_by_key(|(_, waiting)| *waiting);
      let long = waiting
         .iter()
         .filter(|(_, waiting)| *waiting == Waiting::Long)
         .count();
      let next = AtomicUsize::new(0);
      share_work("phencord-wasm-events", threads.min(long), || {
         while let Some((slot, _)) = waiting.get(next.fetch_add(1, Ordering::Relaxed)) {
            let repaint = self.hand_over(slot, &mut slot.instance());
            if repaint {
               let _ = self.backend.request_refresh(slot.id());
            }
         }
      });
   }
}

/// Runs `work` on `threads` threads, this one included, and at least on this
/// one.
fn share_work(name: &str, threads: usize, work: impl Fn() + Sync) {
   thread::scope(|scope| {
      for _ in 1..threads {
         let helper = thread::Builder::new()
            .name(name.to_owned())
            .spawn_scoped(scope, &work);
         if helper.is_err() {
            break;
         }
      }
      work();
   });
}
