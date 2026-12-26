//! Grant-filtered event dispatch of [`LivePlugins`].

#![forbid(unsafe_code)]

use std::{
   borrow::Cow,
   sync::{
      Arc,
      PoisonError,
   },
};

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
   inbox::Message,
   live::LivePlugins,
   slot::PluginSlot,
};
use crate::{
   engine::EpochWatchdog,
   instance::ActiveInstance,
   limits::{
      MAX_ID_BYTES,
      MAX_MESSAGE_GROWTH_BYTES,
      MAX_MODIFIED_MESSAGE_BYTES,
      MAX_SOUND_DECISION_VOLUME,
      MAX_VOICE_DECISION_VOLUME,
   },
   session::{
      LongEvent,
      MAX_PART_BYTES,
      without_tokens,
   },
};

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

impl LivePlugins {
   /// Dispatches a setting update to the specified active (or restarting)
   /// plugin.
   pub fn dispatch_setting_changed(&self, id: &str, key: &str, value: &SettingValue) {
      if let Some(slot) = self.slot(id) {
         self.call(&slot, |inst, wd| {
            inst.call_on_setting_changed(wd, key, value)
         });
      }
   }

   /// Dispatches a Discord gateway event to active plugins holding
   /// [`Grant::Gateway`] and waits until they took it.
   pub fn dispatch_gateway_event(&self, event: &GatewayEvent) {
      if self.queue_gateway_event(event.clone()) {
         self.run_waiting_events(1);
      }
   }

   /// Keeps a Discord gateway event for the plugins holding [`Grant::Gateway`]
   /// that run or are chosen to run. [`Self::run_waiting_events`] hands it
   /// over, or the next hook call of the plugin does. Returns whether it waits
   /// for a plugin.
   ///
   /// ABI v2 plugins receive only events listed in `gateway_events`. A long
   /// `READY`, `READY_SUPPLEMENTAL` or `GUILD_CREATE` reaches plugins in parts.
   pub fn queue_gateway_event(&self, mut event: GatewayEvent) -> bool {
      if let Cow::Owned(clean) = without_tokens(&event.payload_json) {
         event.payload_json = clean;
      }
      let event = LongEvent::new(event).map(Arc::new).map_err(Arc::new);
      let name = match &event {
         Ok(long) => long.whole().name.as_str(),
         Err(short) => short.name.as_str(),
      };
      // The servers of a long account come by themselves.
      let brings_servers = event.is_ok() && name == "READY";
      let mut waits = false;
      for slot in self.slots().values() {
         if slot.subscribes_to_gateway_event(name)
            || brings_servers && slot.subscribes_to_gateway_event("GUILD_CREATE")
         {
            waits |= slot.push(match &event {
               Ok(long) => Message::Long(Arc::clone(long)),
               Err(short) => Message::Event(Arc::clone(short)),
            });
         }
      }
      waits
   }

   /// Whether plugins get `part` of an event. One too long for their budget
   /// would only trip the circuit breaker.
   pub(super) fn can_be_read(&self, part: &GatewayEvent) -> bool {
      let len = part.payload_json.len();
      let oversized = is_oversized_gateway_event(&part.name, len);
      if oversized && self.should_warn_oversized_gateway(&part.name) {
         log::warn!(
            "skipping oversized {} gateway event ({len} bytes > {MAX_PART_BYTES} byte limit) for WASM plugins",
            part.name,
         );
      }
      !oversized
   }

