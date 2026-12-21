//! Grant-filtered event dispatch, lazy restart, and trap recovery for
//! [`WasmPluginHost`].

#![forbid(unsafe_code)]

use phencord_sdk::{
   types::{
      GatewayEvent,
      Grant,
      SettingValue,
      SoundDecision,
      SoundPlayEvent,
      UiActionEvent,
      Verdict,
      VoiceDecision,
      VoiceEvent,
   },
   types_v2::ImplementedHooks,
};

use super::{
   PluginSlot,
   WasmPluginHost,
};
use crate::{
   breaker::BreakerOutcome,
   engine::EpochWatchdog,
   instance::ActiveInstance,
   limits::{
      MAX_ID_BYTES,
      MAX_MESSAGE_GROWTH_BYTES,
      MAX_MODIFIED_MESSAGE_BYTES,
      MAX_SOUND_DECISION_VOLUME,
      MAX_VOICE_DECISION_VOLUME,
   },
};

pub const MAX_GATEWAY_LARGE_PAYLOAD_BYTES: usize = 400 * 1024;
const OVERSIZED_GATEWAY_WARN_INTERVAL_MS: u64 = 60_000;

pub(crate) fn is_valid_sound_name(name: &str) -> bool {
   !name.is_empty()
      && name.len() <= MAX_ID_BYTES
      && name
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub(crate) fn clamp_sound_volume(volume: f32) -> Option<f32> {
   volume
      .is_finite()
      .then(|| volume.clamp(0.0, MAX_SOUND_DECISION_VOLUME))
}

pub(crate) fn clamp_voice_volume(volume: f32) -> Option<f32> {
   volume
      .is_finite()
      .then(|| volume.clamp(0.0, MAX_VOICE_DECISION_VOLUME))
}

pub(crate) fn max_modified_message_len(initial_len: usize) -> usize {
   MAX_MODIFIED_MESSAGE_BYTES.min(initial_len.saturating_add(MAX_MESSAGE_GROWTH_BYTES))
}

impl WasmPluginHost {
   /// Dispatches a setting update to the specified active (or restarting)
   /// plugin.
   pub fn dispatch_setting_changed(&mut self, id: &str, key: &str, value: &SettingValue) {
      if !self.prepare_dispatch(id) {
         return;
      }
      self.invoke_on_slot(id, |inst, wd| inst.call_on_setting_changed(wd, key, value));
   }

   /// Dispatches a Discord gateway event to active plugins holding
   /// [`Grant::Gateway`]. ABI v2 plugins receive only events listed in
   /// `gateway_events`; oversized `READY`/`GUILD_CREATE` payloads are skipped
   /// gracefully before entering WASM to avoid exhausting fuel and tripping the
   /// circuit breaker.
   pub fn dispatch_gateway_event(&mut self, event: &GatewayEvent) {
      if is_oversized_gateway_event(&event.name, event.payload_json.len()) {
         if self.should_warn_oversized_gateway(&event.name) {
            log::warn!(
               "skipping oversized {} gateway event ({} bytes > {MAX_GATEWAY_LARGE_PAYLOAD_BYTES} byte limit) for WASM plugins",
               event.name,
               event.payload_json.len(),
            );
         }
         return;
      }
      let ids = self.eligible_ids_for_gateway_event(&event.name);
      for id in ids {
         if !self.prepare_dispatch(&id) {
            continue;
         }
         self.invoke_on_slot(&id, |inst, wd| inst.call_on_gateway_event(wd, event));
      }
   }

   /// Chains outgoing message inspection across active plugins holding
   /// [`Grant::OutgoingMessage`].
   pub fn dispatch_outgoing_message(&mut self, payload_json: &str) -> Verdict {
      self
         .dispatch_message_hook(
            Grant::OutgoingMessage,
            ImplementedHooks::OUTGOING_MESSAGE,
            payload_json,
            true,
            |inst, wd, s| inst.call_on_outgoing_message(wd, s),
         )
         .0
   }

   /// Chains edited message inspection across active plugins holding
   /// [`Grant::EditMessage`].
   pub fn dispatch_edit_message(&mut self, content: &str) -> Verdict {
      self
         .dispatch_message_hook(
            Grant::EditMessage,
            ImplementedHooks::EDIT_MESSAGE,
            content,
            true,
            |inst, wd, s| inst.call_on_edit_message(wd, s),
         )
         .0
   }

   /// Chains edited message inspection without aborting on [`Verdict::Block`],
   /// preserving earlier [`Verdict::Modified`] edits and reporting whether any
   /// plugin requested a block.
   pub fn dispatch_edit_message_nonblocking(&mut self, content: &str) -> (Verdict, bool) {
      self.dispatch_message_hook(
         Grant::EditMessage,
         ImplementedHooks::EDIT_MESSAGE,
         content,
         false,
         |inst, wd, s| inst.call_on_edit_message(wd, s),
      )
   }

   /// Chains incoming message transforms across active plugins holding
   /// [`Grant::IncomingMessage`].
   pub fn dispatch_incoming_message(&mut self, payload_json: &str) -> Verdict {
      self
         .dispatch_message_hook(
            Grant::IncomingMessage,
            ImplementedHooks::INCOMING_MESSAGE,
            payload_json,
            true,
            |inst, wd, s| inst.call_on_incoming_message(wd, s),
         )
         .0
   }

   /// Dispatches a voice/audio event strictly to plugins holding its
   /// corresponding grant.
   pub fn dispatch_voice_event(&mut self, event: &VoiceEvent) -> VoiceDecision {
      match event {
         VoiceEvent::SoundPlay(ev) => self.dispatch_sound_play(ev),
         VoiceEvent::VoiceJoin(_) => self.dispatch_voice_join(event),
         VoiceEvent::VoiceVolume(initial) => self.dispatch_voice_volume(*initial),
      }
   }

   /// Dispatches a UI action event to active plugins holding
   /// [`Grant::UiSurface`].
   pub fn dispatch_ui_action(&mut self, action: &UiActionEvent) {
      let ids = self.eligible_ids_for_hook(Grant::UiSurface, ImplementedHooks::UI_ACTION);
      for id in ids {
         if !self.prepare_dispatch(&id) {
            continue;
         }
         self.invoke_on_slot(&id, |inst, wd| inst.call_on_ui_action(wd, action));
      }
   }

   /// Dispatches a UI action event strictly to plugin `id` when it holds
   /// [`Grant::UiSurface`] and implements [`ImplementedHooks::UI_ACTION`].
   /// Never requires `GrantV2::UiTapMouse` or `ImplementedHooks::UI_MOUSE`.
   pub fn dispatch_ui_action_for(&mut self, id: &str, action: &UiActionEvent) -> bool {
      if !self.slots.get(id).is_some_and(|s| {
         s.grants.contains(Grant::UiSurface)
            && Self::slot_implements_hook(s, ImplementedHooks::UI_ACTION)
            && (s.active.is_some() || s.breaker.needs_restart())
      }) {
         return false;
      }
      if !self.prepare_dispatch(id) {
         return false;
      }
      self
         .invoke_on_slot(id, |inst, wd| inst.call_on_ui_action(wd, action))
         .is_some()
   }

   /// Dispatches a periodic timer tick to active plugins holding
   /// [`Grant::Time`].
   pub fn dispatch_tick(&mut self, now_ms: u64) {
      let ids = self.eligible_ids_for_hook(Grant::Time, ImplementedHooks::TICK);
      for id in ids {
         if !self.prepare_dispatch(&id) {
            continue;
         }
         self.invoke_on_slot(&id, |inst, wd| inst.call_on_tick(wd, now_ms));
      }
   }

   fn dispatch_sound_play(&mut self, ev: &SoundPlayEvent) -> VoiceDecision {
      let ids = self.eligible_ids_for_hook(Grant::Sound, ImplementedHooks::VOICE_EVENT);
      let mut current = ev.clone();
      let mut rename_to: Option<String> = None;
      let mut changed = false;

      for id in ids {
         if !self.prepare_dispatch(&id) {
            continue;
         }
         let req = VoiceEvent::SoundPlay(current.clone());
         if let Some(VoiceDecision::Sound(dec)) =
            self.invoke_on_slot(&id, |inst, wd| inst.call_on_voice_event(wd, &req))
         {
            let mut plugin_changed = false;
            if let Some(next_name) = dec.rename_to {
               if is_valid_sound_name(&next_name) {
                  current.name = next_name.clone();
                  rename_to = Some(next_name);
                  plugin_changed = true;
               } else {
                  log::warn!("wasm plugin `{id}` returned invalid sound rename_to");
               }
            }
            if let Some(clamped) = clamp_sound_volume(dec.volume) {
               current.volume = clamped;
               plugin_changed = true;
            }
            if dec.mute {
               return VoiceDecision::Sound(SoundDecision {
                  rename_to,
                  volume: current.volume,
                  mute: true,
               });
            }
            changed |= plugin_changed;
         }
      }

      if changed {
         VoiceDecision::Sound(SoundDecision {
            rename_to,
            volume: current.volume,
            mute: false,
         })
      } else {
         VoiceDecision::Pass
      }
   }

   fn dispatch_voice_join(&mut self, event: &VoiceEvent) -> VoiceDecision {
      let ids = self.eligible_ids_for_hook(Grant::VoiceJoin, ImplementedHooks::VOICE_EVENT);
      let mut saw_allow = false;

      for id in ids {
         if !self.prepare_dispatch(&id) {
            continue;
         }
         match self.invoke_on_slot(&id, |inst, wd| inst.call_on_voice_event(wd, event)) {
            Some(VoiceDecision::AllowJoin(false)) => return VoiceDecision::AllowJoin(false),
            Some(VoiceDecision::AllowJoin(true)) => saw_allow = true,
            _ => {},
         }
      }

      if saw_allow {
         VoiceDecision::AllowJoin(true)
      } else {
         VoiceDecision::Pass
      }
   }

   fn dispatch_voice_volume(&mut self, initial: f32) -> VoiceDecision {
      let ids = self.eligible_ids_for_hook(Grant::VoiceVolume, ImplementedHooks::VOICE_EVENT);
      let mut current = initial;
      let mut changed = false;

      for id in ids {
         if !self.prepare_dispatch(&id) {
            continue;
         }
         let req = VoiceEvent::VoiceVolume(current);
         if let Some(VoiceDecision::Volume(next)) =
            self.invoke_on_slot(&id, |inst, wd| inst.call_on_voice_event(wd, &req))
         {
            if let Some(clamped) = clamp_voice_volume(next) {
               current = clamped;
               changed = true;
            }
         }
      }

      if changed {
         VoiceDecision::Volume(current)
      } else {
         VoiceDecision::Pass
      }
   }

   pub(super) fn slot_implements_hook(slot: &PluginSlot, hook: ImplementedHooks) -> bool {
      match slot.manifest.v2() {
         Some(m2) if !m2.hooks.is_empty() => m2.hooks.contains(hook),
         _ => true,
      }
   }

   pub(super) fn slot_subscribes_to_gateway_event(slot: &PluginSlot, event_name: &str) -> bool {
      match slot.manifest.v2() {
         Some(m2) => m2.gateway_events.iter().any(|ev| ev == event_name),
         None => true,
      }
   }

   pub(super) fn eligible_ids_for_gateway_event(&self, event_name: &str) -> Vec<String> {
      self
         .slots
         .iter()
         .filter(|(_, s)| {
            s.grants.contains(Grant::Gateway)
               && Self::slot_implements_hook(s, ImplementedHooks::GATEWAY_EVENT)
               && Self::slot_subscribes_to_gateway_event(s, event_name)
               && (s.active.is_some() || s.breaker.needs_restart())
         })
         .map(|(id, _)| id.clone())
         .collect()
   }

   fn should_warn_oversized_gateway(&mut self, event_name: &str) -> bool {
      let idx = match event_name {
         "READY" => 0,
         "GUILD_CREATE" => 1,
         _ => return false,
      };
      let now = self.backend.now_ms();
      let prev = self.last_oversized_gateway_warn_ms[idx];
      if prev.is_none_or(|last| now.saturating_sub(last) >= OVERSIZED_GATEWAY_WARN_INTERVAL_MS) {
         self.last_oversized_gateway_warn_ms[idx] = Some(now);
         true
      } else {
         false
      }
   }

   fn eligible_ids_for_hook(&self, grant: Grant, hook: ImplementedHooks) -> Vec<String> {
      self
         .slots
         .iter()
         .filter(|(_, s)| {
            s.grants.contains(grant)
               && Self::slot_implements_hook(s, hook)
               && (s.active.is_some() || s.breaker.needs_restart())
         })
         .map(|(id, _)| id.clone())
         .collect()
   }

   pub(super) fn prepare_dispatch(&mut self, id: &str) -> bool {
      let needs_restart = self
         .slots
         .get(id)
         .is_some_and(|s| s.active.is_none() && s.breaker.needs_restart());
      if needs_restart {
         if let Err(err) = self.enable_plugin(id) {
            log::warn!("failed to restart wasm plugin `{id}`: {err}");
            return false;
         }
      }
      self.slots.get(id).is_some_and(|s| s.active.is_some())
   }

   fn dispatch_message_hook<F>(
      &mut self,
      grant: Grant,
      hook: ImplementedHooks,
      initial: &str,
      honor_block: bool,
      mut call: F,
   ) -> (Verdict, bool)
   where
      F: FnMut(&mut ActiveInstance, &EpochWatchdog, &str) -> Result<Verdict, String>,
   {
      let ids = self.eligible_ids_for_hook(grant, hook);
      let mut current = initial.to_owned();
      let mut modified = false;
      let mut saw_block = false;

      let max_len = max_modified_message_len(initial.len());
      for id in ids {
         if !self.prepare_dispatch(&id) {
            continue;
         }
         let outcome = self.invoke_on_slot(&id, |inst, wd| call(inst, wd, &current));
         if apply_verdict_step(
            &id,
            outcome,
            &mut current,
            &mut modified,
            &mut saw_block,
            max_len,
            honor_block,
         ) {
            return (Verdict::Block, true);
         }
      }

      let verdict = if modified {
         Verdict::Modified(current)
      } else {
         Verdict::Pass
      };
      (verdict, saw_block)
   }

   pub(super) fn invoke_on_slot<R>(
      &mut self,
      id: &str,
      f: impl FnOnce(&mut ActiveInstance, &EpochWatchdog) -> Result<R, String>,
   ) -> Option<R> {
      let runtime = self.runtime.clone()?;
      let slot = self.slots.get_mut(id)?;
      let active = slot.active.as_mut()?;
      match f(active, &runtime.watchdog) {
         Ok(value) => Some(value),
         Err(reason) => {
            // Immediately drop the poisoned store and revoke all host
            // resources.
            if let Some(poisoned) = slot.active.take() {
               poisoned.cleanup_after_trap();
            } else {
               self.backend.revoke_plugin_resources(id);
               self.backend.revoke_plugin_v2_resources(id);
            }
            let outcome = slot
               .breaker
               .record_trap(self.backend.now_ms(), reason.clone());
            self.bump_revision();
            match outcome {
               BreakerOutcome::NeedsRestart => {
                  log::warn!("wasm plugin `{id}` trapped (will restart): {reason}");
               },
               BreakerOutcome::Tripped => {
                  log::error!("wasm plugin `{id}` circuit breaker tripped: {reason}");
               },
            }
            None
         },
      }
   }
}

fn apply_verdict_step(
   id: &str,
   outcome: Option<Verdict>,
   current: &mut String,
   modified: &mut bool,
   saw_block: &mut bool,
   max_len: usize,
   honor_block: bool,
) -> bool {
   match outcome {
      Some(Verdict::Modified(next)) => {
         if next.len() <= max_len {
            *current = next;
            *modified = true;
         } else {
            log::warn!(
               "wasm plugin `{id}` modified message exceeded {max_len} bytes ({})",
               next.len()
            );
         }
      },
      Some(Verdict::Block) => {
         *saw_block = true;
         if honor_block {
            return true;
         }
      },
      _ => {},
   }
   false
}

fn is_oversized_gateway_event(event_name: &str, payload_len: usize) -> bool {
   matches!(event_name, "READY" | "GUILD_CREATE") && payload_len > MAX_GATEWAY_LARGE_PAYLOAD_BYTES
}

#[cfg(test)]
mod tests {
   use super::*;

   fn fold_outcomes(
      initial: &str,
      honor_block: bool,
      steps: Vec<(&str, Option<Verdict>)>,
   ) -> (Verdict, bool) {
      let mut current = initial.to_owned();
      let mut modified = false;
      let mut saw_block = false;
      let max_len = max_modified_message_len(initial.len());
      for (id, outcome) in steps {
         if apply_verdict_step(
            id,
            outcome,
            &mut current,
            &mut modified,
            &mut saw_block,
            max_len,
            honor_block,
         ) {
            return (Verdict::Block, true);
         }
      }
      let verdict = if modified {
         Verdict::Modified(current)
      } else {
         Verdict::Pass
      };
      (verdict, saw_block)
   }

   #[test]
   fn nonblocking_dispatch_preserves_earlier_modified_when_later_plugin_blocks() {
      let out = fold_outcomes(r#"{"content":"raw"}"#, false, vec![
         (
            "pluginA",
            Some(Verdict::Modified(r#"{"content":"clean"}"#.to_owned())),
         ),
         ("pluginB", Some(Verdict::Block)),
      ]);
      assert_eq!(
         out,
         (Verdict::Modified(r#"{"content":"clean"}"#.to_owned()), true)
      );

      let chained = fold_outcomes("raw", false, vec![
         ("pluginA", Some(Verdict::Modified("first".to_owned()))),
         ("pluginB", Some(Verdict::Block)),
         ("pluginC", Some(Verdict::Modified("second".to_owned()))),
      ]);
      assert_eq!(chained, (Verdict::Modified("second".to_owned()), true));

      let block_only = fold_outcomes("raw", false, vec![("pluginB", Some(Verdict::Block))]);
      assert_eq!(block_only, (Verdict::Pass, true));
   }

   #[test]
   fn blocking_dispatch_short_circuits_on_block() {
      let out = fold_outcomes(r#"{"content":"raw"}"#, true, vec![
         (
            "pluginA",
            Some(Verdict::Modified(r#"{"content":"clean"}"#.to_owned())),
         ),
         ("pluginB", Some(Verdict::Block)),
         (
            "pluginC",
            Some(Verdict::Modified(r#"{"content":"later"}"#.to_owned())),
         ),
      ]);
      assert_eq!(out, (Verdict::Block, true));
   }

   #[test]
   fn oversized_gateway_guard_applies_strictly_above_cap_for_large_events() {
      assert!(!is_oversized_gateway_event(
         "READY",
         MAX_GATEWAY_LARGE_PAYLOAD_BYTES
      ));
      assert!(is_oversized_gateway_event(
         "READY",
         MAX_GATEWAY_LARGE_PAYLOAD_BYTES + 1
      ));
      assert!(is_oversized_gateway_event(
         "GUILD_CREATE",
         MAX_GATEWAY_LARGE_PAYLOAD_BYTES + 1
      ));
      assert!(!is_oversized_gateway_event(
         "MESSAGE_CREATE",
         MAX_GATEWAY_LARGE_PAYLOAD_BYTES + 1024
      ));
   }

   #[test]
   fn v2_gateway_subscription_filter_isolates_ready_from_message_only_plugin() {
      use std::sync::Arc;

      use phencord_sdk::{
         types::PluginManifest,
         types_v2::{
            ABI_VERSION_V2,
            PluginManifestV2,
         },
      };

      let backend = Arc::new(crate::MockHostBackend::new());
      let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);

      let make_v2 = |id: &str, events: &[&str]| {
         PluginManifestV2 {
            base:           PluginManifest {
               abi_version:      ABI_VERSION_V2,
               id:               id.to_owned(),
               name:             id.to_owned(),
               version:          "0.2.0".to_owned(),
               description:      "test".to_owned(),
               authors:          vec![],
               tags:             vec![],
               default_enabled:  false,
               requires_restart: false,
               dependencies:     vec![],
               needs:            vec![Grant::Gateway],
               settings:         vec![],
            },
            needs_v2:       vec![],
            gateway_events: events.iter().map(|s| (*s).to_owned()).collect(),
            hooks:          ImplementedHooks::GATEWAY_EVENT,
         }
      };

      host.register_v2_slot_for_tests(make_v2("msgOnly", &["MESSAGE_CREATE"]));
      host.register_v2_slot_for_tests(make_v2("readySub", &["READY", "MESSAGE_CREATE"]));
      host.register_v2_slot_for_tests(make_v2("emptySub", &[]));
      // Mark slots eligible via NeedsRestart without instantiating Wasmtime.
      host.record_trap_for_test("msgOnly", 1_000);
      host.record_trap_for_test("readySub", 1_000);
      host.record_trap_for_test("emptySub", 1_000);

      assert_eq!(host.eligible_ids_for_gateway_event("READY"), vec![
         "readySub".to_owned()
      ]);
      assert_eq!(host.eligible_ids_for_gateway_event("MESSAGE_CREATE"), vec![
         "msgOnly".to_owned(),
         "readySub".to_owned()
      ]);

      // Oversized warning is rate-limited per event kind within the 60s window.
      backend.set_now_ms(1_000);
      assert!(host.should_warn_oversized_gateway("READY"));
      assert!(!host.should_warn_oversized_gateway("READY"));
      assert!(host.should_warn_oversized_gateway("GUILD_CREATE"));
      backend.set_now_ms(1_000 + OVERSIZED_GATEWAY_WARN_INTERVAL_MS);
      assert!(host.should_warn_oversized_gateway("READY"));
   }
}
