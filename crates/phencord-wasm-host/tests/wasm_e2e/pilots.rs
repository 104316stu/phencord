//! End-to-end tests running all 141 compiled `.wasm` plugins inside Wasmtime
//! Pulley64, both `@0.1.0` and `@0.3.0`.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   fs,
   sync::Arc,
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      NumberRange,
      SettingKind,
      SettingValue,
      SoundDecision,
      SoundPlayEvent,
      Verdict,
      VoiceDecision,
      VoiceEvent,
      VoiceJoinCheck,
   },
   types_v2_ui::{
      MenuKind,
      MenuTarget,
      UiNodeSnapshot,
   },
};
use phencord_wasm_host::{
   MockHostBackend,
   WasmPluginHost,
};
use serde_json::{
   Value,
   json,
};
use wasmparser::{
   Parser,
   Payload,
};

use crate::helpers::{
   EXPECTED_PILOT_IDS,
   EXPECTED_V1_PLUGIN_IDS,
   fixtures,
   host_with_pilot,
};

fn gw(name: &str, payload: Value, user_id: Option<&str>) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: user_id.map(str::to_owned),
   }
}

fn component_has_v2_imports(bytes: &[u8]) -> bool {
   for payload in Parser::new(0).parse_all(bytes) {
      let Ok(payload) = payload else {
         return true;
      };
      if let Payload::ComponentImportSection(reader) = payload {
         for imp in reader {
            let Ok(imp) = imp else {
               return true;
            };
            if imp.name.full_name().contains("@0.2.0")
               || imp.name.full_name().contains("@0.3.0")
               || imp
                  .name
                  .full_implements()
                  .is_some_and(|s| s.contains("@0.2.0") || s.contains("@0.3.0"))
            {
               return true;
            }
         }
      }
   }
   false
}

