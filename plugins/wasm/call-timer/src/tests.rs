//! Unit tests for `CallTimer` (`callTimer`).

use phencord_sdk::{
   GatewayEvent,
   Grant,
   SettingValue,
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

fn voice_update(user_id: &str, channel_id: Option<&str>, self_id: Option<&str>) -> GatewayEvent {
   GatewayEvent {
      name:            "VOICE_STATE_UPDATE".to_owned(),
      payload_json:    json!({
          "user_id": user_id,
          "channel_id": channel_id,
      })
      .to_string(),
      current_user_id: self_id.map(str::to_owned),
   }
}

#[test]
fn manifest_exposes_exact_2_settings_and_grants() {
   let manifest = CallTimer::manifest();
   assert_eq!(manifest.id, "callTimer");
   assert_eq!(manifest.name, "CallTimer");
   assert!(!manifest.default_enabled);
   assert_eq!(manifest.tags, vec!["Voice", "Utility"]);
   assert_eq!(manifest.needs, vec![
      Grant::Gateway,
      Grant::Time,
      Grant::UiSurface,
   ]);
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec!["format", "showInHoverCard"]);
}

#[test]
fn formats_stopwatch_and_human_durations() {
   assert_eq!(
      format_call_duration(0, CallTimerFormat::Stopwatch),
      "00:00:00"
   );
   assert_eq!(format_call_duration(0, CallTimerFormat::Human), "0s");

   let one_two_three_ms = (3_600 + 2 * 60 + 3) * 1_000;
   assert_eq!(
      format_call_duration(one_two_three_ms, CallTimerFormat::Stopwatch),
      "01:02:03"
   );
   assert_eq!(
      format_call_duration(one_two_three_ms, CallTimerFormat::Human),
      "1h 2m 3s"
   );

   let multi_day_ms = (30 * 86_400 + 23 * 3_600 + 42) * 1_000;
   assert_eq!(
      format_call_duration(multi_day_ms, CallTimerFormat::Stopwatch),
      "30d 23:00:42"
   );
   assert_eq!(
      format_call_duration(multi_day_ms, CallTimerFormat::Human),
      "30d 23h 0m 42s"
   );
}

fn harness() -> TestHarness<CallTimer> {
   let mut host = MockHost::for_plugin::<CallTimer>();
   host.current_user_id = Some("me".to_owned());
   host.now_ms = 500_000;
   host.unix_ms = 1_700_000_000_000;
   TestHarness::with_host(host)
}

fn text(harness: &TestHarness<CallTimer>) -> Option<&str> {
   let item = harness.host().panel_items.get(PANEL_ITEM_ID)?;
   Some(item.title.as_str())
}

/// What Phencord was told last about others.
fn people(harness: &TestHarness<CallTimer>) -> Value {
   serde_json::from_str(&harness.host().panel_items[PEOPLE_ITEM_ID].title).unwrap()
}

#[test]
fn shows_the_time_of_the_call() {
   let mut harness = harness();
   harness.enable().expect("enable");
   assert_eq!(text(&harness), None);
   harness.dispatch_gateway(&voice_update("me", Some("vc-1"), None));
   assert_eq!(harness.plugin().active_channel_id(), Some("vc-1"));
   assert_eq!(text(&harness), Some("00:00:00"));
   harness.tick(500_000 + (3_600 + 2 * 60 + 3) * 1_000);
   assert_eq!(text(&harness), Some("01:02:03"));
   harness.set_setting("format", SettingValue::String("human".to_owned()));
   harness.tick(500_000 + (3_600 + 2 * 60 + 4) * 1_000);
   assert_eq!(text(&harness), Some("1h 2m 4s"));
   harness.dispatch_gateway(&voice_update("me", None, None));
   assert_eq!(text(&harness), None);
   assert!(harness.host().toasts.is_empty());
}

#[test]
fn counts_from_when_discord_says_the_call_was_joined() {
   let mut harness = harness();
   harness.enable().expect("enable");
   let mut joined = |user: &str, at: Value| {
      harness.dispatch_gateway(&GatewayEvent {
         name:            "VOICE_STATE_UPDATE".to_owned(),
         payload_json:    json!({ "user_id": user, "channel_id": "vc-1", "connected_at": at })
            .to_string(),
         current_user_id: None,
      });
      (
         text(&harness).map(str::to_owned),
         people(&harness)["people"].clone(),
      )
   };
   let (time, told) = joined("me", json!(1_699_999_935));
   assert_eq!(time.as_deref(), Some("00:01:05"));
   assert_eq!(told, json!([["me", 1_699_999_935_000_u64]]));
   let at = json!(1_699_999_940_000_u64);
   assert_eq!(
      joined("in-ms", at).1,
      json!([["in-ms", 1_699_999_940_000_u64]])
   );
   let at = json!("1699999995");
   assert_eq!(
      joined("text", at).1,
      json!([["text", 1_699_999_995_000_u64]])
   );
   for (user, at) in [("null", json!(null)), ("odd", json!([1]))] {
      assert_eq!(
         joined(user, at).1,
         json!([[user, 1_700_000_000_000_u64]]),
         "now"
      );
   }
}

