//! Unit tests for `betterFolders`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   SettingKind,
   SettingValue,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use crate::{
   BetterFoldersPlugin,
   POLICY_BETTER_FOLDERS_CLOSE_OTHERS,
};

#[test]
fn manifest_exposes_only_close_others_and_client_policy_grant() {
   let m = BetterFoldersPlugin::manifest_v2();
   assert_eq!(m.base.id, "betterFolders");
   assert_eq!(m.base.name, "BetterFolders");
   assert_eq!(
      m.base.description,
      "Shows server folders on dedicated sidebar and adds folder related improvements"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Organisation", "Servers", "Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
   assert_eq!(POLICY_BETTER_FOLDERS_CLOSE_OTHERS, 1 << 10);

   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "closeOthers");
   assert_eq!(s.label, "Close Others");
   assert_eq!(s.description, "Close other folders when opening a folder");
   assert_eq!(s.kind, SettingKind::Bool(false));
   assert!(!s.requires_restart);
}

#[test]
fn close_others_toggles_policy_live_and_disable_clears() {
   let mut h = TestHarnessV2::<BetterFoldersPlugin>::new();
   h.enable().unwrap();
   assert!(h.plugin().is_active());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
   assert_eq!(h.host().v1.css, None);

   h.set_setting("closeOthers", SettingValue::Bool(true));
   assert!(h.plugin().current_settings().close_others);
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_BETTER_FOLDERS_CLOSE_OTHERS, None, None))
   );

   h.set_setting("sidebarAnim", SettingValue::Bool(false));
   assert!(h.plugin().current_settings().close_others);
   assert_eq!(h.host().v1.css, None);

   h.set_setting("closeOthers", SettingValue::Bool(false));
   assert!(!h.plugin().current_settings().close_others);
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));

   h.disable();
   assert!(!h.plugin().is_active());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
   assert_eq!(h.host().v1.css, None);
}

#[test]
fn enable_fails_without_client_policy_grant() {
   let mut host = MockHostV2::new([], []);
   host
      .v1
      .settings
      .insert("closeOthers".to_owned(), SettingValue::Bool(true));
   let mut h = TestHarnessV2::<BetterFoldersPlugin>::with_host(host);
   assert!(h.enable().is_err());
   assert!(!h.plugin().is_active());
   assert_eq!(h.host().wave3_client_policy, None);
}
