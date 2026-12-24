//! Unit tests for `showHiddenChannels`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   ImplementedHooks,
   SettingKind,
   SettingValue,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use crate::{
   POLICY_SHOW_HIDDEN_CHANNELS,
   POLICY_SHOW_HIDDEN_VOICE,
   POLICY_SHOW_HIDDEN_VOICE_IN_USE,
   ShowHiddenChannels,
};

#[test]
fn manifest_matches_catalog_metadata_and_settings() {
   let m = ShowHiddenChannels::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "showHiddenChannels");
   assert_eq!(m.base.name, "ShowHiddenChannels");
   assert_eq!(
      m.base.description,
      "Shows hidden channels. Discord heavily limited this functionality. More info in the plugin settings."
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Servers", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);
   assert_eq!(m.base.settings.len(), 1);

   let filter = &m.base.settings[0];
   assert_eq!(filter.key, "channelFilter");
   assert_eq!(filter.label, "Channel Filter");
   assert_eq!(
      filter.description,
      "Which hidden channels to show. Other hidden channels only show their name and topic if Discord didn't hide them, but in voice channels you can still see who's connected."
   );
   assert!(!filter.requires_restart);
   let SettingKind::Select(spec) = &filter.kind else {
      panic!("expected select setting for channelFilter");
   };
   assert_eq!(spec.default_val, "0");
   assert_eq!(
      spec
         .options
         .iter()
         .map(|o| (o.label.as_str(), o.value.as_str()))
         .collect::<Vec<_>>(),
      vec![
         ("All hidden channels", "0"),
         ("Only voice and stage channels", "1"),
         ("Only voice and stage channels with users connected", "2"),
      ]
   );
}

#[test]
fn filter_changes_are_live_and_disable_clears_the_policy() {
   // The host reads the same bits, see `plugin_bus::wave3_policy`.
   assert_eq!(POLICY_SHOW_HIDDEN_CHANNELS, 1 << 26);
   assert_eq!(POLICY_SHOW_HIDDEN_VOICE, 1 << 27);
   assert_eq!(POLICY_SHOW_HIDDEN_VOICE_IN_USE, 1 << 28);

   let mut h = TestHarnessV2::<ShowHiddenChannels>::new();
   h.set_setting("channelFilter", SettingValue::String("1".to_owned()));
   assert_eq!(h.host().wave3_client_policy, None, "off means no policy");

   let mut h = TestHarnessV2::<ShowHiddenChannels>::new();
   h.enable().expect("enable should succeed");
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_SHOW_HIDDEN_CHANNELS, None, None))
   );

   for (value, bits) in [
      (
         SettingValue::String("1".to_owned()),
         POLICY_SHOW_HIDDEN_VOICE,
      ),
      (
         SettingValue::String("2".to_owned()),
         POLICY_SHOW_HIDDEN_VOICE_IN_USE,
      ),
      (
         SettingValue::String("0".to_owned()),
         POLICY_SHOW_HIDDEN_CHANNELS,
      ),
      (
         SettingValue::String("2".to_owned()),
         POLICY_SHOW_HIDDEN_VOICE_IN_USE,
      ),
      // Unknown and non-string values fall back to every hidden channel.
      (
         SettingValue::String("bogus".to_owned()),
         POLICY_SHOW_HIDDEN_CHANNELS,
      ),
   ] {
      h.set_setting("channelFilter", value.clone());
      assert_eq!(
         h.host().wave3_client_policy,
         Some((bits, None, None)),
         "value={value:?}"
      );
   }

   // Other keys leave the policy alone.
   h.set_setting("channelFilter", SettingValue::String("1".to_owned()));
   h.set_setting("otherKey", SettingValue::String("2".to_owned()));
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_SHOW_HIDDEN_VOICE, None, None))
   );

   h.disable();
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
   h.set_setting("channelFilter", SettingValue::String("0".to_owned()));
   assert_eq!(
      h.host().wave3_client_policy,
      Some((0, None, None)),
      "a disabled plugin ignores its settings"
   );
}

#[test]
fn enable_applies_the_saved_filter() {
   for (saved, bits) in [
      ("0", POLICY_SHOW_HIDDEN_CHANNELS),
      ("1", POLICY_SHOW_HIDDEN_VOICE),
      ("2", POLICY_SHOW_HIDDEN_VOICE_IN_USE),
      ("bogus", POLICY_SHOW_HIDDEN_CHANNELS),
   ] {
      let mut host = MockHostV2::new([], [GrantV2::ClientPolicy]);
      host.v1.set_string("channelFilter", saved);
      let mut h = TestHarnessV2::<ShowHiddenChannels>::with_host(host);
      h.enable().expect("enable with ClientPolicy grant");
      assert_eq!(
         h.host().wave3_client_policy,
         Some((bits, None, None)),
         "saved={saved}"
      );
   }
}

#[test]
fn enable_requires_the_client_policy_grant() {
   let mut h = TestHarnessV2::<ShowHiddenChannels>::with_host(MockHostV2::new([], []));
   assert!(h.enable().is_err());
   assert_eq!(h.host().wave3_client_policy, None);
}
