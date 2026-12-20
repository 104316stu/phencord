//! Post-cutover plugin bus isolation tests verifying that retired native
//! plugins leave outgoing/edit/incoming/sound/voice/gateway pipelines inert.

use serde_json::json;

use super::{
   api::HookCaps,
   tests_lifecycle::{
      TestEnvGuard,
      base_config_matching_boot_fakenitro,
   },
   *,
};

#[test]
fn retired_native_plugins_leave_message_sound_voice_and_gateway_pipelines_inert() {
   let _env = TestEnvGuard::acquire();
   let mut cfg = base_config_matching_boot_fakenitro();
   cfg.fake_nitro.enabled = false;
   fakenitro::apply_config(&cfg.fake_nitro);
   for id in [
      "clearURLs",
      "unindent",
      "textReplace",
      "sendTimestamps",
      "messageLogger",
      "secretRingTone",
      "notificationVolume",
      "volumeBooster",
      "disableCallIdle",
      "openInApp",
      "vcDoubleClick",
      "experiments",
      "platformIndicators",
      "userVoiceShow",
      "memberCount",
   ] {
      cfg.plugins.insert(id.to_owned(), true);
   }
   init_at_boot(&cfg);
   apply_config(&cfg);

   assert!(!has_active_cap(HookCaps::SOUND));
   assert!(!has_active_cap(HookCaps::VOICE_VOLUME));
   assert!(!has_active_cap(HookCaps::CALL_IDLE));
   assert!(!has_active_cap(HookCaps::OPEN_URL));
   assert!(!has_active_cap(HookCaps::VOICE_JOIN));
   assert!(!has_active_cap(HookCaps::EXPERIMENTS));
   assert!(!has_active_cap(HookCaps::GATEWAY));

   let outgoing =
      br#"{"channel_id":"555","content":"omw https://example.com?utm_source=ig","flags":0}"#;
   assert!(crate::plugin_bus::dispatch_outgoing_json(outgoing).is_none());
   assert!(
      crate::plugin_bus::dispatch_edit_content("omw https://example.com?utm_medium=social")
         .is_none()
   );
   let incoming = json!({"id":"77","channel_id":"555","author":{"id":"7"},"content":"hi"});
   assert!(crate::plugin_bus::dispatch_incoming_json(incoming.to_string().as_bytes()).is_none());
   assert_eq!(
      crate::plugin_bus::process_sound_play("call_ringing", 1.0, None),
      (None, 1.0)
   );
   assert_eq!(crate::plugin_bus::apply_volume_booster(200.0), 200.0);
   assert!(crate::plugins::voice_audio::should_join_voice_channel_click("999"));
   assert!(!crate::plugins::voice_audio::call_idle_policy().suppress_dm_disconnect);
   assert_eq!(
      crate::plugins::network_urls::rewrite_external_url_if_active(
         "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"
      ),
      None
   );
   assert!(crate::plugins::ui_rendering_a::live_member_counts_snapshot(true).is_empty());
}

#[test]
fn combine_outgoing_outcome_lets_wasm_block_override_earlier_native_edit() {
   use crate::wasm_bridge::OutgoingDispatchOutcome;

   assert_eq!(
      dispatch::combine_outgoing_outcome(true, OutgoingDispatchOutcome::Blocked),
      OutgoingDispatchOutcome::Blocked
   );
   assert_eq!(
      dispatch::combine_outgoing_outcome(false, OutgoingDispatchOutcome::Blocked),
      OutgoingDispatchOutcome::Blocked
   );
   assert_eq!(
      dispatch::combine_outgoing_outcome(true, OutgoingDispatchOutcome::Unchanged),
      OutgoingDispatchOutcome::Modified
   );
   assert_eq!(
      dispatch::combine_outgoing_outcome(false, OutgoingDispatchOutcome::Modified),
      OutgoingDispatchOutcome::Modified
   );
   assert_eq!(
      dispatch::combine_outgoing_outcome(false, OutgoingDispatchOutcome::Unchanged),
      OutgoingDispatchOutcome::Unchanged
   );
}
