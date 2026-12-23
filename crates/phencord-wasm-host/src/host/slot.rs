//! One discovered plugin: its file, its health, the messages that wait for it,
//! and the instance that runs it.

#![forbid(unsafe_code)]

use std::{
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
   thread,
   time::Duration,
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
   types_v2_ui::{
      UiOp,
      UiTextOp,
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
   drawn::Drawn,
   inbox::{
      Inbox,
      Message,
      Waiting,
   },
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

/// How often a frame that waits for a plugin looks whether it is still worth
/// it.
const FRAME_CHECK_INTERVAL: Duration = Duration::from_micros(50);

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
   /// The holder of `instance` is busy for longer than a frame may wait.
   long_call:                     AtomicBool,
   pub(super) drawn_ui:           Mutex<Drawn<UiOp>>,
   pub(super) drawn_text:         Mutex<Drawn<UiTextOp>>,
}

pub(super) struct SlotStatus {
   pub(super) source:      PluginSource,
   pub(super) breaker:     CircuitBreaker,
   /// `instance` holds a live store.
   pub(super) running:     bool,
   /// Chosen to run and not started yet.
   pub(super) starting:    bool,
   /// `enable()` of the next instance runs, which may ask for something.
   pub(super) enabling:    bool,
   /// The plugin reads a description of the account.
   pub(super) reads_ready: bool,
   inbox:                  Inbox,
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

   /// Drops the messages the plugin will not take any more, after its instance
   /// went.
   pub(super) fn drop_messages(&mut self) {
      if self.takes_calls() {
         // The next instance did not ask.
         self.inbox.forget_answers();
      } else {
         self.inbox = Inbox::default();
      }
   }
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
   mutex.lock().unwrap_or_else(PoisonError::into_inner)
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
            enabling: false,
            reads_ready: false,
            inbox: Inbox::default(),
         }),
         code: Mutex::new(PluginCode {
            wasm_bytes,
            compiled: None,
         }),
         instance: Mutex::new(None),
         long_call: AtomicBool::new(false),
         drawn_ui: Mutex::default(),
         drawn_text: Mutex::default(),
      }
   }

   pub(super) fn id(&self) -> &str {
      self.manifest.id()
   }

   pub(super) fn status(&self) -> MutexGuard<'_, SlotStatus> {
      lock(&self.status)
   }

   /// Waits for the guest call that runs now, if any.
   pub(super) fn instance(&self) -> MutexGuard<'_, Option<ActiveInstance>> {
      lock(&self.instance)
   }

   /// Same as [`Self::instance`] for a frame Discord lays out now, which goes
   /// on without the plugin when that is busy for long.
   pub(super) fn instance_for_frame(&self) -> Option<MutexGuard<'_, Option<ActiveInstance>>> {
      loop {
         match self.instance.try_lock() {
            Ok(instance) => return Some(instance),
            Err(TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => {},
         }
         // The holder begins the long call before it takes a long message out
         // of the inbox, so one of the two shows it.
         if self.waiting() == Some(Waiting::Long) || self.long_call.load(Ordering::SeqCst) {
            return None;
         }
         // Something long may come while the holder is busy with short
         // messages.
         thread::sleep(FRAME_CHECK_INTERVAL);
      }
   }

   pub(super) fn begin_long_call(&self) -> LongCall<'_> {
      self.long_call.store(true, Ordering::SeqCst);
      LongCall(self)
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

   /// Whether the plugin hears about the signed-in accounts.
   pub(super) fn reads_session(&self) -> bool {
      ["READY", "READY_SUPPLEMENTAL"]
         .into_iter()
         .any(|event| self.subscribes_to_gateway_event(event))
   }

   /// Plugins with a lower number start first: those that keep something from
   /// other people, then those that miss messages for good while they are not
   /// started. Gateway events and REST answers wait for a plugin.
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

   pub(super) fn forget_drawn(&self) {
      *lock(&self.drawn_ui) = Drawn::default();
      *lock(&self.drawn_text) = Drawn::default();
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

   /// Keeps calls and messages away from the plugin from now on. Returns
   /// whether it was off already.
   pub(super) fn turn_off(&self) -> bool {
      let mut status = self.status();
      let was_off = status.is_off();
      status.running = false;
      status.starting = false;
      status.breaker.mark_disabled();
      status.drop_messages();
      was_off
   }

   /// Keeps `message` until the plugin takes it. Returns `false` when it never
   /// will.
   pub(super) fn push(&self, message: Message) -> bool {
      let mut status = self.status();
      let wanted = match message {
         // Only the instance that asked can use it.
         Message::Answer(_) => status.running || status.enabling,
         Message::Event(_) | Message::Session(_) | Message::Rest(_) => status.holds_grants(),
      };
      if !wanted {
         return false;
      }
      let kept = status.inbox.push(message);
      if !kept && status.inbox.missed == 1 {
         log::warn!(
            "wasm plugin `{}` misses events, too much already waits for it",
            self.id()
         );
      }
      kept
   }

   /// Has the plugin read what Discord said before it started, before anything
   /// else that waits for it.
   pub(super) fn catch_up(&self, session: &[Arc<GatewayEvent>]) {
      let mut status = self.status();
      if !status.holds_grants() || status.inbox.brings_ready() {
         return;
      }
      for event in session.iter().rev() {
         if self.subscribes_to_gateway_event(&event.name) {
            status.inbox.push_front(Message::Session(Arc::clone(event)));
         }
      }
   }

   pub(super) fn next_message(&self) -> Option<Message> {
      self.status().inbox.pop()
   }

   /// What waits for the plugin, if it can take it now.
   pub(super) fn waiting(&self) -> Option<Waiting> {
      let status = self.status();
      status
         .takes_calls()
         .then(|| status.inbox.waiting())
         .flatten()
   }

   /// Reads, checks and compiles the plugin unless that is done already. Slow;
   /// a second caller waits for the first one.
   pub(super) fn compile(&self, engine: &Engine) -> Result<Arc<Component>, HostInitError> {
      let mut code = lock(&self.code);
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
      let code = lock(&self.code);
      code.wasm_bytes.is_some()
   }
}

