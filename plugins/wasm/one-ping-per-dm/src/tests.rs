//! Unit tests for `OnePingPerDM` (`onePingPerDM`).

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   SettingValue,
   SoundDecision,
   SoundPlayEvent,
   Verdict,
   VoiceDecision,
   VoiceEvent,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};
use serde_json::{
   Value,
   json,
};

use super::*;

fn gw_event(name: &str, payload: Value) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_string(),
      current_user_id: Some("999111222333".to_owned()),
   }
}

fn msg_sound(channel_id: &str, message_id: &str) -> VoiceEvent {
   VoiceEvent::SoundPlay(SoundPlayEvent {
      name:        "message1".to_owned(),
      volume:      1.0,
      is_ringtone: false,
      channel_id:  Some(channel_id.to_owned()),
      message_id:  Some(message_id.to_owned()),
   })
}

fn is_muted(decision: VoiceDecision) -> bool {
   matches!(
      decision,
      VoiceDecision::Sound(SoundDecision { mute: true, .. })
   )
}

#[test]
fn manifest_matches_native_spec_and_settings() {
   let manifest = OnePingPerDm::manifest();
   assert_eq!(manifest.id, "onePingPerDM");
   assert_eq!(manifest.name, "OnePingPerDM");
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Notifications", "Customisation"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert_eq!(manifest.needs, vec![
      Grant::IncomingMessage,
      Grant::Sound,
      Grant::Gateway
   ]);
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "channelToAffect",
      "allowMentions",
      "allowEveryone"
   ]);
}

/// Without this right and this policy a sound has no channel, and every sound
/// passes.
#[test]
fn asks_for_the_channel_of_each_message_sound_only_while_on() {
   let manifest = OnePingPerDm::manifest_v2();
   assert!(manifest.needs_v2.contains(&GrantV2::MessageAlertPolicy));

   let mut harness = TestHarnessV2::<OnePingPerDm>::new();
   harness.enable().expect("enable");
   let policy = harness.host().message_alert_policy.clone().expect("policy");
   assert!(policy.enabled);
   assert!(
      policy.channel_to_affect.is_empty(),
      "one channel in the policy would mute that channel altogether"
   );
   harness.disable();
   assert_eq!(harness.host().message_alert_policy, None);
}

#[test]
fn one_ping_per_dm_deduplicates_and_honors_mentions_and_channel_type() {
   let defaults = OnePingSettings::default();
   let mut tracker = OnePingTracker::new();

   assert!(tracker.should_play_ping(
      "dm-1",
      DmChannelKind::UserDm,
      false,
      false,
      Some("m1"),
      defaults,
   ));
   assert!(!tracker.should_play_ping(
      "dm-1",
      DmChannelKind::UserDm,
      false,
      false,
      Some("m2"),
      defaults,
   ));
   assert_eq!(
      tracker.channel_state("dm-1").map(|s| s.suppressed_pings),
      Some(1)
   );
   tracker.mark_channel_read("dm-1");
   assert!(tracker.should_play_ping(
      "dm-1",
      DmChannelKind::UserDm,
      false,
      false,
      Some("m3"),
      defaults,
   ));

   // Guild channels are never suppressed.
   assert!(tracker.should_play_ping(
      "guild-ch",
      DmChannelKind::GuildChannel,
      false,
      false,
      None,
      defaults,
   ));
   assert!(tracker.should_play_ping(
      "guild-ch",
      DmChannelKind::GuildChannel,
      false,
      false,
      None,
      defaults,
   ));

   let group_only = OnePingSettings {
      user_dms:       false,
      group_dms:      true,
      allow_mentions: true,
      allow_everyone: true,
   };

   // User DM unaffected when `channelToAffect == group_dm`.
   assert!(tracker.should_play_ping(
      "dm-user-2",
      DmChannelKind::UserDm,
      false,
      false,
      None,
      group_only,
   ));
   assert!(tracker.should_play_ping(
      "dm-user-2",
      DmChannelKind::UserDm,
      false,
      false,
      None,
      group_only,
   ));

   // Group DM: first pings, second normal suppressed, @mention and @everyone
   // allowed.
   assert!(tracker.should_play_ping(
      "gdm-1",
      DmChannelKind::GroupDm,
      false,
      false,
      None,
      group_only,
   ));
   assert!(!tracker.should_play_ping(
      "gdm-1",
      DmChannelKind::GroupDm,
      false,
      false,
      None,
      group_only,
   ));
   assert!(tracker.should_play_ping(
      "gdm-1",
      DmChannelKind::GroupDm,
      true,
      false,
      None,
      group_only,
   ));
   assert!(tracker.should_play_ping(
      "gdm-1",
      DmChannelKind::GroupDm,
      false,
      true,
      None,
      group_only,
   ));

   // Bounded capacity evicts oldest entry cleanly.
   let mut bounded = OnePingTracker::new();
   for i in 0..(MAX_CACHE_ENTRIES + 32) {
      let cid = format!("dm_{i:05}");
      assert!(bounded.should_play_ping(&cid, DmChannelKind::UserDm, false, false, None, defaults,));
   }
   assert!(bounded.channels.len() <= MAX_CACHE_ENTRIES);
   assert_eq!(bounded.channels.len(), bounded.order.len());
   assert!(bounded.channel_state("dm_00000").is_none());
   assert!(
      bounded
         .channel_state(&format!("dm_{:05}", MAX_CACHE_ENTRIES + 31))
         .is_some()
   );
}

