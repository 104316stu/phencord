//! One discovered plugin: its file, its health, the gateway events that wait
//! for it, and the instance that runs it.

#![forbid(unsafe_code)]

use std::{
   collections::VecDeque,
   path::PathBuf,
   sync::{
      Arc,
      Mutex,
      MutexGuard,
      PoisonError,
      TryLockError,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      Grant,
   },
   types_v2::{
      GrantV2,
      ImplementedHooks,
   },
};
use wasmtime::{
   Engine,
   component::Component,
};

use super::{
   DiscoveredPlugin,
   PluginSource,
   discovery::read_plugin_for_enable,
};
use crate::{
   breaker::{
      CircuitBreaker,
      PluginHealth,
   },
   instance::{
      ActiveInstance,
      compile_and_audit_for_abi,
   },
   manifest::{
      DiscoveredManifest,
      GrantSet,
      HostInitError,
   },
};

/// Most gateway events kept for one plugin. Only a plugin that is not started
/// yet lets them pile up.
const MAX_WAITING_EVENTS: usize = 4096;

/// Waiting events above this size keep a plugin busy for longer than a frame
/// may wait.
const LONG_EVENTS_BYTES: usize = 16 * 1024;

/// # Locks
/// `instance` is held for a whole guest call, `code` while the plugin compiles,
/// `status` only for a moment. Whoever needs several takes them in this order,
/// and nobody holds the instances of two plugins.
pub(super) struct PluginSlot {
   pub(super) manifest:           DiscoveredManifest,
   pub(super) grants:             GrantSet,
   pub(super) sha256:             [u8; 32],
   pub(super) source_path:        Option<PathBuf>,
   pub(super) permission_denials: Arc<AtomicU64>,
   status:                        Mutex<SlotStatus>,
   code:                          Mutex<PluginCode>,
   instance:                      Mutex<Option<ActiveInstance>>,
   /// The holder of `instance` works through [`LONG_EVENTS_BYTES`] or more.
   long_call:                     AtomicBool,
   /// A frame was laid out without the plugin because of `long_call`.
   frame_skipped:                 AtomicBool,
}

pub(super) struct SlotStatus {
   pub(super) source:   PluginSource,
   pub(super) breaker:  CircuitBreaker,
   /// `instance` holds a live store.
   pub(super) running:  bool,
   /// Chosen to run and not started yet.
   pub(super) starting: bool,
   events:              VecDeque<Arc<GatewayEvent>>,
   /// An event was dropped because too many wait.
   missed_events:       bool,
}

struct PluginCode {
   /// Retained only for uncompiled in-memory plugins; disk-backed plugins
   /// reload lazily on enable.
   wasm_bytes: Option<Vec<u8>>,
   compiled:   Option<Arc<Component>>,
}

/// Lets frames go on without the plugin until it is dropped.
pub(super) struct LongCall<'a>(&'a PluginSlot);

impl Drop for LongCall<'_> {
   fn drop(&mut self) {
      self.0.long_call.store(false, Ordering::SeqCst);
   }
}

impl SlotStatus {
   /// Whether a hook call may reach the plugin: it runs, or it restarts for the
   /// call after a trap.
   pub(super) fn takes_calls(&self) -> bool {
      self.running || self.breaker.needs_restart()
   }

   /// Whether the grants of the plugin count, so that its hooks are attached.
   pub(super) fn holds_grants(&self) -> bool {
      self.takes_calls() || self.starting
   }

   /// Whether nothing is left to stop or to reset.
   pub(super) fn is_off(&self) -> bool {
      !self.running && !self.starting && matches!(self.breaker.health(), PluginHealth::Disabled)
   }

   pub(super) fn forget_events(&mut self) {
      self.events = VecDeque::new();
      self.missed_events = false;
   }
}