#[cfg(test)]
mod tests {
   use std::{
      sync::mpsc::channel,
      thread,
      time::Duration,
   };

   use phencord_sdk::types::{
      ABI_VERSION,
      GatewayEvent,
      PluginManifest,
   };

   use super::*;

   fn slot() -> PluginSlot {
      let manifest = PluginManifest {
         abi_version:      ABI_VERSION,
         id:               "busy".to_owned(),
         name:             "busy".to_owned(),
         version:          "1.0.0".to_owned(),
         description:      String::new(),
         authors:          Vec::new(),
         tags:             Vec::new(),
         default_enabled:  false,
         requires_restart: false,
         dependencies:     Vec::new(),
         needs:            vec![Grant::Gateway],
         settings:         Vec::new(),
      };
      let slot = PluginSlot::new(
         DiscoveredManifest::V1(manifest),
         [0; 32],
         None,
         None,
         PluginSource::User,
      );
      slot.status().running = true;
      slot
   }

   #[test]
   fn frame_that_meets_somebody_about_to_take_a_long_message_goes_on() {
      let slot = slot();
      let event = GatewayEvent {
         name:            "READY".to_owned(),
         payload_json:    "x".repeat(20 * 1024),
         current_user_id: None,
      };
      assert!(slot.push(Message::Event(Arc::new(event))));
      // The long call has not begun, only the instance is taken for it.
      let taken = slot.instance();
      thread::scope(|scope| {
         let (tx, skipped) = channel();
         let slot = &slot;
         scope.spawn(move || tx.send(slot.instance_for_frame().is_none()));
         let skipped = skipped.recv_timeout(Duration::from_secs(20));
         drop(taken);
         assert_eq!(skipped, Ok(true), "the frame waits");
      });
   }
}
