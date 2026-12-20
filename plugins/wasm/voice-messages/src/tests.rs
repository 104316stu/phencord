//! Unit tests for `voiceMessages`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   SettingValue,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use crate::{
   POLICY_VOICE_MESSAGES,
   VoiceMessagesPlugin,
};

#[test]
fn manifest_has_no_dead_settings_and_requires_only_client_policy() {
   let m = VoiceMessagesPlugin::manifest_v2();
   assert_eq!(m.base.id, "voiceMessages");
   assert_eq!(m.base.name, "VoiceMessages");
   assert_eq!(
      m.base.description,
      "Allows you to send voice messages like on mobile. To do so, right click the upload button and click Send Voice Message"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Voice"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
   assert_eq!(POLICY_VOICE_MESSAGES, 1 << 3);
   assert!(m.base.settings.is_empty());
}

#[test]
fn enable_sets_policy_and_disable_clears() {
   let mut h = TestHarnessV2::<VoiceMessagesPlugin>::new();
   h.enable().unwrap();
   assert!(h.plugin().is_active());
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_VOICE_MESSAGES, None, None))
   );
   assert_eq!(h.host().v1.css, None);

   h.set_setting("noiseSuppression", SettingValue::Bool(false));
   h.set_setting("echoCancellation", SettingValue::Bool(false));
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_VOICE_MESSAGES, None, None))
   );
   assert_eq!(h.host().v1.css, None);

   h.disable();
   assert!(!h.plugin().is_active());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
   assert_eq!(h.host().v1.css, None);
}

#[test]
fn enable_fails_without_client_policy_grant() {
   let host = MockHostV2::new([], []);
   let mut h = TestHarnessV2::<VoiceMessagesPlugin>::with_host(host);
   assert!(h.enable().is_err());
   assert!(!h.plugin().is_active());
   assert_eq!(h.host().wave3_client_policy, None);
   assert_eq!(h.host().v1.css, None);
}