impl PluginSlot {
   pub(super) fn new(
      manifest: DiscoveredManifest,
      sha256: [u8; 32],
      wasm_bytes: Option<Vec<u8>>,
      source_path: Option<PathBuf>,
      source: PluginSource,
   ) -> Self {
      Self {
         grants: manifest.grants(),
         manifest,
         sha256,
         source_path,
         permission_denials: Arc::new(AtomicU64::new(0)),
         status: Mutex::new(SlotStatus {
            source,
            breaker: CircuitBreaker::new(),
            running: false,
            starting: false,
            events: VecDeque::new(),
            missed_events: false,
         }),
         code: Mutex::new(PluginCode {
            wasm_bytes,
            compiled: None,
         }),
         instance: Mutex::new(None),
         long_call: AtomicBool::new(false),
         frame_skipped: AtomicBool::new(false),
      }
   }

   pub(super) fn id(&self) -> &str {
      self.manifest.id()
   }

   pub(super) fn status(&self) -> MutexGuard<'_, SlotStatus> {
      self.status.lock().unwrap_or_else(PoisonError::into_inner)
   }

   /// Waits for the guest call that runs now, if any.
   pub(super) fn instance(&self) -> MutexGuard<'_, Option<ActiveInstance>> {
      self.instance.lock().unwrap_or_else(PoisonError::into_inner)
   }

   /// Same as [`Self::instance`] for a frame Discord lays out now: gives up at
   /// once when the plugin is busy for long, and remembers that the frame went
   /// on without it.
   pub(super) fn instance_for_frame(&self) -> Option<MutexGuard<'_, Option<ActiveInstance>>> {
      match self.instance.try_lock() {
         Ok(instance) => Some(instance),
         Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
         Err(TryLockError::WouldBlock) => {
            // Before the check, so that the end of the long call sees it.
            self.frame_skipped.store(true, Ordering::SeqCst);
            if self.long_call.load(Ordering::SeqCst) {
               return None;
            }
            self.frame_skipped.store(false, Ordering::SeqCst);
            Some(self.instance())
         },
      }
   }

   pub(super) fn begin_long_call(&self) -> LongCall<'_> {
      self.long_call.store(true, Ordering::SeqCst);
      LongCall(self)
   }

   /// Whether a frame went on without the plugin since the last call.
   pub(super) fn take_skipped_frame(&self) -> bool {
      self.frame_skipped.swap(false, Ordering::SeqCst)
   }

   pub(super) fn implements_hook(&self, hook: ImplementedHooks) -> bool {
      match self.manifest.v2() {
         Some(m2) if !m2.hooks.is_empty() => m2.hooks.contains(hook),
         _ => true,
      }
   }

   /// Whether calls of `hook` reach the plugin now.
   pub(super) fn listens(&self, grant: Grant, hook: ImplementedHooks) -> bool {
      self.grants.contains(grant) && self.implements_hook(hook) && self.status().takes_calls()
   }

   /// Same as [`Self::listens`] for an ABI v2 grant.
   pub(super) fn listens_v2(&self, grant: GrantV2, hook: ImplementedHooks) -> bool {
      self.grants.contains_v2(grant) && self.implements_hook(hook) && self.status().takes_calls()
   }

   pub(super) fn subscribes_to_gateway_event(&self, event_name: &str) -> bool {
      self.grants.contains(Grant::Gateway)
         && self.implements_hook(ImplementedHooks::GATEWAY_EVENT)
         && match self.manifest.v2() {
            Some(m2) => m2.gateway_events.iter().any(|ev| ev == event_name),
            None => true,
         }
   }

   /// Plugins with a lower number start first: those that keep something from
   /// other people, then those that miss messages for good while they are not
   /// started. Gateway events wait for a plugin.
   pub(super) fn start_order(&self) -> u8 {
      let hides = self.grants.has_any_v2(&[
         GrantV2::PresenceControl,
         GrantV2::SystemBadge,
         GrantV2::TelemetryPolicy,
         GrantV2::TypingPolicy,
         GrantV2::UploadFilename,
      ]);
      let hears = [
         Grant::IncomingMessage,
         Grant::OutgoingMessage,
         Grant::EditMessage,
      ]
      .into_iter()
      .any(|grant| self.grants.contains(grant));
      match (hides, hears) {
         (true, _) => 0,
         (_, true) => 1,
         _ => 2,
      }
   }

   /// Whether the plugin changes what Discord lays out, so that new data of it
   /// shows only in a new frame.
   pub(super) fn draws(&self) -> bool {
      self.grants.has_any_v2(&[
         GrantV2::UiTapLayout,
         GrantV2::UiTapText,
         GrantV2::SettingsPanelSnapshot,
      ])
   }

   /// Leaves the plugin to be started. Returns `false` when it runs already.
   pub(super) fn choose(&self) -> Result<bool, HostInitError> {
      let mut status = self.status();
      if status.running {
         return Ok(false);
      }
      if let PluginHealth::Tripped { reason } = status.breaker.health() {
         return Err(HostInitError::BreakerTripped {
            id:     self.id().to_owned(),
            reason: reason.clone(),
         });
      }
      status.starting = true;
      Ok(true)
   }

   /// Keeps `event` until the plugin takes it. Returns `false` when the plugin
   /// is off.
   pub(super) fn push_event(&self, event: &Arc<GatewayEvent>) -> bool {
      let mut status = self.status();
      if !status.holds_grants() {
         return false;
      }
      if status.events.len() >= MAX_WAITING_EVENTS {
         if !std::mem::replace(&mut status.missed_events, true) {
            log::warn!(
               "wasm plugin `{}` misses gateway events, {MAX_WAITING_EVENTS} already wait",
               self.id()
            );
         }
         return false;
      }
      status.events.push_back(Arc::clone(event));
      true
   }

   pub(super) fn next_event(&self) -> Option<Arc<GatewayEvent>> {
      self.status().events.pop_front()
   }

   /// Whether events wait that the plugin can take now, and whether they are
   /// long.
   pub(super) fn waiting_events(&self) -> Option<bool> {
      let status = self.status();
      if status.events.is_empty() || !status.takes_calls() {
         return None;
      }
      let bytes: usize = status.events.iter().map(|ev| ev.payload_json.len()).sum();
      Some(bytes >= LONG_EVENTS_BYTES)
   }

   /// Reads, checks and compiles the plugin unless that is done already. Slow;
   /// a second caller waits for the first one.
   pub(super) fn compile(&self, engine: &Engine) -> Result<Arc<Component>, HostInitError> {
      let mut code = self.code.lock().unwrap_or_else(PoisonError::into_inner);
      if let Some(compiled) = &code.compiled {
         return Ok(Arc::clone(compiled));
      }
      let loaded_bytes;
      let bytes = match code.wasm_bytes.as_deref() {
         Some(in_memory) => in_memory,
         None => {
            let path = self.source_path.as_deref().ok_or_else(|| {
               HostInitError::Io("missing in-memory bytes and source path for plugin".to_owned())
            })?;
            loaded_bytes = read_plugin_for_enable(path, &self.sha256, &self.manifest)?;
            loaded_bytes.as_slice()
         },
      };
      let compiled = compile_and_audit_for_abi(engine, bytes, self.manifest.abi_version())?;
      code.wasm_bytes = None;
      code.compiled = Some(Arc::clone(&compiled));
      Ok(compiled)
   }

   pub(super) fn describe(&self) -> DiscoveredPlugin {
      let file_name = self
         .source_path
         .as_deref()
         .and_then(|p| p.file_name())
         .and_then(|n| n.to_str())
         .map(str::to_owned);
      let status = self.status();
      DiscoveredPlugin {
         manifest: self.manifest.base().clone(),
         file_name,
         source_path: self.source_path.clone(),
         source: status.source,
         grants: self.grants,
         health: status.breaker.health().clone(),
         is_active: status.running,
         permission_denials: self.permission_denials.load(Ordering::Relaxed),
      }
   }

   #[cfg(test)]
   pub(super) fn has_retained_wasm_bytes(&self) -> bool {
      let code = self.code.lock().unwrap_or_else(PoisonError::into_inner);
      code.wasm_bytes.is_some()
   }
}
