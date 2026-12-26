//! Unit tests for `VcNarrator` (`vcNarrator`).

use phencord_sdk::{
   GatewayEvent,
   Grant,
   SettingReader,
   Settings,
   testing::{
      MockHost,
      TestHarness,
   },
};
use serde_json::{
   Value,
   json,
};

use super::*;

fn gw_event(name: &str, payload: Value, current_user_id: Option<&str>) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: current_user_id.map(str::to_owned),
   }
}

#[test]
fn manifest_declares_exact_12_settings_and_grants() {
   let manifest = VcNarrator::manifest();
   assert_eq!(manifest.id, "vcNarrator");
   assert_eq!(manifest.name, "VcNarrator");
   assert!(!manifest.default_enabled);
   assert_eq!(manifest.tags, vec!["Voice", "Accessibility"]);
   assert_eq!(manifest.needs, vec![Grant::Gateway, Grant::Narrator]);

   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "voice",
      "volume",
      "rate",
      "sayOwnName",
      "latinOnly",
      "joinMessage",
      "leaveMessage",
      "moveMessage",
      "muteMessage",
      "unmuteMessage",
      "deafenMessage",
      "undeafenMessage",
   ]);
}

#[test]
fn expands_all_placeholders_honors_latin_only_and_prevents_recursive_expansion() {
   let mut host = MockHost::for_plugin::<VcNarrator>();
   host.set_string("voice", "Samantha");
   host.set_number("volume", 0.75);
   host.set_number("rate", 1.5);
   host.set_bool("sayOwnName", false);
   host.set_bool("latinOnly", true);
   host.set_string(
      "moveMessage",
      "{{NICKNAME}} ({{DISPLAY_NAME}} / {{USER}}) hopped into {{CHANNEL}}",
   );

   let settings = VcNarratorSettings::load(&host);
   assert_eq!(settings.trimmed_voice().as_deref(), Some("Samantha"));
   assert!((settings.volume - 0.75).abs() < 1.0e-6);
   assert!((settings.rate - 1.5).abs() < 1.0e-6);

   // Non-Latin glyphs (Cyrillic, CJK, emoji, stars) are stripped while accented
   // Latin stays.
   let utt = format_narrator_announcement(&settings, NarratorEvent::Move, NarratorIdentity {
      username:     "★alice_dev🔥",
      display_name: Some("Привет Café"),
      nickname:     Some("日本語 Alice"),
      channel_name: "🎮 General 音声",
      is_self:      false,
   })
   .expect("expected narrator utterance");
   assert_eq!(utt.text, "Alice (Café / alice_dev) hopped into General");
   assert_eq!(utt.voice.as_deref(), Some("Samantha"));
   assert!((utt.volume - 0.75).abs() < 1.0e-6);
   assert!((utt.rate - 1.5).abs() < 1.0e-6);

   // Self mute with sayOwnName=false omits user name cleanly.
   let self_mute = format_narrator_announcement(&settings, NarratorEvent::Mute, NarratorIdentity {
      username:     "alice",
      display_name: Some("Alice"),
      nickname:     None,
      channel_name: "General",
      is_self:      true,
   });
   assert_eq!(self_mute.map(|u| u.text).as_deref(), Some("muted"));

   // Self deafen with sayOwnName=true includes own name.
   host.set_bool("sayOwnName", true);
   host.set_bool("latinOnly", false);
   let settings2 = VcNarratorSettings::load(&host);
   let self_deaf =
      format_narrator_announcement(&settings2, NarratorEvent::Deafen, NarratorIdentity {
         username:     "Алиса",
         display_name: None,
         nickname:     None,
         channel_name: "General",
         is_self:      true,
      });
   assert_eq!(self_deaf.map(|u| u.text).as_deref(), Some("Алиса deafened"));

   // Placeholder injection safety: username containing "{{CHANNEL}}" is NOT
   // expanded again.
   let injected = format_narrator_announcement(&settings2, NarratorEvent::Join, NarratorIdentity {
      username:     "{{CHANNEL}}",
      display_name: None,
      nickname:     None,
      channel_name: "Secret",
      is_self:      false,
   });
   assert_eq!(
      injected.map(|u| u.text).as_deref(),
      Some("{{CHANNEL}} joined")
   );

   // Zero volume and blank templates suppress speech.
   host.set_number("volume", 0.0);
   assert!(
      format_narrator_announcement(
         &VcNarratorSettings::load(&host),
         NarratorEvent::Join,
         NarratorIdentity {
            username:     "bob",
            display_name: None,
            nickname:     None,
            channel_name: "General",
            is_self:      false,
         },
      )
      .is_none()
   );

   // Out-of-range numeric settings clamp cleanly.
   host.set_number("volume", 9.0);
   host.set_number("rate", 0.01);
   let clamped = VcNarratorSettings::load(&host);
   assert!((clamped.volume - 1.0).abs() < 1.0e-6);
   assert!((clamped.rate - 0.1).abs() < 1.0e-6);
   assert!(host.get_string("missing").is_none());
}

