//! Unit tests for `overrideForumDefaults`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   CxV2,
   GrantV2,
   ImplementedHooks,
   PluginV2,
   SettingKind,
   SettingValue,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use crate::{
   OverrideForumDefaultsPlugin,
   OverrideForumDefaultsSettings,
   POLICY_FORUM_LAYOUT_GALLERY,
   POLICY_FORUM_LAYOUT_LIST,
   POLICY_FORUM_SORT_POSTED,
   POLICY_FORUM_SORT_RECENT,
};

#[test]
fn manifest_matches_catalog_metadata_and_settings() {
   let m = OverrideForumDefaultsPlugin::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "overrideForumDefaults");
   assert_eq!(m.base.name, "OverrideForumDefaults");
   assert_eq!(
      m.base.description,
      "Allows you to override default forum layout/sort order. you can still change it on a per-channel basis"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec![
      "Servers",
      "Organisation",
      "Customisation"
   ]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::ClientPolicy]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);
   assert_eq!(m.base.settings.len(), 2);

   let layout = &m.base.settings[0];
   assert_eq!(layout.key, "defaultLayout");
   assert_eq!(layout.label, "Default Layout");
   assert_eq!(layout.description, "Which layout to use as default");
   assert!(!layout.requires_restart);
   let SettingKind::Select(spec) = &layout.kind else {
      panic!("expected select setting for defaultLayout");
   };
   assert_eq!(spec.default_val, "1");
   assert_eq!(
      spec
         .options
         .iter()
         .map(|o| (o.label.as_str(), o.value.as_str()))
         .collect::<Vec<_>>(),
      vec![("List", "1"), ("Gallery", "2")]
   );

   let sort = &m.base.settings[1];
   assert_eq!(sort.key, "defaultSortOrder");
   assert_eq!(sort.label, "Default Sort Order");
   assert_eq!(sort.description, "Which sort order to use as default");
   assert!(!sort.requires_restart);
   let SettingKind::Select(spec) = &sort.kind else {
      panic!("expected select setting for defaultSortOrder");
   };
   assert_eq!(spec.default_val, "0");
   assert_eq!(
      spec
         .options
         .iter()
         .map(|o| (o.label.as_str(), o.value.as_str()))
         .collect::<Vec<_>>(),
      vec![("Recently Active", "0"), ("Date Posted", "1")]
   );
}

#[test]
fn defaults_toggle_invalid_fallback_disabled_guard_and_disable() {
   let mut host = MockHostV2::for_plugin::<OverrideForumDefaultsPlugin>();
   let mut plugin = OverrideForumDefaultsPlugin::default();

   // Directly invoking `on_setting_changed_v2` before `enable_v2` must be
   // ignored (no policy push or state update).
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_setting_changed_v2(
         &mut cx,
         "defaultLayout",
         &SettingValue::String("2".to_owned()),
      );
   }
   assert_eq!(host.wave3_client_policy, None);
   assert_eq!(plugin.current_settings().default_layout, "1");
   assert_eq!(plugin.current_settings().default_sort_order, "0");

   // Enable with default List (1) + Recently Active (0).
   {
      let mut cx = CxV2::new(&mut host);
      plugin.enable_v2(&mut cx).expect("enable should succeed");
   }
   assert!(plugin.is_enabled());
   assert_eq!(
      host.wave3_client_policy,
      Some((
         POLICY_FORUM_LAYOUT_LIST | POLICY_FORUM_SORT_RECENT,
         None,
         None
      ))
   );

   // Toggle to Gallery (2) + Date Posted (1).
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_setting_changed_v2(
         &mut cx,
         "defaultLayout",
         &SettingValue::String("2".to_owned()),
      );
      plugin.on_setting_changed_v2(
         &mut cx,
         "defaultSortOrder",
         &SettingValue::String("1".to_owned()),
      );
   }
   assert_eq!(
      host.wave3_client_policy,
      Some((
         POLICY_FORUM_LAYOUT_GALLERY | POLICY_FORUM_SORT_POSTED,
         None,
         None
      ))
   );

   // Invalid setting values fall back to List ("1") and Recently Active ("0").
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_setting_changed_v2(
         &mut cx,
         "defaultLayout",
         &SettingValue::String("99".to_owned()),
      );
      plugin.on_setting_changed_v2(
         &mut cx,
         "defaultSortOrder",
         &SettingValue::String("bogus".to_owned()),
      );
   }
   assert_eq!(plugin.current_settings().default_layout, "1");
   assert_eq!(plugin.current_settings().default_sort_order, "0");
   assert_eq!(
      host.wave3_client_policy,
      Some((
         POLICY_FORUM_LAYOUT_LIST | POLICY_FORUM_SORT_RECENT,
         None,
         None
      ))
   );

   // Disable clears policy to 0 and directly invoking `on_setting_changed_v2`
   // afterwards must leave both policy and settings unchanged.
   {
      let mut cx = CxV2::new(&mut host);
      plugin.disable_v2(&mut cx);
   }
   assert!(!plugin.is_enabled());
   assert_eq!(host.wave3_client_policy, Some((0, None, None)));
   {
      let mut cx = CxV2::new(&mut host);
      plugin.on_setting_changed_v2(
         &mut cx,
         "defaultLayout",
         &SettingValue::String("2".to_owned()),
      );
   }
   assert_eq!(host.wave3_client_policy, Some((0, None, None)));
   assert_eq!(plugin.current_settings().default_layout, "1");
   assert_eq!(plugin.current_settings().default_sort_order, "0");
}

