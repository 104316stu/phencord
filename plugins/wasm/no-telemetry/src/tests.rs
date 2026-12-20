//! Unit tests for the `noTrack` (`no-telemetry`) ABI v2 WASM plugin.

use phencord_sdk::{
   CachedPluginV2,
   Grant,
   GrantV2,
   ImplementedHooks,
   PluginV2,
   SettingKind,
   SettingValue,
   TelemetryPolicy,
   Verdict,
   testing::MockHostV2,
};
use serde_json::{
   Value,
   json,
};

use super::*;

#[test]
fn manifest_declares_expected_id_settings_grants_and_hooks() {
   let m = NoTrackPlugin::manifest_v2();
   assert_eq!(m.base.id, "noTrack");
   assert_eq!(m.base.name, "NoTrack");
   assert!(m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::OutgoingMessage]);
   assert_eq!(m.needs_v2, vec![GrantV2::TelemetryPolicy]);
   assert_eq!(m.hooks, ImplementedHooks::OUTGOING_MESSAGE);
   assert_eq!(m.base.settings.len(), 2);

   assert_eq!(m.base.settings[0].key, "disableAnalytics");
   assert_eq!(m.base.settings[0].kind, SettingKind::Bool(true));
   assert!(!m.base.settings[0].requires_restart);

   assert_eq!(m.base.settings[1].key, "enableSentry");
   assert_eq!(m.base.settings[1].kind, SettingKind::Bool(false));
   assert!(m.base.settings[1].requires_restart);
}

#[test]
fn enable_settings_change_and_disable_sync_telemetry_policy() {
   let mut host = MockHostV2::for_plugin::<NoTrackPlugin>();
   let mut plugin = CachedPluginV2::enable(NoTrackPlugin::default(), &mut host).expect("enable");
   assert_eq!(
      host.telemetry_policy,
      Some(TelemetryPolicy {
         block_uploads:       true,
         block_crash_reports: true,
      })
   );

   host.v1.set_bool("disableAnalytics", false);
   plugin.with_reloaded_cx(&mut host, |p, cx| {
      p.on_setting_changed_v2(cx, "disableAnalytics", &SettingValue::Bool(false));
   });
   assert_eq!(
      host.telemetry_policy,
      Some(TelemetryPolicy {
         block_uploads:       false,
         block_crash_reports: true,
      })
   );

   host.v1.set_bool("enableSentry", true);
   plugin.with_reloaded_cx(&mut host, |p, cx| {
      p.on_setting_changed_v2(cx, "enableSentry", &SettingValue::Bool(true));
   });
   assert_eq!(
      host.telemetry_policy,
      Some(TelemetryPolicy {
         block_uploads:       false,
         block_crash_reports: false,
      })
   );

   plugin.disable(&mut host);
   assert_eq!(host.telemetry_policy, None);
}

#[test]
fn enable_fails_without_telemetry_policy_grant() {
   let mut host = MockHostV2::new([Grant::OutgoingMessage], []);
   let res = CachedPluginV2::enable(NoTrackPlugin::default(), &mut host);
   assert!(res.is_err());
   assert_eq!(host.permission_denials_v2, vec!["set_telemetry_policy"]);
}

