//! Unit tests for `noServerEmojis`.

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
   NoServerEmojisPlugin,
   POLICY_NO_SERVER_EMOJIS,
   POLICY_NO_SERVER_EMOJIS_CURRENT,
};

#[test]
fn manifest_matches_catalog_metadata_and_settings() {
   let m = NoServerEmojisPlugin::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "noServerEmojis");
   assert_eq!(m.base.name, "NoServerEmojis");
   assert_eq!(
      m.base.description,
      "Do not show server emojis in the autocomplete menu."
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Emotes", "Servers"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);
   assert_eq!(m.base.settings.len(), 1);

   let shown = &m.base.settings[0];
   assert_eq!(shown.key, "shownEmojis");
   assert_eq!(shown.label, "Shown Emojis");
   assert_eq!(
      shown.description,
      "The types of emojis to show in the autocomplete menu."
   );
   assert!(!shown.requires_restart);
   let SettingKind::Select(spec) = &shown.kind else {
      panic!("expected select setting for shownEmojis");
   };
   assert_eq!(spec.default_val, "onlyUnicode");
   assert_eq!(
      spec
         .options
         .iter()
         .map(|o| (o.label.as_str(), o.value.as_str()))
         .collect::<Vec<_>>(),
      vec![
         ("Only unicode emojis", "onlyUnicode"),
         (
            "Unicode emojis and server emojis from current server",
            "currentServer",
         ),
         (
            "Unicode emojis and all server emojis (Discord default)",
            "all",
         ),
      ]
   );
}

#[test]
fn mode_transitions_invalid_fallback_disabled_guard_and_disable() {
   assert_eq!(POLICY_NO_SERVER_EMOJIS, 1 << 23);
   assert_eq!(POLICY_NO_SERVER_EMOJIS_CURRENT, 1 << 24);

   let mut h = TestHarnessV2::<NoServerEmojisPlugin>::new();
   h.set_setting(
      "shownEmojis",
      SettingValue::String("currentServer".to_owned()),
   );
   assert_eq!(h.host().wave3_client_policy, None);
   assert_eq!(h.plugin().current_settings().shown_emojis, "onlyUnicode");

   let mut h = TestHarnessV2::<NoServerEmojisPlugin>::new();
   h.enable().expect("enable should succeed");
   assert!(h.plugin().is_enabled());
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_NO_SERVER_EMOJIS, None, None))
   );

   h.set_setting(
      "shownEmojis",
      SettingValue::String("currentServer".to_owned()),
   );
   assert_eq!(h.plugin().current_settings().shown_emojis, "currentServer");
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_NO_SERVER_EMOJIS_CURRENT, None, None))
   );

   h.set_setting("shownEmojis", SettingValue::String("all".to_owned()));
   assert_eq!(h.plugin().current_settings().shown_emojis, "all");
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));

   // Unknown values fall back to default `onlyUnicode`.
   h.set_setting("shownEmojis", SettingValue::String("bogus".to_owned()));
   assert_eq!(h.plugin().current_settings().shown_emojis, "onlyUnicode");
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_NO_SERVER_EMOJIS, None, None))
   );

   // Non-string values revert from a non-default mode back to `onlyUnicode`.
   h.set_setting(
      "shownEmojis",
      SettingValue::String("currentServer".to_owned()),
   );
   assert_eq!(h.plugin().current_settings().shown_emojis, "currentServer");
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_NO_SERVER_EMOJIS_CURRENT, None, None))
   );
   h.set_setting("shownEmojis", SettingValue::Bool(true));
   assert_eq!(h.plugin().current_settings().shown_emojis, "onlyUnicode");
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_NO_SERVER_EMOJIS, None, None))
   );

   // Unrelated keys are ignored.
   h.set_setting("otherKey", SettingValue::String("all".to_owned()));
   assert_eq!(h.plugin().current_settings().shown_emojis, "onlyUnicode");

   // Disable clears policy to 0 and ignores further updates.
   h.disable();
   assert!(!h.plugin().is_enabled());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
   h.set_setting(
      "shownEmojis",
      SettingValue::String("currentServer".to_owned()),
   );
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_applies_persisted_modes_and_sanitizes_invalid_with_grant() {
   for (persisted, expected_setting, expected_bits) in [
      (
         "currentServer",
         "currentServer",
         POLICY_NO_SERVER_EMOJIS_CURRENT,
      ),
      ("all", "all", 0),
      ("bogus", "onlyUnicode", POLICY_NO_SERVER_EMOJIS),
   ] {
      let mut host = MockHostV2::new([], [GrantV2::ClientPolicy]);
      host.v1.set_string("shownEmojis", persisted);
      let mut h = TestHarnessV2::<NoServerEmojisPlugin>::with_host(host);
      h.enable().expect("enable with ClientPolicy grant");
      assert!(h.plugin().is_enabled(), "persisted={persisted}");
      assert_eq!(
         h.plugin().current_settings().shown_emojis,
         expected_setting,
         "persisted={persisted}"
      );
      assert_eq!(
         h.host().wave3_client_policy,
         Some((expected_bits, None, None)),
         "persisted={persisted}"
      );
   }
}

#[test]
fn enable_with_all_mode_still_requires_client_policy_grant() {
   let mut host = MockHostV2::new([], []);
   host.v1.set_string("shownEmojis", "all");
   let mut h = TestHarnessV2::<NoServerEmojisPlugin>::with_host(host);
   assert!(h.enable().is_err());
   assert!(!h.plugin().is_enabled());
   assert_eq!(h.host().wave3_client_policy, None);
}