#[test]
fn tells_who_joined_when_and_who_left() {
   let mut harness = harness();
   harness.enable().expect("enable");
   assert_eq!(
      people(&harness),
      json!({ "human": false, "reset": true, "people": [] })
   );
   harness.dispatch_gateway(&GatewayEvent {
      name:            "READY_SUPPLEMENTAL".to_owned(),
      payload_json:    json!({ "guilds": [
         { "id": "1", "voice_states": [
            { "user_id": "7", "channel_id": "11", "connected_at": 1_699_999_000 },
            { "user_id": "8", "channel_id": "11" },
         ] },
         { "id": "2", "voice_states": null },
      ] })
      .to_string(),
      current_user_id: None,
   });
   let since = 1_699_999_000_000_u64;
   assert_eq!(
      people(&harness),
      json!({ "human": false, "reset": false, "people": [["7", since], ["8", null]] })
   );
   // Muting tells nothing new, and does not start the time of the other one.
   harness.host_mut().panel_items.clear();
   harness.dispatch_gateway(&voice_update("7", Some("11"), None));
   harness.dispatch_gateway(&voice_update("8", Some("11"), None));
   assert!(harness.host().panel_items.is_empty());
   // Another channel starts anew.
   harness.dispatch_gateway(&voice_update("8", Some("12"), None));
   assert_eq!(
      people(&harness)["people"],
      json!([["8", 1_700_000_000_000_u64]])
   );
   harness.dispatch_gateway(&voice_update("8", None, None));
   assert_eq!(people(&harness)["people"], json!([["8", null]]));

   harness.dispatch_gateway(&GatewayEvent {
      name:            "VOICE_STATE_UPDATE_BATCH".to_owned(),
      payload_json:    json!({ "voice_states": [
         { "user_id": "9", "channel_id": "12" },
         { "user_id": "9", "channel_id": null },
      ] })
      .to_string(),
      current_user_id: None,
   });
   assert_eq!(people(&harness)["people"], json!([["9", null]]));

   harness.set_setting("format", SettingValue::String("human".to_owned()));
   assert_eq!(
      people(&harness),
      json!({ "human": true, "reset": true, "people": [["7", since]] })
   );
   harness.disable();
   assert!(harness.host().panel_items.is_empty());
}

#[test]
fn says_nothing_of_others_without_the_setting() {
   let mut harness = harness();
   harness.host_mut().set_bool("showInHoverCard", false);
   harness.enable().expect("enable");
   harness.dispatch_gateway(&voice_update("7", Some("11"), None));
   assert!(harness.host().panel_items.is_empty());
   harness.set_setting("showInHoverCard", SettingValue::Bool(true));
   assert_eq!(
      people(&harness)["people"],
      json!([["7", 1_700_000_000_000_u64]])
   );
   harness.set_setting("showInHoverCard", SettingValue::Bool(false));
   assert!(harness.host().panel_items.is_empty());
}

#[test]
fn many_people_fit() {
   let mut harness = harness();
   harness.enable().expect("enable");
   let states: Vec<Value> = (0..MAX_PEOPLE as u64 + 5)
      .map(|i| {
         json!({
            "user_id": (1_400_000_000_000_000_000 + i).to_string(),
            "channel_id": "9",
            "connected_at": 1_699_999_000,
         })
      })
      .collect();
   harness.dispatch_gateway(&GatewayEvent {
      name:            "GUILD_CREATE".to_owned(),
      payload_json:    json!({ "id": "1", "voice_states": states }).to_string(),
      current_user_id: None,
   });
   let told = &harness.host().panel_items[PEOPLE_ITEM_ID].title;
   assert!(told.len() < 2_048);
   assert_eq!(harness.plugin().people.known.len(), MAX_PEOPLE);
}

#[test]
fn honors_track_self() {
   let mut harness = harness();
   harness.host_mut().set_bool("trackSelf", false);
   harness.enable().expect("enable");
   harness.dispatch_gateway(&voice_update("me", Some("vc-1"), None));
   assert_eq!(harness.plugin().active_channel_id(), None);
   assert_eq!(text(&harness), None);
}