#[test]
fn zero_wasmtime_discovery_loads_all_141_plugins_and_schemas() {
   let fx = fixtures();
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(backend);
   assert!(!host.has_engine());

   let report = host.scan_dir(&fx.pilots_dir).expect("scan plugins dir");
   assert!(
      report.rejected.is_empty(),
      "rejected: {:?}",
      report.rejected
   );
   assert_eq!(report.discovered.len(), 141);
   let unique: BTreeSet<&str> = report.discovered.iter().map(String::as_str).collect();
   assert_eq!(unique.len(), 141, "duplicate plugin IDs found");
   let expected: BTreeSet<&str> = EXPECTED_PILOT_IDS.iter().copied().collect();
   assert_eq!(unique, expected);
   assert!(!host.has_engine(), "scan_dir must never allocate Wasmtime");
   assert!(host.active_grants().is_empty());

   let v1_set: BTreeSet<&str> = EXPECTED_V1_PLUGIN_IDS.iter().copied().collect();
   assert_eq!(v1_set.len(), EXPECTED_V1_PLUGIN_IDS.len());
   let mut v1_count = 0usize;
   let mut v2_count = 0usize;
   for id in EXPECTED_PILOT_IDS {
      let manifest = host
         .manifest(id)
         .unwrap_or_else(|| panic!("missing manifest for {id}"));
      let bytes = fx.pilot_bytes(id);
      if v1_set.contains(id) {
         assert_eq!(manifest.abi_version, 1, "expected ABI v1 for {id}");
         assert!(
            !component_has_v2_imports(&bytes),
            "v0.1 plugin `{id}` must not import any @0.2.0/@0.3.0 interface"
         );
         v1_count += 1;
      } else {
         assert_eq!(manifest.abi_version, 2, "expected ABI v2 for {id}");
         v2_count += 1;
      }
   }
   assert_eq!((v1_count, v2_count), (v1_set.len(), 141 - v1_set.len()));

   // These raise the restart banner, so they have to work only after one.
   let mut marked = Vec::new();
   for id in EXPECTED_PILOT_IDS {
      let manifest = host.manifest(id).unwrap();
      let settings = manifest.settings.iter().filter(|s| s.requires_restart);
      marked.extend(manifest.requires_restart.then(|| (*id).to_owned()));
      marked.extend(settings.map(|s| format!("{id}.{}", s.key)));
   }
   assert_eq!(marked, ["noTrack.enableSentry"]);

   let bundle_manifest_path = fx.pilots_dir.join("plugins-manifest.json");
   let bundle_json: Value = serde_json::from_str(
      &fs::read_to_string(&bundle_manifest_path).expect("read plugins-manifest.json"),
   )
   .expect("valid plugins-manifest.json");
   let bundle_plugins = bundle_json["plugins"]
      .as_array()
      .expect("plugins array in plugins-manifest.json");
   assert_eq!(bundle_plugins.len(), 141);

   let keys = |id: &str| -> Vec<&str> {
      host
         .manifest(id)
         .unwrap()
         .settings
         .iter()
         .map(|s| s.key.as_str())
         .collect()
   };

   assert!(keys("biggerStreamPreview").is_empty());
   assert!(keys("disableCallIdle").is_empty());
   assert!(keys("streamerModeOnStream").is_empty());
   assert!(keys("vcDoubleClick").is_empty());
   assert_eq!(keys("callTimer"), vec!["format", "showInHoverCard"]);
   assert_eq!(keys("notificationVolume"), vec!["notificationVolume"]);
   assert_eq!(keys("secretRingTone"), vec!["onlySnow"]);
   assert_eq!(keys("userVoiceShow"), vec![
      "showInUserProfileModal",
      "showInMemberList",
      "showInMessages"
   ]);
   assert_eq!(keys("vcNarrator"), vec![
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
   assert_eq!(keys("volumeBooster"), vec!["multiplier"]);

   assert_eq!(
      host.manifest("volumeBooster").unwrap().settings[0].kind,
      SettingKind::Number(NumberRange {
         default_val: 2.0,
         min:         1.0,
         max:         5.0,
         step:        1.0,
         unit:        "x".to_owned(),
      })
   );
   assert_eq!(
      host.manifest("notificationVolume").unwrap().settings[0].kind,
      SettingKind::Number(NumberRange {
         default_val: 100.0,
         min:         0.0,
         max:         100.0,
         step:        1.0,
         unit:        "%".to_owned(),
      })
   );
   assert_eq!(
      host.manifest("secretRingTone").unwrap().settings[0].kind,
      SettingKind::Bool(false)
   );
   assert!(matches!(
       &host.manifest("callTimer").unwrap().settings[0].kind,
       SettingKind::Select(spec)
           if spec.default_val == "stopwatch" && spec.options.len() == 2
   ));
   assert!(
      !host.has_engine(),
      "reading manifests must stay zero-Wasmtime"
   );
}

#[test]
fn all_141_plugins_enable_disable_smoke() {
   let fx = fixtures();
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(backend);
   let report = host.scan_dir(&fx.pilots_dir).expect("scan plugins dir");
   assert!(report.rejected.is_empty());
   assert_eq!(report.discovered.len(), 141);
   for id in EXPECTED_PILOT_IDS {
      host
         .enable_plugin(id)
         .unwrap_or_else(|e| panic!("enable_plugin({id}) failed: {e}"));
      assert!(host.is_active(id), "expected `{id}` active after enable");
      host.disable_plugin(id);
      assert!(
         !host.is_active(id),
         "expected `{id}` inactive after disable"
      );
   }
}

#[test]
fn no_track_wasm_e2e_sets_telemetry_policy_and_strips_payload() {
   let (mut host, backend) = host_with_pilot("noTrack");
   host.enable_plugin("noTrack").expect("enable noTrack");
   assert_eq!(
      backend.snapshot().v2.telemetry_policies.get("noTrack"),
      Some(&phencord_sdk::TelemetryPolicy {
         block_uploads:       true,
         block_crash_reports: true,
      })
   );

   let payload = json!({
      "content": "https://discord.com/app?utm_source=x&ok=1",
      "science_context": {"a": 1},
      "sentry_trace": "trace"
   });
   let Verdict::Modified(cleaned) = host.dispatch_outgoing_message(&payload.to_string()) else {
      panic!("expected noTrack to strip telemetry fields");
   };
   let parsed: Value = serde_json::from_str(&cleaned).expect("valid json");
   assert!(parsed.get("science_context").is_none());
   assert!(parsed.get("sentry_trace").is_none());
   assert_eq!(parsed["content"], "https://discord.com/app?ok=1");

   backend.set_bool("noTrack", "disableAnalytics", false);
   host.dispatch_setting_changed("noTrack", "disableAnalytics", &SettingValue::Bool(false));
   assert_eq!(
      backend.snapshot().v2.telemetry_policies.get("noTrack"),
      Some(&phencord_sdk::TelemetryPolicy {
         block_uploads:       false,
         block_crash_reports: true,
      })
   );

   host.disable_plugin("noTrack");
   assert!(
      !backend
         .snapshot()
         .v2
         .telemetry_policies
         .contains_key("noTrack")
   );
}

#[test]
fn disable_call_idle_e2e() {
   let (mut host, backend) = host_with_pilot("disableCallIdle");
   host.enable_plugin("disableCallIdle").expect("enable");
   assert!(host.has_engine());
   assert_eq!(
      backend.snapshot().call_idle_policies.get("disableCallIdle"),
      Some(&(true, true))
   );

   host.disable_plugin("disableCallIdle");
   assert!(!host.is_active("disableCallIdle"));
   assert_eq!(
      backend.snapshot().call_idle_policies.get("disableCallIdle"),
      None
   );
}

#[test]
fn vc_double_click_e2e() {
   let (mut host, backend) = host_with_pilot("vcDoubleClick");
   backend.set_os_double_click_ms(Some(350));
   backend.set_now_ms(1_000);
   host.enable_plugin("vcDoubleClick").expect("enable");

   let join = |ch: &str| {
      VoiceEvent::VoiceJoin(VoiceJoinCheck {
         channel_id: ch.to_owned(),
         now_ms:     0,
      })
   };

   assert_eq!(
      host.dispatch_voice_event(&join("vc-1")),
      VoiceDecision::AllowJoin(false)
   );
   backend.advance_ms(350);
   assert_eq!(
      host.dispatch_voice_event(&join("vc-1")),
      VoiceDecision::AllowJoin(true)
   );

   // State cleared after joining; next click is blocked again.
   backend.advance_ms(50);
   assert_eq!(
      host.dispatch_voice_event(&join("vc-1")),
      VoiceDecision::AllowJoin(false)
   );

   // Expired window stays blocked.
   backend.advance_ms(351);
   assert_eq!(
      host.dispatch_voice_event(&join("vc-1")),
      VoiceDecision::AllowJoin(false)
   );

   // Switching channels within the window is blocked and rearms on the new
   // channel.
   backend.advance_ms(100);
   assert_eq!(
      host.dispatch_voice_event(&join("vc-2")),
      VoiceDecision::AllowJoin(false)
   );
   backend.advance_ms(100);
   assert_eq!(
      host.dispatch_voice_event(&join("vc-2")),
      VoiceDecision::AllowJoin(true)
   );

   host.disable_plugin("vcDoubleClick");
   assert_eq!(
      host.dispatch_voice_event(&join("vc-2")),
      VoiceDecision::Pass
   );
}

#[test]
fn notification_volume_e2e() {
   let (mut host, backend) = host_with_pilot("notificationVolume");
   backend.set_number("notificationVolume", "notificationVolume", 50.0);
   host.enable_plugin("notificationVolume").expect("enable");

   let initial = backend.snapshot().notification_volume_scales["notificationVolume"];
   assert!((initial - 0.5).abs() < 1.0e-6, "got {initial}");

   backend.set_number("notificationVolume", "notificationVolume", 25.0);
   host.dispatch_setting_changed(
      "notificationVolume",
      "notificationVolume",
      &SettingValue::Number(25.0),
   );
   let updated = backend.snapshot().notification_volume_scales["notificationVolume"];
   assert!((updated - 0.25).abs() < 1.0e-6, "got {updated}");

   host.disable_plugin("notificationVolume");
   assert!(
      !backend
         .snapshot()
         .notification_volume_scales
         .contains_key("notificationVolume")
   );
}

#[test]
fn secret_ring_tone_e2e() {
   let (mut host, backend) = host_with_pilot("secretRingTone");
   host.enable_plugin("secretRingTone").expect("enable");

   let sound = |name: &str, volume: f32| {
      VoiceEvent::SoundPlay(SoundPlayEvent {
         name: name.to_owned(),
         volume,
         is_ringtone: true,
         channel_id: None,
         message_id: None,
      })
   };

   assert_eq!(
      host.dispatch_voice_event(&sound("call_ringing", 0.75)),
      VoiceDecision::Sound(SoundDecision {
         rename_to: Some("call_ringing_beat".to_owned()),
         volume:    0.75,
         mute:      false,
      })
   );
   assert_eq!(
      host.dispatch_voice_event(&sound("call_ringing_halloween", 0.8)),
      VoiceDecision::Pass
   );

   backend.set_bool("secretRingTone", "onlySnow", true);
   host.dispatch_setting_changed("secretRingTone", "onlySnow", &SettingValue::Bool(true));
   assert_eq!(
      host.dispatch_voice_event(&sound("call_ringing_halloween", 0.9)),
      VoiceDecision::Sound(SoundDecision {
         rename_to: Some("call_ringing_snow_halation".to_owned()),
         volume:    0.9,
         mute:      false,
      })
   );

   host.disable_plugin("secretRingTone");
   assert!(!host.is_active("secretRingTone"));
}

#[test]
fn volume_booster_e2e() {
   let (mut host, backend) = host_with_pilot("volumeBooster");
   backend.set_number("volumeBooster", "multiplier", 3.0);
   host.enable_plugin("volumeBooster").expect("enable");

   let snap = backend.snapshot();
   assert_eq!(snap.volume_boosts.get("volumeBooster"), Some(&3.0));
   let css = snap
      .css
      .get("volumeBooster")
      .expect("volumeBooster CSS emitted");
   assert!(css.contains("--phencord-volume-booster-multiplier: 3.00"));
   assert!(css.contains("--phencord-volume-booster-max-percent: 600"));

   assert_eq!(
      host.dispatch_voice_event(&VoiceEvent::VoiceVolume(150.0)),
      VoiceDecision::Volume(350.0)
   );
   assert_eq!(
      host.dispatch_voice_event(&VoiceEvent::VoiceVolume(80.0)),
      VoiceDecision::Pass
   );

   host.disable_plugin("volumeBooster");
   let after = backend.snapshot();
   assert_eq!(after.volume_boosts.get("volumeBooster"), None);
   assert_eq!(after.css.get("volumeBooster"), None);
}

#[test]
fn streamer_mode_on_stream_e2e() {
   let (mut host, backend) = host_with_pilot("streamerModeOnStream");
   backend.set_current_user_id(Some("me"));
   host.enable_plugin("streamerModeOnStream").expect("enable");

   host.dispatch_gateway_event(&gw(
      "STREAM_CREATE",
      json!({ "stream_key": "g1:vc1:other" }),
      Some("me"),
   ));
   assert!(backend.snapshot().streamer_mode_requests.is_empty());

   host.dispatch_gateway_event(&gw(
      "STREAM_CREATE",
      json!({ "stream_key": "g1:vc1:me" }),
      Some("me"),
   ));
   host.dispatch_gateway_event(&gw(
      "STREAM_DELETE",
      json!({ "stream_key": "g1:vc1:me" }),
      Some("me"),
   ));
   assert_eq!(backend.snapshot().streamer_mode_requests, vec![
      ("streamerModeOnStream".to_owned(), true),
      ("streamerModeOnStream".to_owned(), false),
   ]);
}

#[test]
fn vc_narrator_e2e() {
   let (mut host, backend) = host_with_pilot("vcNarrator");
   backend.set_current_user_id(Some("me"));
   backend.set_bool("vcNarrator", "latinOnly", true);
   backend.set_bool("vcNarrator", "sayOwnName", true);
   backend.set_string("vcNarrator", "joinMessage", "{{USER}} joined {{CHANNEL}}");
   backend.set_string("vcNarrator", "moveMessage", "{{USER}} moved to {{CHANNEL}}");
   backend.set_string("vcNarrator", "leaveMessage", "{{USER}} left {{CHANNEL}}");
   host.enable_plugin("vcNarrator").expect("enable");

   let self_vs = json!([{ "user_id": "me", "channel_id": "c1", "session_id": "sess-1" }]);
   host.dispatch_gateway_event(&gw(
        "READY",
        json!({
            "session_id": "sess-1",
            "guilds": [{ "id": "g1", "channels": [{ "id": "c1", "name": "General🔊" }], "voice_states": self_vs }]
        }),
        Some("me"),
    ));
   host.dispatch_gateway_event(&gw(
      "GUILD_CREATE",
      json!({
          "id": "g1",
          "channels": [{ "id": "c1", "name": "General🔊" }, { "id": "c2", "name": "Gaming🎮" }],
          "voice_states": self_vs
      }),
      Some("me"),
   ));

   // Other user joins and leaves our channel, then self moves to Gaming.
   host.dispatch_gateway_event(&gw(
        "VOICE_STATE_UPDATE",
        json!({ "user_id": "u2", "channel_id": "c1", "member": { "user": { "id": "u2", "username": "Alex✨" } } }),
        Some("me"),
    ));
   host.dispatch_gateway_event(&gw(
        "VOICE_STATE_UPDATE",
        json!({ "user_id": "u2", "channel_id": null, "member": { "user": { "id": "u2", "username": "Alex✨" } } }),
        Some("me"),
    ));
   host.dispatch_gateway_event(&gw(
        "VOICE_STATE_UPDATE",
        json!({ "user_id": "me", "channel_id": "c2", "session_id": "sess-1", "member": { "user": { "id": "me", "username": "Host★" } } }),
        Some("me"),
    ));

   let spoken: Vec<String> = backend
      .snapshot()
      .narrator_utterances
      .into_iter()
      .map(|(id, utt)| {
         assert_eq!(id, "vcNarrator");
         utt.text
      })
      .collect();
   assert_eq!(spoken, vec![
      "Alex joined General",
      "Alex left General",
      "Host moved to Gaming"
   ]);

   host.disable_plugin("vcNarrator");
   assert!(
      backend
         .snapshot()
         .narrator_stops
         .contains(&"vcNarrator".to_owned())
   );
}

#[test]
fn user_voice_show_e2e() {
   let (mut host, backend) = host_with_pilot("userVoiceShow");
   host.enable_plugin("userVoiceShow").expect("enable");
   host.dispatch_gateway_event(&gw(
      "GUILD_CREATE",
      json!({ "id": "g1", "channels": [{ "id": "c1", "name": "General" }], "voice_states": [] }),
      Some("me"),
   ));
   host.dispatch_gateway_event(&gw(
      "VOICE_STATE_UPDATE",
      json!({ "guild_id": "g1", "user_id": "42", "channel_id": "c1" }),
      Some("me"),
   ));
   assert!(
      backend
         .snapshot()
         .refreshes
         .contains(&"userVoiceShow".to_owned())
   );

   // Its name stays as it is all over Discord.
   let message = json!({ "id": "7", "author": { "id": "42", "global_name": "Alice" } });
   assert_eq!(
      host.dispatch_incoming_message(&message.to_string()),
      Verdict::Pass
   );

   let member = UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("member".to_owned()),
      id_number:          Some(42),
      automation_id:      None,
      label:              None,
      child_count:        4,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   };
   let ops = host.dispatch_ui("userVoiceShow", &member, &mut 0);
   assert!(format!("{ops:?}").contains("General"), "{ops:?}");
   host.disable_plugin("userVoiceShow");
   assert!(
      host
         .dispatch_ui("userVoiceShow", &member, &mut 0)
         .is_empty()
   );
}

#[test]
fn call_timer_e2e() {
   let (mut host, backend) = host_with_pilot("callTimer");
   backend.set_current_user_id(Some("me"));
   backend.set_now_ms(10_000);
   host.enable_plugin("callTimer").expect("enable");
   assert!(backend.snapshot().css.contains_key("callTimer"));

   host.dispatch_gateway_event(&gw(
      "VOICE_STATE_UPDATE",
      json!({ "user_id": "me", "channel_id": "vc-1" }),
      Some("me"),
   ));
   assert_eq!(
      backend.snapshot().panel_items["callTimer"]["call-timer:active"].title,
      "00:00:00"
   );

   backend.advance_ms(5_000);
   host.dispatch_tick(15_000);
   assert_eq!(
      backend.snapshot().panel_items["callTimer"]["call-timer:active"].title,
      "00:00:05"
   );

   host.dispatch_gateway_event(&gw(
      "VOICE_STATE_UPDATE",
      json!({ "user_id": "me", "channel_id": null }),
      Some("me"),
   ));
   let snap = backend.snapshot();
   assert!(!snap.panel_items.contains_key("callTimer"));
   assert_eq!(snap.toasts, vec![(
      "callTimer".to_owned(),
      "Call Ended".to_owned(),
      "Voice call duration: 00:00:05".to_owned()
   )]);

   host.disable_plugin("callTimer");
   let after = backend.snapshot();
   assert_eq!(after.css.get("callTimer"), None);
   assert!(!after.panel_items.contains_key("callTimer"));
}

#[test]
fn bigger_stream_preview_e2e() {
   const ID: &str = "biggerStreamPreview";
   let (mut host, backend) = host_with_pilot(ID);
   host.enable_plugin(ID).expect("enable");
   let user = |id: &str| {
      MenuTarget {
         kind:       MenuKind::User,
         guild_id:   None,
         channel_id: None,
         message_id: None,
         user_id:    Some(id.to_owned()),
         role_id:    None,
         query_text: None,
         url:        None,
      }
   };
   let voice = |stream: bool| {
      let state = json!({
         "user_id": "5", "channel_id": "9", "guild_id": "1", "self_stream": stream
      });
      gw("VOICE_STATE_UPDATE", state, Some("7"))
   };
   assert!(host.dispatch_build_menu_items(ID, &user("5")).is_empty());
   host.dispatch_gateway_event(&voice(true));
   assert!(host.dispatch_build_menu_items(ID, &user("6")).is_empty());
   let entries = host.dispatch_build_menu_items(ID, &user("5"));
   assert_eq!(entries.len(), 1);
   assert_eq!(entries[0].label, "Enlarge Stream Preview");

   host.dispatch_menu_click(ID, &entries[0].item_id, &user("5"));
   let panels = &backend.snapshot().v2.panel_snapshots[ID];
   let stream: Value = serde_json::from_str(&panels["biggerStreamPreview:open"]).unwrap();
   assert_eq!(
      stream,
      json!({ "userId": "5", "channelId": "9", "guildId": "1" })
   );

   host.dispatch_gateway_event(&voice(false));
   assert!(host.dispatch_build_menu_items(ID, &user("5")).is_empty());
}
