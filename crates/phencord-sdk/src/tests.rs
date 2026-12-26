//! Unit tests for SDK types, settings validation, helpers, MockHost grants, and
//! TestHarness.

#![forbid(unsafe_code)]

use serde_json::json;

use crate::{
   context::Cx,
   helpers::{
      BoundedCache,
      filter_url_query_params,
      json_id_str,
      normalize_whitespace,
      note_on_name,
   },
   plugin::{
      Plugin,
      PluginError,
   },
   settings::{
      NoSettings,
      Settings,
      clamp_number,
      read_bool,
      read_number,
      read_select,
      read_string,
      validate_select,
   },
   testing::{
      MockHost,
      TestHarness,
   },
   types::{
      ABI_VERSION,
      ALL_PLUGIN_TAGS,
      GatewayEvent,
      Grant,
      HostError,
      LogLevel,
      NarratorUtterance,
      NumberRange,
      PluginManifest,
      SelectChoice,
      SelectSpec,
      SettingDef,
      SettingKind,
      SettingValue,
      SoundPlayEvent,
      ThemeToken,
      UiActionEvent,
      UiBadge,
      UiMenuItem,
      UiPanelItem,
      UiSurfaceKind,
      Verdict,
      VoiceDecision,
      VoiceEvent,
   },
};

#[test]
fn grant_names_round_trip_and_tags_match_taxonomy() {
   assert_eq!(ALL_PLUGIN_TAGS.len(), 21);
   assert!(ALL_PLUGIN_TAGS.contains(&"Voice"));
   assert!(ALL_PLUGIN_TAGS.contains(&"Reactions"));
   for &grant in Grant::ALL {
      let kebab = grant.as_str();
      assert_eq!(Grant::parse_name(kebab), Some(grant));
      let json = serde_json::to_string(&grant).expect("serialize grant");
      assert_eq!(json, format!("\"{kebab}\""));
      let decoded: Grant = serde_json::from_str(&json).expect("deserialize grant");
      assert_eq!(decoded, grant);
   }
   assert_eq!(
      Grant::parse_name("VoiceCallIdle"),
      Some(Grant::VoiceCallIdle)
   );
   assert_eq!(Grant::parse_name("unknownGrant"), None);
}

#[test]
fn manifest_json_round_trip() {
   let manifest = PluginManifest {
      abi_version:      ABI_VERSION,
      id:               "demoPlugin".to_owned(),
      name:             "Demo".to_owned(),
      version:          "0.1.0".to_owned(),
      description:      "Test".to_owned(),
      authors:          vec!["Alice".to_owned()],
      tags:             vec!["Voice".to_owned()],
      default_enabled:  false,
      requires_restart: false,
      dependencies:     vec!["_api/foo".to_owned()],
      needs:            vec![Grant::VoiceCallIdle, Grant::Time],
      settings:         vec![SettingDef {
         key:              "scale".to_owned(),
         label:            "Scale".to_owned(),
         description:      "Volume scale".to_owned(),
         kind:             SettingKind::Number(NumberRange {
            default_val: 1.0,
            min:         1.0,
            max:         5.0,
            step:        0.5,
            unit:        "x".to_owned(),
         }),
         requires_restart: false,
      }],
   };
   let encoded = serde_json::to_string(&manifest).expect("encode manifest");
   let decoded: PluginManifest = serde_json::from_str(&encoded).expect("decode manifest");
   assert_eq!(decoded, manifest);
}