#[test]
fn latin_only_falls_back_to_login_for_names_without_latin_letters() {
   let mut host = MockHost::for_plugin::<VcNarrator>();
   host.set_bool("latinOnly", true);
   host.set_string("moveMessage", "{{NICKNAME}} ({{DISPLAY_NAME}}) moved");
   let utt = format_narrator_announcement(
      &VcNarratorSettings::load(&host),
      NarratorEvent::Move,
      NarratorIdentity {
         username:     "alice_dev",
         display_name: Some("Алиса"),
         nickname:     Some("日本語"),
         channel_name: "General",
         is_self:      false,
      },
   );
   assert_eq!(
      utt.map(|u| u.text).as_deref(),
      Some("alice_dev (alice_dev) moved")
   );
}

#[test]
fn ingests_ready_voice_states_and_classifies_self_and_peer_transitions() {
   let mut harness = TestHarness::<VcNarrator>::new();
   harness.enable().expect("enable");

   let ready = json!({
       "guilds": [{
           "id": "g-voice-1",
           "channels": [
               { "id": "vc-1", "name": "Lobby" },
               { "id": "vc-2", "name": "Gaming" }
           ],
           "voice_states": [
               { "user_id": "u-voice-1", "channel_id": "vc-1", "self_mute": false, "self_deaf": false }
           ]
       }]
   });
   harness.dispatch_gateway(&gw_event("READY", ready, Some("42")));
   let seeded = harness
      .plugin()
      .tracked_voice_state("u-voice-1")
      .expect("READY should seed voice state");
   assert_eq!(seeded.channel_id.as_deref(), Some("vc-1"));
   assert_eq!(harness.plugin().lookup_channel_name("vc-1"), Some("Lobby"));

   let prev = TrackedVoiceState {
      channel_id: Some("vc-1".to_owned()),
      self_mute:  false,
      self_deaf:  false,
   };
   let next = TrackedVoiceState {
      channel_id: Some("vc-2".to_owned()),
      self_mute:  false,
      self_deaf:  false,
   };
   assert_eq!(
      classify_voice_state_transition(true, &prev, &next, Some("vc-1")),
      Some(NarratorEvent::Move)
   );
   assert_eq!(
      classify_voice_state_transition(false, &prev, &next, Some("vc-1")),
      Some(NarratorEvent::Leave)
   );
   assert_eq!(
      classify_voice_state_transition(false, &prev, &next, Some("vc-2")),
      Some(NarratorEvent::Join)
   );

   harness.disable();
   assert!(harness.plugin().tracked_voice_state("u-voice-1").is_none());
   assert_eq!(harness.host().narrator_stops, 1);
}

#[test]
fn ignores_own_other_devices_and_speaks_for_dm_and_partial_channels() {
   let mut host = MockHost::for_plugin::<VcNarrator>();
   host.current_user_id = Some("42".to_owned());
   let mut harness = TestHarness::<VcNarrator>::with_host(host);
   harness.enable().expect("enable");

   harness.dispatch_gateway(&gw_event(
      "READY",
      json!({
          "user": { "id": "42" },
          "session_id": "here",
          "users": [{ "id": "7", "username": "bob", "global_name": "Bob" }],
          "guilds": [{
              "id": "1",
              "data_mode": "partial",
              "partial_updates": { "channels": [{ "id": "771", "name": "Partial Voice" }] }
          }]
      }),
      None,
   ));
   assert_eq!(
      harness.plugin().lookup_channel_name("771"),
      Some("Partial Voice")
   );

   // A server of a long `READY` comes by itself.
   harness.dispatch_gateway(&gw_event(
      "GUILD_CREATE",
      json!({
          "id": "2",
          "partial_updates": { "channels": [{ "id": "772", "name": "Renamed Voice" }] }
      }),
      None,
   ));
   assert_eq!(
      harness.plugin().lookup_channel_name("772"),
      Some("Renamed Voice")
   );

   harness.dispatch_gateway(&gw_event(
      "READY_SUPPLEMENTAL",
      json!({
          "guilds": [{
              "id": "1",
              "voice_states": [
                  { "user_id": "7", "channel_id": "11", "session_id": "x" },
                  { "user_id": "42", "channel_id": "11", "session_id": "phone" }
              ]
          }]
      }),
      None,
   ));
   assert_eq!(
      harness
         .plugin()
         .tracked_voice_state("7")
         .and_then(|s| s.channel_id.as_deref()),
      Some("11")
   );
   assert_eq!(
      harness
         .plugin()
         .tracked_voice_state("42")
         .and_then(|s| s.channel_id.as_deref()),
      None
   );

   harness.dispatch_gateway(&gw_event(
      "VOICE_STATE_UPDATE_BATCH",
      json!({ "voice_states": [{ "user_id": "8", "channel_id": "12" }] }),
      None,
   ));
   assert_eq!(
      harness
         .plugin()
         .tracked_voice_state("8")
         .and_then(|s| s.channel_id.as_deref()),
      Some("12")
   );

   // Join voice on this device, then move to the partial-mode channel, then
   // peer joins.
   harness.dispatch_gateway(&gw_event(
      "VOICE_STATE_UPDATE",
      json!({ "user_id": "42", "channel_id": "11", "session_id": "here" }),
      None,
   ));
   harness.dispatch_gateway(&gw_event(
      "VOICE_STATE_UPDATE",
      json!({ "user_id": "42", "channel_id": "771", "session_id": "here" }),
      None,
   ));
   harness.dispatch_gateway(&gw_event(
      "VOICE_STATE_UPDATE",
      json!({ "user_id": "7", "channel_id": "771" }),
      None,
   ));
   harness.dispatch_gateway(&gw_event(
      "VOICE_STATE_UPDATE",
      json!({ "user_id": "42", "channel_id": "771", "session_id": "here", "self_mute": true }),
      None,
   ));

   let spoken: Vec<&str> = harness
      .host()
      .narrator_utterances
      .iter()
      .map(|u| u.text.as_str())
      .collect();
   assert_eq!(spoken, vec![
      "joined",
      "moved to Partial Voice",
      "bob joined",
      "muted"
   ]);
}