#[test]
fn one_ping_per_dm_mutes_only_repeat_pings_of_unread_dms() {
   const DM: &str = "170000000000000001";
   const GROUP: &str = "170000000000000003";
   const GUILD_CH: &str = "130000000000000002";

   let mut host = MockHostV2::for_plugin::<OnePingPerDm>();
   host.v1.current_user_id = Some("999111222333".to_owned());
   let mut harness = TestHarnessV2::<OnePingPerDm>::with_host(host);

   // Unrelated malformed event ignored before JSON parse.
   harness.enable().expect("enable");
   harness.dispatch_gateway(&GatewayEvent {
      name:            "PRESENCE_UPDATE".to_owned(),
      payload_json:    "{not-json".to_owned(),
      current_user_id: Some("999111222333".to_owned()),
   });

   // Disabled plugin never mutes.
   harness.disable();
   harness.dispatch_gateway(&gw_event(
      "READY",
      json!({ "private_channels": [{ "id": DM, "type": 1 }] }),
   ));
   assert!(!is_muted(harness.dispatch_voice(&msg_sound(DM, "1"))));
   assert!(!is_muted(harness.dispatch_voice(&msg_sound(DM, "2"))));

   harness.enable().expect("enable");
   harness.dispatch_gateway(&gw_event(
      "READY",
      json!({ "private_channels": [{ "id": DM, "type": 1 }] }),
   ));
   harness.dispatch_gateway(&gw_event(
      "READY_SUPPLEMENTAL",
      json!({ "lazy_private_channels": [{ "id": GROUP, "type": 3 }] }),
   ));

   // First unread message pings; repeats are muted; repeated query for same
   // message is stable.
   assert!(!is_muted(harness.dispatch_voice(&msg_sound(DM, "10"))));
   assert!(is_muted(harness.dispatch_voice(&msg_sound(DM, "11"))));
   assert!(is_muted(harness.dispatch_voice(&msg_sound(DM, "11"))));
   assert!(!is_muted(harness.dispatch_voice(&msg_sound(DM, "10"))));
   assert!(!is_muted(harness.dispatch_voice(&msg_sound(GROUP, "20"))));
   assert!(is_muted(harness.dispatch_voice(&msg_sound(GROUP, "21"))));

   // Guild messages are untouched.
   let guild_msg = json!({
       "id": "30",
       "channel_id": GUILD_CH,
       "guild_id": "120000000000000001",
       "author": { "id": "444555666777" }
   })
   .to_string();
   assert_eq!(harness.dispatch_incoming(&guild_msg), Verdict::Pass);
   assert!(!is_muted(
      harness.dispatch_voice(&msg_sound(GUILD_CH, "30"))
   ));
   assert!(!is_muted(
      harness.dispatch_voice(&msg_sound(GUILD_CH, "31"))
   ));

   // MESSAGE_ACK resets unread ping state.
   harness.dispatch_gateway(&gw_event(
      "MESSAGE_ACK",
      json!({ "channel_id": DM, "message_id": "11" }),
   ));
   assert!(!is_muted(harness.dispatch_voice(&msg_sound(DM, "12"))));
   assert!(is_muted(harness.dispatch_voice(&msg_sound(DM, "13"))));

   // DM recognized from message payload itself.
   const NEW_DM: &str = "170000000000000009";
   for id in ["40", "41"] {
      let msg = json!({
          "id": id,
          "channel_id": NEW_DM,
          "channel_type": 1,
          "author": { "id": "444555666777" }
      })
      .to_string();
      assert_eq!(harness.dispatch_incoming(&msg), Verdict::Pass);
   }
   assert!(!is_muted(harness.dispatch_voice(&msg_sound(NEW_DM, "40"))));
   assert!(is_muted(harness.dispatch_voice(&msg_sound(NEW_DM, "41"))));

   // `allowMentions` overrides repeat mute when mentioning current user.
   harness.set_setting("allowMentions", SettingValue::Bool(true));
   let mention = json!({
       "id": "14",
       "channel_id": DM,
       "channel_type": 1,
       "author": { "id": "444555666777" },
       "mentions": [{ "id": "999111222333" }]
   })
   .to_string();
   assert_eq!(harness.dispatch_incoming(&mention), Verdict::Pass);
   assert!(!is_muted(harness.dispatch_voice(&msg_sound(DM, "14"))));
   assert!(is_muted(harness.dispatch_voice(&msg_sound(DM, "15"))));

   // Ringtones and events without channel/message IDs pass untouched.
   assert_eq!(
      harness.dispatch_voice(&VoiceEvent::SoundPlay(SoundPlayEvent {
         name:        "call_ringing".to_owned(),
         volume:      1.0,
         is_ringtone: true,
         channel_id:  Some(DM.to_owned()),
         message_id:  Some("99".to_owned()),
      })),
      VoiceDecision::Pass
   );
   assert_eq!(
      harness.dispatch_voice(&VoiceEvent::SoundPlay(SoundPlayEvent {
         name:        "message1".to_owned(),
         volume:      1.0,
         is_ringtone: false,
         channel_id:  None,
         message_id:  Some("99".to_owned()),
      })),
      VoiceDecision::Pass
   );

   // Disable forgets everything.
   harness.disable();
   assert!(!is_muted(harness.dispatch_voice(&msg_sound(DM, "16"))));
}