#[test]
fn settings_helpers_clamp_and_fallback() {
   assert_eq!(clamp_number(9.0, 2.0, 1.0, 5.0), 5.0);
   assert_eq!(clamp_number(-1.0, 2.0, 1.0, 5.0), 1.0);
   assert_eq!(clamp_number(f64::NAN, 2.0, 1.0, 5.0), 2.0);
   assert_eq!(clamp_number(f64::INFINITY, 10.0, 1.0, 5.0), 5.0);
   assert_eq!(
      validate_select("human", "stopwatch", &["stopwatch", "human"]),
      "human"
   );
   assert_eq!(
      validate_select("bogus", "stopwatch", &["stopwatch", "human"]),
      "stopwatch"
   );

   let mut host = MockHost::empty();
   host.set_bool("flag", true);
   host.set_string("name", "phencord");
   host.set_string("mode", "invalid");
   host.set_number("gain", 99.0);

   assert!(read_bool(&host, "flag", false));
   assert!(!read_bool(&host, "missing", false));
   assert_eq!(read_string(&host, "name", "x"), "phencord");
   assert_eq!(read_string(&host, "missing", "fallback"), "fallback");
   assert_eq!(read_number(&host, "gain", 1.0, 1.0, 5.0), 5.0);
   assert_eq!(
      read_select(&host, "mode", "stopwatch", &["stopwatch", "human"]),
      "stopwatch"
   );
   assert!(NoSettings::schema().is_empty());
}

#[test]
fn pure_helpers_behave_as_expected() {
   assert_eq!(
      json_id_str(Some(&json!(" 12345 "))),
      Some("12345".to_owned())
   );
   assert_eq!(
      json_id_str(Some(&json!(67890u64))),
      Some("67890".to_owned())
   );
   assert_eq!(json_id_str(Some(&json!("   "))), None);
   assert_eq!(json_id_str(Some(&json!(true))), None);
   assert_eq!(json_id_str(None), None);

   let stripped = filter_url_query_params(
      "https://cdn.example.com/p.png?width=640&format=webp&height=360#top",
      |k| k == "width" || k == "height",
   );
   assert_eq!(
      stripped.as_deref(),
      Some("https://cdn.example.com/p.png?format=webp#top")
   );
   assert_eq!(
      filter_url_query_params("https://cdn.example.com/p.png?width=640", |k| k == "width")
         .as_deref(),
      Some("https://cdn.example.com/p.png")
   );
   assert_eq!(
      filter_url_query_params("https://cdn.example.com/p.png?keep=1", |k| k == "drop"),
      None
   );

   assert_eq!(normalize_whitespace("  hello\t\n world  "), "hello world");

   // Twenty letters fill the first line of a tooltip, and wider ones sooner.
   let full = "N".repeat(20);
   assert_eq!(
      note_on_name(&full, "3 members"),
      format!("{full} (3 members)")
   );
   assert_eq!(
      note_on_name(&format!("{full}N"), "3 members"),
      format!("(3 members) {full}N")
   );
   assert_eq!(
      note_on_name("Клуб любителей", "note"),
      "(note) Клуб любителей"
   );

   let mut cache = BoundedCache::new(2);
   cache.insert("a".to_owned(), 1);
   cache.insert("b".to_owned(), 2);
   assert_eq!(cache.len(), 2);
   assert_eq!(cache.insert("a".to_owned(), 10), Some(1));
   cache.insert("c".to_owned(), 3);
   assert!(!cache.contains_key("a"));
   assert_eq!(cache.get("b"), Some(&2));
   assert_eq!(cache.get("c"), Some(&3));
   assert_eq!(cache.remove("b"), Some(2));
   assert_eq!(cache.len(), 1);
   cache.clear();
   assert!(cache.is_empty());
}

