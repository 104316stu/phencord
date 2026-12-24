//! Unit tests for `ImageZoom` effective settings, clamping, and snapshot sync.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   SettingValue,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use super::{
   DEFAULT_ZOOM,
   DEFAULT_ZOOM_SPEED,
   ImageZoom,
   MAX_ZOOM,
   MAX_ZOOM_SPEED,
   MIN_ZOOM,
   MIN_ZOOM_SPEED,
   PANEL_ID,
   POLICY_IMAGE_ZOOM,
   clamp_zoom,
   clamp_zoom_speed,
};

#[test]
fn manifest_is_least_privilege_and_exposes_only_effective_settings() {
   let m = ImageZoom::manifest_v2();
   assert_eq!(m.base.id, "imageZoom");
   assert!(!m.base.requires_restart);
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![
      GrantV2::ClientPolicy,
      GrantV2::SettingsPanelSnapshot,
   ]);
   assert!(m.hooks.is_empty());
   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec!["zoom", "zoomSpeed", "invertScroll"]);
}

#[test]
fn clamps_bounds_and_rejects_non_finite_values() {
   assert_eq!(clamp_zoom(0.0), MIN_ZOOM);
   assert_eq!(clamp_zoom(999.0), MAX_ZOOM);
   assert_eq!(clamp_zoom(f64::NAN), DEFAULT_ZOOM);
   assert_eq!(clamp_zoom(f64::INFINITY), DEFAULT_ZOOM);

   assert_eq!(clamp_zoom_speed(0.01), MIN_ZOOM_SPEED);
   assert_eq!(clamp_zoom_speed(10.0), MAX_ZOOM_SPEED);
   assert_eq!(clamp_zoom_speed(f64::NAN), DEFAULT_ZOOM_SPEED);
   assert_eq!(clamp_zoom_speed(f64::NEG_INFINITY), DEFAULT_ZOOM_SPEED);
}

#[test]
fn lifecycle_sets_policy_leaves_avatar_zoom_alone_and_syncs_snapshot() {
   let mut host = MockHostV2::for_plugin::<ImageZoom>();
   host
      .v1
      .settings
      .insert("zoom".to_owned(), SettingValue::Number(25.0));
   host
      .v1
      .settings
      .insert("zoomSpeed".to_owned(), SettingValue::Number(1.5));
   host
      .v1
      .settings
      .insert("invertScroll".to_owned(), SettingValue::Bool(true));
   let mut h = TestHarnessV2::<ImageZoom>::with_host(host);
   h.enable().expect("enable");
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_IMAGE_ZOOM, None, None))
   );
   let snap = h
      .host()
      .panel_snapshots
      .get(PANEL_ID)
      .expect("panel snapshot");
   assert!(snap.contains("\"zoom\":25.0"));
   assert!(snap.contains("\"zoomSpeed\":1.5"));
   assert!(snap.contains("\"invertScroll\":true"));

   h.set_setting("zoom", SettingValue::Number(120.0));
   h.set_setting("zoomSpeed", SettingValue::Number(f64::NAN));
   h.set_setting("invertScroll", SettingValue::Bool(false));
   let updated = h
      .host()
      .panel_snapshots
      .get(PANEL_ID)
      .expect("updated snapshot");
   assert!(updated.contains("\"zoom\":50.0"));
   assert!(updated.contains("\"zoomSpeed\":1.0"));
   assert!(updated.contains("\"invertScroll\":false"));

   h.disable();
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
   assert!(!h.host().panel_snapshots.contains_key(PANEL_ID));
}
