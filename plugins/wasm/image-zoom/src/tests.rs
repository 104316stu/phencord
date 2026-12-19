//! Unit tests for `ImageZoom`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   ABI_VERSION_V2,
   CxV2,
   Grant,
   GrantV2,
   ImplementedHooks,
   PluginV2,
   SettingKind,
   SettingValue,
   testing::MockHostV2,
};

use super::{
   DEFAULT_SIZE,
   DEFAULT_ZOOM,
   DEFAULT_ZOOM_SPEED,
   ImageZoom,
   PANEL_ID,
   POLICY_IMAGE_ZOOM,
   STORE_KEY,
   clamp_size,
   clamp_zoom,
   clamp_zoom_speed,
};

#[test]
fn manifest_and_settings_match_catalog_exactly() {
   let m = ImageZoom::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "imageZoom");
   assert_eq!(m.base.name, "ImageZoom");
   assert_eq!(
      m.base.description,
      "Lets you zoom in to images and gifs. Use scroll wheel to zoom in and shift + scroll wheel to increase lens radius / size"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Media", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![Grant::LocalStore]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ClientPolicy,
      GrantV2::SettingsPanelSnapshot
   ]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(m.hooks, ImplementedHooks::EMPTY);

   let s = &m.base.settings;
   assert_eq!(s.len(), 7);
   assert_eq!(s[0].key, "saveZoomValues");
   assert_eq!(s[0].label, "Save Zoom Values");
   assert_eq!(
      s[0].description,
      "Whether to save zoom and lens size values"
   );
   assert_eq!(s[0].kind, SettingKind::Bool(true));
   assert!(!s[0].requires_restart);

   assert_eq!(s[1].key, "invertScroll");
   assert_eq!(s[1].kind, SettingKind::Bool(true));
   assert_eq!(s[2].key, "nearestNeighbour");
   assert_eq!(s[2].kind, SettingKind::Bool(false));
   assert_eq!(s[3].key, "square");
   assert_eq!(s[3].kind, SettingKind::Bool(false));

   match &s[4].kind {
      SettingKind::Number(r) => {
         assert_eq!(r.default_val, 2.0);
         assert_eq!(r.min, 1.0);
         assert_eq!(r.max, 50.0);
         assert_eq!(r.step, 0.5);
         assert_eq!(r.unit, "x");
      },
      other => panic!("expected zoom Number, got {other:?}"),
   }
   match &s[5].kind {
      SettingKind::Number(r) => {
         assert_eq!(r.default_val, 100.0);
         assert_eq!(r.min, 50.0);
         assert_eq!(r.max, 1000.0);
         assert_eq!(r.step, 25.0);
         assert_eq!(r.unit, "px");
      },
      other => panic!("expected size Number, got {other:?}"),
   }
   match &s[6].kind {
      SettingKind::Number(r) => {
         assert_eq!(r.default_val, 0.5);
         assert_eq!(r.min, 0.1);
         assert_eq!(r.max, 5.0);
         assert_eq!(r.step, 0.1);
         assert_eq!(r.unit, "x");
      },
      other => panic!("expected zoomSpeed Number, got {other:?}"),
   }
}

#[test]
fn clamping_rejects_nan_and_inf_and_bounds_ranges() {
   assert_eq!(clamp_zoom(f64::NAN), DEFAULT_ZOOM);
   assert_eq!(clamp_zoom(f64::INFINITY), DEFAULT_ZOOM);
   assert_eq!(clamp_zoom(f64::NEG_INFINITY), DEFAULT_ZOOM);
   assert_eq!(clamp_zoom(0.2), 1.0);
   assert_eq!(clamp_zoom(4.5), 4.5);
   assert_eq!(clamp_zoom(50.0), 50.0);
   assert_eq!(clamp_zoom(75.0), 50.0);

   assert_eq!(clamp_size(f64::NAN), DEFAULT_SIZE);
   assert_eq!(clamp_size(f64::INFINITY), DEFAULT_SIZE);
   assert_eq!(clamp_size(12.0), 50);
   assert_eq!(clamp_size(50.0), 50);
   assert_eq!(clamp_size(255.6), 256);
   assert_eq!(clamp_size(1000.0), 1000);
   assert_eq!(clamp_size(5000.0), 1000);

   assert_eq!(clamp_zoom_speed(f64::NAN), DEFAULT_ZOOM_SPEED);
   assert_eq!(clamp_zoom_speed(f64::NEG_INFINITY), DEFAULT_ZOOM_SPEED);
   assert_eq!(clamp_zoom_speed(0.0), 0.1);
   assert_eq!(clamp_zoom_speed(1.5), 1.5);
   assert_eq!(clamp_zoom_speed(9.0), 5.0);
}