#[test]
fn mock_host_enforces_every_grant() {
   let mut host = MockHost::empty();
   let mut cx: Cx<'_, NoSettings> = Cx::new(&mut host);

   assert_eq!(cx.time().now_ms(), Err(HostError::PermissionDenied));
   assert_eq!(cx.time().unix_ms(), Err(HostError::PermissionDenied));
   assert_eq!(cx.store().get("k"), Err(HostError::PermissionDenied));
   assert_eq!(cx.store().set("k", "v"), Err(HostError::PermissionDenied));
   assert_eq!(cx.store().remove("k"), Err(HostError::PermissionDenied));
   assert_eq!(cx.store().clear(), Err(HostError::PermissionDenied));
   assert_eq!(
      cx.gateway().current_user_id(),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.gateway().is_own_account("1"),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.gateway().is_foreign_user("1"),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.messages().active_channel_id(),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.messages().active_guild_id(),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.messages().emit_local_notice("1", "hi"),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.voice().set_call_idle_policy(true, true),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.voice().set_notification_volume_scale(Some(0.5)),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.voice().set_volume_boost(Some(2.0)),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.voice().os_double_click_ms(),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.voice().request_streamer_mode(true),
      Err(HostError::PermissionDenied)
   );
   let utt = NarratorUtterance {
      text:   "hi".to_owned(),
      voice:  None,
      volume: 1.0,
      rate:   1.0,
   };
   assert_eq!(
      cx.voice().narrator_speak(&utt),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(cx.voice().narrator_stop(), Err(HostError::PermissionDenied));
   assert_eq!(
      cx.ui().show_toast("t", "b"),
      Err(HostError::PermissionDenied)
   );
   let badge = UiBadge {
      id:        "b1".to_owned(),
      target_id: "u1".to_owned(),
      surface:   UiSurfaceKind::MemberList,
      text:      "VC".to_owned(),
      tooltip:   None,
      color_hex: None,
   };
   assert_eq!(
      cx.ui().upsert_badge(&badge),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(cx.ui().remove_badge("b1"), Err(HostError::PermissionDenied));
   let panel = UiPanelItem {
      id:        "p1".to_owned(),
      title:     "Call".to_owned(),
      subtitle:  None,
      action_id: None,
   };
   assert_eq!(
      cx.ui().upsert_panel_item(&panel),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.ui().remove_panel_item("p1"),
      Err(HostError::PermissionDenied)
   );
   let menu = UiMenuItem {
      id:        "m1".to_owned(),
      menu_kind: "user".to_owned(),
      label:     "Enlarge".to_owned(),
      action_id: "open".to_owned(),
   };
   assert_eq!(
      cx.ui().register_menu_item(&menu),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.ui().unregister_menu_item("m1"),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(cx.ui().set_css("body{}"), Err(HostError::PermissionDenied));
   assert_eq!(cx.ui().clear_css(), Err(HostError::PermissionDenied));
   let tokens = [ThemeToken {
      name:     "TEXT_NORMAL".to_owned(),
      rgba_hex: "#ffffffff".to_owned(),
   }];
   assert_eq!(
      cx.ui().set_semantic_tokens(&tokens),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      cx.ui().clear_semantic_tokens(),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(cx.ui().request_refresh(), Err(HostError::PermissionDenied));
   cx.log().info("always allowed");
   assert_eq!(host.permission_denials.len(), 31);
   assert_eq!(host.logs, vec![(
      LogLevel::Info,
      "always allowed".to_owned()
   )]);
}

#[derive(Clone, Debug, PartialEq)]
struct DemoSettings {
   format: String,
   gain:   f64,
}

impl Settings for DemoSettings {
   fn schema() -> Vec<SettingDef> {
      vec![SettingDef {
         key:              "format".to_owned(),
         label:            "Format".to_owned(),
         description:      "Timer format".to_owned(),
         kind:             SettingKind::Select(SelectSpec {
            default_val: "stopwatch".to_owned(),
            options:     vec![
               SelectChoice {
                  label: "Stopwatch".to_owned(),
                  value: "stopwatch".to_owned(),
               },
               SelectChoice {
                  label: "Human".to_owned(),
                  value: "human".to_owned(),
               },
            ],
         }),
         requires_restart: false,
      }]
   }

   fn load(reader: &dyn crate::settings::SettingReader) -> Self {
      Self {
         format: read_select(reader, "format", "stopwatch", &["stopwatch", "human"]),
         gain:   read_number(reader, "gain", 1.0, 1.0, 5.0),
      }
   }
}

#[derive(Default)]
struct DemoPlugin {
   seen_events: usize,
   last_tick:   u64,
   last_action: Option<String>,
}

impl Plugin for DemoPlugin {
   type Settings = DemoSettings;

   fn manifest() -> PluginManifest {
      PluginManifest {
         abi_version:      ABI_VERSION,
         id:               "demo".to_owned(),
         name:             "Demo".to_owned(),
         version:          "0.1.0".to_owned(),
         description:      "Demo".to_owned(),
         authors:          vec!["Phencord".to_owned()],
         tags:             vec!["Voice".to_owned()],
         default_enabled:  false,
         requires_restart: false,
         dependencies:     Vec::new(),
         needs:            vec![Grant::VoiceVolume, Grant::Time, Grant::DynamicTheme],
         settings:         DemoSettings::schema(),
      }
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      let gain = cx.settings().gain;
      let format = cx.settings().format.clone();
      cx.voice().set_volume_boost(Some(gain))?;
      cx.ui().set_css(&format!("/* {format} */"))?;
      Ok(())
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      let _ = cx.voice().set_volume_boost(None);
      let _ = cx.ui().clear_css();
   }

   fn on_setting_changed(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      key: &str,
      _value: &SettingValue,
   ) {
      if key == "gain" {
         let gain = cx.settings().gain;
         let _ = cx.voice().set_volume_boost(Some(gain));
      }
   }

   fn on_gateway_event(&mut self, _cx: &mut Cx<'_, Self::Settings>, _event: &GatewayEvent) {
      self.seen_events += 1;
   }

   fn on_outgoing_message(
      &mut self,
      _cx: &mut Cx<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      Verdict::Modified(payload_json.to_uppercase())
   }

   fn on_voice_event(
      &mut self,
      _cx: &mut Cx<'_, Self::Settings>,
      event: &VoiceEvent,
   ) -> VoiceDecision {
      match event {
         VoiceEvent::SoundPlay(ev) if ev.is_ringtone => VoiceDecision::AllowJoin(true),
         VoiceEvent::VoiceVolume(v) => VoiceDecision::Volume(v * 2.0),
         _ => VoiceDecision::Pass,
      }
   }

   fn on_ui_action(&mut self, _cx: &mut Cx<'_, Self::Settings>, action: &UiActionEvent) {
      self.last_action = Some(action.action_id.clone());
   }

   fn on_tick(&mut self, _cx: &mut Cx<'_, Self::Settings>, now_ms: u64) {
      self.last_tick = now_ms;
   }
}

#[test]
fn test_harness_drives_full_plugin_lifecycle() {
   let mut harness = TestHarness::<DemoPlugin>::new();
   harness.host_mut().set_number("gain", 7.0);
   harness.enable().expect("enable demo");
   assert!(harness.is_enabled());
   assert_eq!(harness.host().volume_boost, Some(5.0));
   assert_eq!(harness.host().css.as_deref(), Some("/* stopwatch */"));

   harness.set_setting("gain", SettingValue::Number(2.5));
   assert_eq!(harness.host().volume_boost, Some(2.5));

   harness.dispatch_gateway(&GatewayEvent {
      name:            "READY".to_owned(),
      payload_json:    "{}".to_owned(),
      current_user_id: Some("42".to_owned()),
   });
   assert_eq!(harness.plugin().seen_events, 1);
   assert_eq!(
      harness.dispatch_outgoing("hi"),
      Verdict::Modified("HI".to_owned())
   );
   assert_eq!(
      harness.dispatch_voice(&VoiceEvent::VoiceVolume(150.0)),
      VoiceDecision::Volume(300.0)
   );
   let _ = harness.dispatch_voice(&VoiceEvent::SoundPlay(SoundPlayEvent {
      name:        "call_ringing".to_owned(),
      volume:      1.0,
      is_ringtone: true,
      channel_id:  None,
      message_id:  None,
   }));
   harness.dispatch_ui_action(&UiActionEvent {
      action_id:    "toggle".to_owned(),
      target_id:    None,
      payload_json: None,
   });
   assert_eq!(harness.plugin().last_action.as_deref(), Some("toggle"));
   harness.tick(1_250);
   assert_eq!(harness.plugin().last_tick, 1_250);
   assert_eq!(harness.host().now_ms, 1_250);

   harness.disable();
   assert!(!harness.is_enabled());
   assert_eq!(harness.host().volume_boost, None);
   assert_eq!(harness.host().css, None);
}

#[test]
fn cached_plugin_loads_settings_only_on_enable_and_setting_changed() {
   use std::sync::atomic::{
      AtomicUsize,
      Ordering,
   };

   use crate::plugin::CachedPlugin;

   static LOAD_COUNT: AtomicUsize = AtomicUsize::new(0);

   // Intentionally NOT Clone to verify CachedPlugin works for non-Clone
   // settings types.
   struct CountingSettings {
      gain: f64,
   }

   impl Settings for CountingSettings {
      fn schema() -> Vec<SettingDef> {
         Vec::new()
      }

      fn load(reader: &dyn crate::settings::SettingReader) -> Self {
         LOAD_COUNT.fetch_add(1, Ordering::Relaxed);
         Self {
            gain: read_number(reader, "gain", 1.0, 1.0, 5.0),
         }
      }
   }

   struct CountingPlugin;

   impl Plugin for CountingPlugin {
      type Settings = CountingSettings;

      fn manifest() -> PluginManifest {
         DemoPlugin::manifest()
      }

      fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
         let gain = cx.settings().gain;
         let _ = cx.voice().set_volume_boost(Some(gain));
         Ok(())
      }

      fn on_setting_changed(
         &mut self,
         cx: &mut Cx<'_, Self::Settings>,
         key: &str,
         _value: &SettingValue,
      ) {
         if key == "gain" {
            let gain = cx.settings().gain;
            let _ = cx.voice().set_volume_boost(Some(gain));
         }
      }

      fn on_voice_event(
         &mut self,
         cx: &mut Cx<'_, Self::Settings>,
         event: &VoiceEvent,
      ) -> VoiceDecision {
         match event {
            VoiceEvent::VoiceVolume(v) => VoiceDecision::Volume(v * cx.settings().gain as f32),
            _ => VoiceDecision::Pass,
         }
      }
   }

   LOAD_COUNT.store(0, Ordering::Relaxed);
   let mut host = MockHost::for_plugin::<CountingPlugin>();
   host.set_number("gain", 2.0);

   let mut cached = CachedPlugin::enable(CountingPlugin, &mut host).expect("enable");
   assert_eq!(LOAD_COUNT.load(Ordering::Relaxed), 1);
   assert_eq!(host.volume_boost, Some(2.0));

   // Hot events reuse cached settings without calling Settings::load.
   let mut out = VoiceDecision::Pass;
   cached.with_cx(&mut host, |p, cx| {
      out = p.on_voice_event(cx, &VoiceEvent::VoiceVolume(100.0));
   });
   assert_eq!(out, VoiceDecision::Volume(200.0));
   assert_eq!(LOAD_COUNT.load(Ordering::Relaxed), 1);

   // Unnotified backend mutation is not re-read until setting_changed.
   host.set_number("gain", 4.0);
   cached.with_cx(&mut host, |p, cx| {
      out = p.on_voice_event(cx, &VoiceEvent::VoiceVolume(100.0));
   });
   assert_eq!(out, VoiceDecision::Volume(200.0));
   assert_eq!(LOAD_COUNT.load(Ordering::Relaxed), 1);

   // Setting change reloads once and caches the new value.
   cached.with_reloaded_cx(&mut host, |p, cx| {
      p.on_setting_changed(cx, "gain", &SettingValue::Number(4.0));
   });
   assert_eq!(LOAD_COUNT.load(Ordering::Relaxed), 2);
   assert_eq!(host.volume_boost, Some(4.0));

   cached.with_cx(&mut host, |p, cx| {
      out = p.on_voice_event(cx, &VoiceEvent::VoiceVolume(100.0));
   });
   assert_eq!(out, VoiceDecision::Volume(400.0));
   assert_eq!(LOAD_COUNT.load(Ordering::Relaxed), 2);

   // Disable reuses cached settings without reloading.
   cached.disable(&mut host);
   assert_eq!(LOAD_COUNT.load(Ordering::Relaxed), 2);
}