   /// Chains outgoing message inspection across active plugins holding
   /// [`Grant::OutgoingMessage`].
   pub fn dispatch_outgoing_message(&self, payload_json: &str) -> Verdict {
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
   pub fn dispatch_edit_message(&self, content: &str) -> Verdict {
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
   pub fn dispatch_edit_message_nonblocking(&self, content: &str) -> (Verdict, bool) {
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
   pub fn dispatch_incoming_message(&self, payload_json: &str) -> Verdict {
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
   pub fn dispatch_voice_event(&self, event: &VoiceEvent) -> VoiceDecision {
      match event {
         VoiceEvent::SoundPlay(ev) => self.dispatch_sound_play(ev),
         VoiceEvent::VoiceJoin(_) => self.dispatch_voice_join(event),
         VoiceEvent::VoiceVolume(initial) => self.dispatch_voice_volume(*initial),
      }
   }

   /// Dispatches a UI action event to active plugins holding
   /// [`Grant::UiSurface`].
   pub fn dispatch_ui_action(&self, action: &UiActionEvent) {
      for slot in self.listeners(Grant::UiSurface, ImplementedHooks::UI_ACTION) {
         self.call(&slot, |inst, wd| inst.call_on_ui_action(wd, action));
      }
   }

   /// Dispatches a UI action event strictly to plugin `id` when it holds
   /// [`Grant::UiSurface`] and implements [`ImplementedHooks::UI_ACTION`].
   /// Never requires `GrantV2::UiTapMouse` or `ImplementedHooks::UI_MOUSE`.
   pub fn dispatch_ui_action_for(&self, id: &str, action: &UiActionEvent) -> bool {
      let Some(slot) = self.slot(id) else {
         return false;
      };
      slot.listens(Grant::UiSurface, ImplementedHooks::UI_ACTION)
         && self
            .call(&slot, |inst, wd| inst.call_on_ui_action(wd, action))
            .is_some()
   }

   /// Dispatches a periodic timer tick to active plugins holding
   /// [`Grant::Time`].
   pub fn dispatch_tick(&self, now_ms: u64) {
      for slot in self.listeners(Grant::Time, ImplementedHooks::TICK) {
         self.call(&slot, |inst, wd| inst.call_on_tick(wd, now_ms));
      }
   }

   fn dispatch_sound_play(&self, ev: &SoundPlayEvent) -> VoiceDecision {
      let mut current = ev.clone();
      let mut rename_to: Option<String> = None;
      let mut changed = false;

      for slot in self.listeners(Grant::Sound, ImplementedHooks::VOICE_EVENT) {
         let req = VoiceEvent::SoundPlay(current.clone());
         if let Some(VoiceDecision::Sound(dec)) =
            self.call(&slot, |inst, wd| inst.call_on_voice_event(wd, &req))
         {
            let mut plugin_changed = false;
            if let Some(next_name) = dec.rename_to {
               if is_valid_sound_name(&next_name) {
                  current.name = next_name.clone();
                  rename_to = Some(next_name);
                  plugin_changed = true;
               } else {
                  log::warn!(
                     "wasm plugin `{}` returned invalid sound rename_to",
                     slot.id()
                  );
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

   fn dispatch_voice_join(&self, event: &VoiceEvent) -> VoiceDecision {
      let mut saw_allow = false;

      for slot in self.listeners(Grant::VoiceJoin, ImplementedHooks::VOICE_EVENT) {
         match self.call(&slot, |inst, wd| inst.call_on_voice_event(wd, event)) {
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

   fn dispatch_voice_volume(&self, initial: f32) -> VoiceDecision {
      let mut current = initial;
      let mut changed = false;

      for slot in self.listeners(Grant::VoiceVolume, ImplementedHooks::VOICE_EVENT) {
         let req = VoiceEvent::VoiceVolume(current);
         if let Some(VoiceDecision::Volume(next)) =
            self.call(&slot, |inst, wd| inst.call_on_voice_event(wd, &req))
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

   fn should_warn_oversized_gateway(&self, event_name: &str) -> bool {
      let idx = match event_name {
         "READY" => 0,
         "GUILD_CREATE" => 1,
         "READY_SUPPLEMENTAL" => 2,
         _ => return false,
      };
      let now = self.backend.now_ms();
      let mut warned = self
         .last_oversized_gateway_warn_ms
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      if warned[idx]
         .is_none_or(|last| now.saturating_sub(last) >= OVERSIZED_GATEWAY_WARN_INTERVAL_MS)
      {
         warned[idx] = Some(now);
         true
      } else {
         false
      }
   }

   /// Plugins that take calls of `hook`, sorted by id.
   fn listeners(&self, grant: Grant, hook: ImplementedHooks) -> Vec<Arc<PluginSlot>> {
      self
         .slots()
         .values()
         .filter(|slot| slot.listens(grant, hook))
         .cloned()
         .collect()
   }

   fn dispatch_message_hook<F>(
      &self,
      grant: Grant,
      hook: ImplementedHooks,
      initial: &str,
      honor_block: bool,
      mut call: F,
   ) -> (Verdict, bool)
   where
      F: FnMut(&mut ActiveInstance, &EpochWatchdog, &str) -> Result<Verdict, String>,
   {
      let mut current = initial.to_owned();
      let mut modified = false;
      let mut saw_block = false;

      let max_len = max_modified_message_len(initial.len());
      for slot in self.listeners(grant, hook) {
         let outcome = self.call_about(&slot, &current, |inst, wd| call(inst, wd, &current));
         if apply_verdict_step(
            slot.id(),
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
   matches!(event_name, "READY" | "READY_SUPPLEMENTAL" | "GUILD_CREATE")
      && payload_len > MAX_PART_BYTES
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
      assert!(!is_oversized_gateway_event("READY", MAX_PART_BYTES));
      assert!(is_oversized_gateway_event("READY", MAX_PART_BYTES + 1));
      assert!(is_oversized_gateway_event(
         "GUILD_CREATE",
         MAX_PART_BYTES + 1
      ));
      assert!(!is_oversized_gateway_event(
         "MESSAGE_CREATE",
         MAX_PART_BYTES + 1024
      ));
   }

   #[test]
   fn v2_gateway_subscription_filter_isolates_ready_from_message_only_plugin() {
      use phencord_sdk::{
         types::PluginManifest,
         types_v2::{
            ABI_VERSION_V2,
            PluginManifestV2,
         },
      };

      let backend = Arc::new(crate::MockHostBackend::new());
      let mut host = crate::WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);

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

      let taken_by = |event: &str| -> Vec<String> {
         host.queue_gateway_event(GatewayEvent {
            name:            event.to_owned(),
            payload_json:    "{}".to_owned(),
            current_user_id: None,
         });
         host
            .slots()
            .values()
            .filter(|slot| slot.next_message().is_some())
            .map(|slot| slot.id().to_owned())
            .collect()
      };
      assert_eq!(taken_by("READY"), ["readySub"]);
      assert_eq!(taken_by("MESSAGE_CREATE"), ["msgOnly", "readySub"]);

      // Oversized warning is rate-limited per event kind within the 60s window.
      backend.set_now_ms(1_000);
      assert!(host.should_warn_oversized_gateway("READY"));
      assert!(!host.should_warn_oversized_gateway("READY"));
      assert!(host.should_warn_oversized_gateway("GUILD_CREATE"));
      backend.set_now_ms(1_000 + OVERSIZED_GATEWAY_WARN_INTERVAL_MS);
      assert!(host.should_warn_oversized_gateway("READY"));
   }

   /// A short event reaches a plugin in one piece, a long one in parts.
   #[test]
   fn plugins_never_hear_a_token() {
      use phencord_sdk::{
         types::PluginManifest,
         types_v2::PluginManifestV2,
      };
      use serde_json::json;

      let mut host = crate::WasmPluginHost::new(Arc::new(crate::MockHostBackend::new()));
      host.register_v2_slot_for_tests(PluginManifestV2 {
         base:           PluginManifest {
            needs: vec![Grant::Gateway],
            ..crate::tests::sample_manifest("listener")
         },
         needs_v2:       vec![],
         gateway_events: ["READY", "GUILD_CREATE"].map(str::to_owned).to_vec(),
         hooks:          ImplementedHooks::GATEWAY_EVENT,
      });
      // It has no code, but takes events while it waits for its restart.
      host.record_trap_for_test("listener", 1_000);
      let slot = host.slot("listener").unwrap();

      for (filler, pieces) in [(0, 1), (crate::MAX_GATEWAY_LARGE_PAYLOAD_BYTES, 2)] {
         let ready = json!({
            "auth_token": "SECRET",
            "user": { "id": "1", "username": "me" },
            "connected_accounts": [{ "type": "spotify", "access_token": "SECRET" }],
            "guilds": [{ "id": "10", "token": "SECRET", "description": "x".repeat(filler) }]
         });
         host.queue_gateway_event(GatewayEvent {
            name:            "READY".to_owned(),
            payload_json:    ready.to_string(),
            current_user_id: None,
         });
         let mut heard = Vec::new();
         while let Some(message) = slot.next_message() {
            match message {
               Message::Event(event) => heard.push(event),
               Message::Long(long) => {
                  heard.extend_from_slice(long.parts(|whole| host.parts_of(whole)));
               },
               _ => unreachable!("only READY was sent"),
            }
         }
         assert_eq!(heard.len(), pieces);
         let is_clean = |event: &Arc<GatewayEvent>| !event.payload_json.contains("SECRET");
         assert!(heard.iter().all(is_clean), "{filler}");
      }
   }
}