#[test]
fn ready_falls_back_to_payload_user_id_and_skips_unrelated_and_unknown_fields() {
   // Neither event.current_user_id nor host.current_user_id is set.
   let mut harness = TestHarness::<VcNarrator>::new();
   harness.enable().expect("enable");

   // Unrelated malformed events are ignored before JSON parsing.
   harness.dispatch_gateway(&GatewayEvent {
      name:            "MESSAGE_CREATE".to_owned(),
      payload_json:    "{not-json".to_owned(),
      current_user_id: None,
   });

   // READY includes extra large/unknown fields and supplies user.id as
   // fallback.
   harness.dispatch_gateway(&gw_event(
      "READY",
      json!({
          "user": { "id": 4242u64 },
          "session_id": "primary",
          "relationships": vec![json!({ "id": "r1", "type": 1 }); 50],
          "guilds": [{
              "id": "1",
              "roles": vec![json!({ "id": "role", "name": "big" }); 50],
              "channels": [{ "id": "vc-1", "name": "Lounge" }],
              "voice_states": [
                  { "user_id": "4242", "channel_id": "vc-1", "session_id": "phone" },
                  { "user_id": "7", "channel_id": "vc-1", "session_id": "other" }
              ]
          }]
      }),
      None,
   ));

   // Other-device self session must be masked out using READY user.id fallback.
   assert_eq!(
      harness
         .plugin()
         .tracked_voice_state("4242")
         .and_then(|s| s.channel_id.as_deref()),
      None
   );
   assert_eq!(
      harness
         .plugin()
         .tracked_voice_state("7")
         .and_then(|s| s.channel_id.as_deref()),
      Some("vc-1")
   );
   assert_eq!(harness.plugin().lookup_channel_name("vc-1"), Some("Lounge"));
}

#[test]
fn keeps_the_voice_channels_of_every_server() {
   let mut harness = TestHarness::<VcNarrator>::new();
   harness.enable().expect("enable");
   let guilds: Vec<_> = (0..200)
      .map(|guild| {
         let mut channels: Vec<_> = (0..60)
            .map(|n| json!({ "id": format!("{guild}-text-{n}"), "name": "chat", "type": 0 }))
            .collect();
         channels.extend(
            (0..12)
               .map(|n| json!({ "id": format!("{guild}-voice-{n}"), "name": "Room", "type": 2 })),
         );
         channels.push(json!({ "id": format!("{guild}-stage"), "name": "Stage", "type": 13 }));
         json!({ "id": guild.to_string(), "channels": channels })
      })
      .collect();
   harness.dispatch_gateway(&gw_event(
      "READY",
      json!({ "user": { "id": "42" }, "guilds": guilds }),
      None,
   ));

   let name = |id: &str| harness.plugin().lookup_channel_name(id);
   assert_eq!(name("0-voice-0"), Some("Room"));
   assert_eq!(name("0-stage"), Some("Stage"));
   assert_eq!(name("199-voice-11"), Some("Room"));
   assert_eq!(name("199-text-0"), None);
}