#[test]
fn outgoing_message_strips_analytics_sentry_keys_and_discord_tracking_params() {
   let mut host = MockHostV2::for_plugin::<NoTrackPlugin>();
   let mut plugin = CachedPluginV2::enable(NoTrackPlugin::default(), &mut host).expect("enable");

   let payload = json!({
       "content": "See https://discord.com/channels/1/2?utm_source=ads&keep=1&UTM_CAMPAIGN=x&client_track_timestamp=99#frag and https://ptb.discord.com/app?discord_analytics=1! Also https://example.com/p?utm_source=keep and https://discord.com@evil.example/?utm_source=skip",
       "analytics_location": "chat",
       "analytics_source": "composer",
       "client_track_timestamp": 12345,
       "science_context": {"a": 1},
       "telemetry": true,
       "sentry_trace": "abc",
       "baggage": "def",
       "keep_field": "ok"
   });
   let verdict = plugin.with_cx(&mut host, |p, cx| {
      p.on_outgoing_message_v2(cx, &payload.to_string())
   });
   let Verdict::Modified(raw) = verdict else {
      panic!("expected Modified verdict");
   };
   let out: Value = serde_json::from_str(&raw).expect("valid json");
   let obj = out.as_object().unwrap();
   for removed in [
      "analytics_location",
      "analytics_source",
      "client_track_timestamp",
      "science_context",
      "telemetry",
      "sentry_trace",
      "baggage",
   ] {
      assert!(!obj.contains_key(removed), "expected {removed} stripped");
   }
   assert_eq!(obj.get("keep_field"), Some(&json!("ok")));
   assert_eq!(
      obj.get("content").and_then(Value::as_str),
      Some(
         "See https://discord.com/channels/1/2?keep=1#frag and https://ptb.discord.com/app! Also https://example.com/p?utm_source=keep and https://discord.com@evil.example/?utm_source=skip"
      )
   );

   // When analytics is allowed and Sentry is enabled, nothing is touched.
   host.v1.set_bool("disableAnalytics", false);
   host.v1.set_bool("enableSentry", true);
   plugin.with_reloaded_cx(&mut host, |p, cx| {
      p.on_setting_changed_v2(cx, "enableSentry", &SettingValue::Bool(true));
   });
   let untouched = plugin.with_cx(&mut host, |p, cx| {
      p.on_outgoing_message_v2(cx, &payload.to_string())
   });
   assert_eq!(untouched, Verdict::Pass);

   // When only Sentry is disabled, only Sentry keys are stripped.
   host.v1.set_bool("enableSentry", false);
   plugin.with_reloaded_cx(&mut host, |p, cx| {
      p.on_setting_changed_v2(cx, "enableSentry", &SettingValue::Bool(false));
   });
   let sentry_only = plugin.with_cx(&mut host, |p, cx| {
      p.on_outgoing_message_v2(cx, &payload.to_string())
   });
   let Verdict::Modified(raw2) = sentry_only else {
      panic!("expected Modified verdict for sentry keys");
   };
   let out2: Value = serde_json::from_str(&raw2).expect("valid json");
   let obj2 = out2.as_object().unwrap();
   assert!(!obj2.contains_key("sentry_trace"));
   assert!(!obj2.contains_key("baggage"));
   assert!(obj2.contains_key("analytics_location"));
   assert!(
      obj2
         .get("content")
         .and_then(Value::as_str)
         .unwrap()
         .contains("utm_source=ads")
   );
}

#[test]
fn scheme_scan_handles_multibyte_utf8_without_panicking() {
   let mut host = MockHostV2::for_plugin::<NoTrackPlugin>();
   let mut plugin = CachedPluginV2::enable(NoTrackPlugin::default(), &mut host).expect("enable");

   for benign in [
      "a://b h😀😀",
      "a://b H😀😀",
      "a://b https😀",
      "a://b http:/😀",
      "a://b https:/😀",
      "a://b h😀 https://example.com/p?utm_source=keep 🚀",
   ] {
      assert_eq!(rewrite_discord_urls_in_text(benign), None, "{benign}");
      let payload = json!({ "content": benign }).to_string();
      let verdict = plugin.with_cx(&mut host, |p, cx| p.on_outgoing_message_v2(cx, &payload));
      assert_eq!(verdict, Verdict::Pass, "{benign}");
   }

   let mixed_case = "Привет 😀 h😀 HTTPS://discord.com/channels/1/2?utm_source=ads&keep=1 🚀 и HtTp://ptb.discord.com/app?discord_analytics=1!";
   let expected =
      "Привет 😀 h😀 HTTPS://discord.com/channels/1/2?keep=1 🚀 и HtTp://ptb.discord.com/app!";
   assert_eq!(
      rewrite_discord_urls_in_text(mixed_case).as_deref(),
      Some(expected)
   );

   let payload = json!({ "content": mixed_case }).to_string();
   let verdict = plugin.with_cx(&mut host, |p, cx| p.on_outgoing_message_v2(cx, &payload));
   let Verdict::Modified(raw) = verdict else {
      panic!("expected Modified verdict for mixed-case HTTPS URL");
   };
   let out: Value = serde_json::from_str(&raw).expect("valid json");
   assert_eq!(out.get("content").and_then(Value::as_str), Some(expected));
}