#[test]
fn non_message_sounds_pass_untouched_without_consuming_ping_slot() {
   const DM: &str = "170000000000000077";
   let mut harness = TestHarnessV2::<OnePingPerDm>::new();
   harness.enable().expect("enable");
   harness.dispatch_gateway(&gw_event(
      "READY",
      json!({ "private_channels": [{ "id": DM, "type": 1 }] }),
   ));

   // Non-message sounds with channel/message IDs must pass and leave the 1-ping
   // slot intact.
   for name in ["deafen", "call_join", "mute", "ptt_start"] {
      let decision = harness.dispatch_voice(&VoiceEvent::SoundPlay(SoundPlayEvent {
         name:        name.to_owned(),
         volume:      1.0,
         is_ringtone: false,
         channel_id:  Some(DM.to_owned()),
         message_id:  Some("100".to_owned()),
      }));
      assert_eq!(decision, VoiceDecision::Pass, "expected pass for {name}");
   }

   // First real message sound still pings; second message sound (including
   // sound pack) mutes.
   assert!(!is_muted(harness.dispatch_voice(&msg_sound(DM, "101"))));
   assert!(is_muted(harness.dispatch_voice(&VoiceEvent::SoundPlay(
      SoundPlayEvent {
         name:        "winter_message1".to_owned(),
         volume:      1.0,
         is_ringtone: false,
         channel_id:  Some(DM.to_owned()),
         message_id:  Some("102".to_owned()),
      }
   ))));
   assert!(is_muted(harness.dispatch_voice(&VoiceEvent::SoundPlay(
      SoundPlayEvent {
         name:        "discodo".to_owned(),
         volume:      1.0,
         is_ringtone: false,
         channel_id:  Some(DM.to_owned()),
         message_id:  Some("103".to_owned()),
      }
   ))));
}

/// Phencord hands an event to the plugin only when the manifest names it.
/// Without `MESSAGE_ACK` a chat stays silent after it was read.
#[test]
fn manifest_asks_for_every_event_the_plugin_reads() {
   let asked = OnePingPerDm::manifest_v2().gateway_events;
   for name in [
      "READY",
      "READY_SUPPLEMENTAL",
      "CHANNEL_CREATE",
      "CHANNEL_UPDATE",
      "CHANNEL_DELETE",
      "MESSAGE_ACK",
   ] {
      assert!(asked.iter().any(|e| e == name), "{name}");
   }
}