#[test]
fn persisted_startup_settings_and_non_string_reload() {
   let mut h = TestHarnessV2::<OverrideForumDefaultsPlugin>::new();
   h.host_mut().v1.settings.insert(
      "defaultLayout".to_owned(),
      SettingValue::String("2".to_owned()),
   );
   h.host_mut().v1.settings.insert(
      "defaultSortOrder".to_owned(),
      SettingValue::String("1".to_owned()),
   );
   h.enable().expect("enable should succeed");
   assert_eq!(h.plugin().current_settings().default_layout, "2");
   assert_eq!(h.plugin().current_settings().default_sort_order, "1");
   assert_eq!(
      h.host().wave3_client_policy,
      Some((
         POLICY_FORUM_LAYOUT_GALLERY | POLICY_FORUM_SORT_POSTED,
         None,
         None
      ))
   );

   // Non-String updates must reload persisted settings from the host rather
   // than trusting a stale `CxV2` snapshot.
   let mut host = MockHostV2::for_plugin::<OverrideForumDefaultsPlugin>();
   let mut plugin = OverrideForumDefaultsPlugin::default();
   {
      let mut cx = CxV2::new(&mut host);
      plugin.enable_v2(&mut cx).expect("enable should succeed");
   }
   assert_eq!(plugin.current_settings().default_layout, "1");
   assert_eq!(plugin.current_settings().default_sort_order, "0");

   host.v1.settings.insert(
      "defaultLayout".to_owned(),
      SettingValue::String("2".to_owned()),
   );
   host.v1.settings.insert(
      "defaultSortOrder".to_owned(),
      SettingValue::String("1".to_owned()),
   );
   let stale = OverrideForumDefaultsSettings::default();
   let mut cx = CxV2::with_settings(&mut host, stale);
   plugin.on_setting_changed_v2(&mut cx, "defaultLayout", &SettingValue::Bool(true));
   assert_eq!(plugin.current_settings().default_layout, "2");
   assert_eq!(plugin.current_settings().default_sort_order, "0");
   assert_eq!(
      cx.settings().default_layout,
      "2",
      "reload_settings should refresh cx.settings()"
   );
   plugin.on_setting_changed_v2(&mut cx, "defaultSortOrder", &SettingValue::Number(1.0));
   assert_eq!(plugin.current_settings().default_layout, "2");
   assert_eq!(plugin.current_settings().default_sort_order, "1");
   assert_eq!(
      host.wave3_client_policy,
      Some((
         POLICY_FORUM_LAYOUT_GALLERY | POLICY_FORUM_SORT_POSTED,
         None,
         None
      ))
   );
}

#[test]
fn enable_fails_closed_without_client_policy_grant() {
   let mut h = TestHarnessV2::<OverrideForumDefaultsPlugin>::with_host(MockHostV2::new([], []));
   assert!(h.enable().is_err());
   assert!(!h.plugin().is_enabled());
   assert_eq!(h.host().wave3_client_policy, None);
}