#[test]
fn enable_sets_policy_loads_persisted_values_and_disable_clears() {
   let mut host = MockHostV2::for_plugin::<ImageZoom>();
   host.v1.store.insert(
      STORE_KEY.to_owned(),
      r#"{"zoom":75.5,"size":30,"unknown":[1,2,3]}"#.to_owned(),
   );
   let mut plugin = ImageZoom::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   assert!(plugin.is_enabled());
   assert_eq!(POLICY_IMAGE_ZOOM, 1 << 14);
   assert_eq!(
      host.wave3_client_policy,
      Some((POLICY_IMAGE_ZOOM, None, None))
   );
   // Saved values are clamped to catalog bounds.
   assert_eq!(plugin.state().zoom, 50.0);
   assert_eq!(plugin.state().size, 50);
   let snap = host.panel_snapshots.get(PANEL_ID).expect("panel snapshot");
   assert!(snap.contains("\"zoom\":50.0"));
   assert!(snap.contains("\"size\":50"));

   plugin.disable_v2(&mut CxV2::new(&mut host));
   assert!(!plugin.is_enabled());
   assert_eq!(host.wave3_client_policy, Some((0, None, None)));
   assert!(!host.panel_snapshots.contains_key(PANEL_ID));
}

#[test]
fn setting_changes_persist_reject_nan_and_respect_save_toggle() {
   let mut host = MockHostV2::for_plugin::<ImageZoom>();
   let mut plugin = ImageZoom::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "zoom",
      &SettingValue::Number(4.0),
   );
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "size",
      &SettingValue::Number(320.0),
   );
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "zoomSpeed",
      &SettingValue::Number(1.2),
   );
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "square",
      &SettingValue::Bool(true),
   );
   // NaN / Inf / wrong variant are ignored without corrupting state.
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "zoom",
      &SettingValue::Number(f64::NAN),
   );
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "size",
      &SettingValue::Number(f64::INFINITY),
   );
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "zoomSpeed",
      &SettingValue::Bool(false),
   );

   assert_eq!(plugin.state().zoom, 4.0);
   assert_eq!(plugin.state().size, 320);
   assert_eq!(plugin.state().zoom_speed, 1.2);
   assert!(plugin.state().square);
   let saved = host.v1.store.get(STORE_KEY).expect("persisted zoom_values");
   assert_eq!(saved, r#"{"zoom":4.0,"size":320}"#);

   // Turning saveZoomValues off removes the persisted key and stops saving
   // updates.
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "saveZoomValues",
      &SettingValue::Bool(false),
   );
   assert!(!host.v1.store.contains_key(STORE_KEY));
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "zoom",
      &SettingValue::Number(6.0),
   );
   assert!(!host.v1.store.contains_key(STORE_KEY));
   assert_eq!(plugin.state().zoom, 6.0);

   // Re-enabling saveZoomValues persists current clamped values immediately.
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "saveZoomValues",
      &SettingValue::Bool(true),
   );
   assert_eq!(
      host.v1.store.get(STORE_KEY).map(String::as_str),
      Some(r#"{"zoom":6.0,"size":320}"#)
   );
}

#[test]
fn oversized_or_corrupt_store_payload_falls_back_to_settings() {
   let mut host = MockHostV2::for_plugin::<ImageZoom>();
   host.v1.set_number("zoom", 3.5);
   host.v1.set_number("size", 200.0);
   host.v1.store.insert(STORE_KEY.to_owned(), "x".repeat(600));
   let mut plugin = ImageZoom::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");
   assert_eq!(plugin.state().zoom, 3.5);
   assert_eq!(plugin.state().size, 200);
}

#[test]
fn save_zoom_values_false_ignores_stored_values() {
   let mut host = MockHostV2::for_plugin::<ImageZoom>();
   host.v1.set_bool("saveZoomValues", false);
   host.v1.set_number("zoom", 2.5);
   host.v1.store.insert(
      STORE_KEY.to_owned(),
      r#"{"zoom":8.0,"size":512}"#.to_owned(),
   );
   let mut plugin = ImageZoom::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");
   assert_eq!(plugin.state().zoom, 2.5);
   assert_eq!(plugin.state().size, 100);
}

#[test]
fn saved_seq_or_map_zoom_field_is_skipped_without_losing_siblings() {
   let mut host = MockHostV2::for_plugin::<ImageZoom>();
   host.v1.set_number("zoom", 3.5);
   host
      .v1
      .store
      .insert(STORE_KEY.to_owned(), r#"{"zoom":[],"size":200}"#.to_owned());
   let mut plugin = ImageZoom::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");
   assert_eq!(plugin.state().zoom, 3.5);
   assert_eq!(plugin.state().size, 200);

   let mut host_map = MockHostV2::for_plugin::<ImageZoom>();
   host_map.v1.set_number("zoom", 4.0);
   host_map.v1.store.insert(
      STORE_KEY.to_owned(),
      r#"{"zoom":{"nested":[1,2]},"size":250}"#.to_owned(),
   );
   let mut plugin_map = ImageZoom::default();
   plugin_map
      .enable_v2(&mut CxV2::new(&mut host_map))
      .expect("enable");
   assert_eq!(plugin_map.state().zoom, 4.0);
   assert_eq!(plugin_map.state().size, 250);
}

#[test]
fn enable_denied_without_client_policy_grant() {
   let mut host = MockHostV2::empty();
   let mut plugin = ImageZoom::default();
   assert!(plugin.enable_v2(&mut CxV2::new(&mut host)).is_err());
   assert!(!plugin.is_enabled());
}