#[test]
fn outgoing_message_enforces_payload_cap_and_raw_rewrite_edge_cases() {
   let mut host = MockHostV2::for_plugin::<NoTrackPlugin>();
   let mut plugin = CachedPluginV2::enable(NoTrackPlugin::default(), &mut host).expect("enable");

   // Oversized payload is rejected before parsing.
   let pad = "a".repeat(json_rewrite::MAX_PAYLOAD_BYTES);
   let oversized = format!(r#"{{"telemetry":true,"pad":"{pad}"}}"#);
   assert!(oversized.len() > json_rewrite::MAX_PAYLOAD_BYTES);
   assert_eq!(
      plugin.with_cx(&mut host, |p, cx| p.on_outgoing_message_v2(cx, &oversized)),
      Verdict::Pass
   );

   // Single-field removal yields {}.
   let Verdict::Modified(empty) = plugin.with_cx(&mut host, |p, cx| {
      p.on_outgoing_message_v2(cx, r#"{"telemetry":true}"#)
   }) else {
      panic!("expected Modified for single telemetry field");
   };
   assert_eq!(empty, "{}");

   // Duplicate keys, escaped keys, nested keys preserved, non-string content
   // kept.
   let tricky =
      r#"{"\u0074elemetry":1,"telemetry":2,"meta":{"telemetry":3},"content":123,"ok":"y"}"#;
   let Verdict::Modified(raw_tricky) =
      plugin.with_cx(&mut host, |p, cx| p.on_outgoing_message_v2(cx, tricky))
   else {
      panic!("expected Modified for tricky payload");
   };
   let parsed: Value = serde_json::from_str(&raw_tricky).expect("valid json");
   assert_eq!(
      parsed,
      json!({"meta": {"telemetry": 3}, "content": 123, "ok": "y"})
   );

   // Escaped slash Discord URL in content is still sanitized.
   let escaped_url = r#"{"content":"https:\/\/discord.com\/channels\/1\/2?utm_source=ads&k=1"}"#;
   let Verdict::Modified(raw_url) =
      plugin.with_cx(&mut host, |p, cx| p.on_outgoing_message_v2(cx, escaped_url))
   else {
      panic!("expected Modified for escaped URL");
   };
   let parsed_url: Value = serde_json::from_str(&raw_url).expect("valid json");
   assert_eq!(
      parsed_url.get("content").and_then(Value::as_str),
      Some("https://discord.com/channels/1/2?k=1")
   );

   // Malformed, non-object, lone surrogate, and over-nested payloads pass
   // untouched.
   let deep = format!(
      r#"{{"telemetry":true,"x":{}{}}}"#,
      "[".repeat(130),
      "]".repeat(130)
   );
   for bad in [
      "[1,2,3]",
      r#"{"telemetry":true,bad}"#,
      r#"{"telemetry":true,}"#,
      r#"{"telemetry":true,"bad":"\ud800"}"#,
      deep.as_str(),
   ] {
      assert_eq!(
         plugin.with_cx(&mut host, |p, cx| p.on_outgoing_message_v2(cx, bad)),
         Verdict::Pass,
         "expected Pass for {bad}"
      );
   }
}
