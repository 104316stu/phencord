//! WASM v0.2 port of `ImageZoom` (`imageZoom`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::fmt;

use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
};
use serde::{
   Deserialize,
   Deserializer,
   Serialize,
   de::{
      self,
      IgnoredAny,
      MapAccess,
      SeqAccess,
      Visitor,
   },
};

/// Wave 3 client UI policy bit enabling image-zoom viewer integration.
pub const POLICY_IMAGE_ZOOM: u32 = 1 << 14;
/// Single bounded `LocalStore` key persisted when `saveZoomValues` is enabled.
pub const STORE_KEY: &str = "zoom_values";
/// Panel snapshot key consumed by host/viewer integrations.
pub const PANEL_ID: &str = "imageZoom";

pub const DEFAULT_ZOOM: f64 = 2.0;
pub const MIN_ZOOM: f64 = 1.0;
pub const MAX_ZOOM: f64 = 50.0;

pub const DEFAULT_SIZE: u32 = 100;
pub const MIN_SIZE: u32 = 50;
pub const MAX_SIZE: u32 = 1000;

pub const DEFAULT_ZOOM_SPEED: f64 = 0.5;
pub const MIN_ZOOM_SPEED: f64 = 0.1;
pub const MAX_ZOOM_SPEED: f64 = 5.0;

const MAX_STORE_JSON_BYTES: usize = 512;

/// Clamps zoom multiplier into `1.0..=50.0` (matching catalog bounds),
/// rejecting `NaN` and infinities.
pub fn clamp_zoom(raw: f64) -> f64 {
   if !raw.is_finite() {
      return DEFAULT_ZOOM;
   }
   raw.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// Clamps lens size (px) into `50..=1000` (matching catalog bounds), rejecting
/// `NaN` and infinities.
pub fn clamp_size(raw: f64) -> u32 {
   if !raw.is_finite() {
      return DEFAULT_SIZE;
   }
   raw.round().clamp(f64::from(MIN_SIZE), f64::from(MAX_SIZE)) as u32
}

/// Clamps zoom speed multiplier into `0.1..=5.0`, rejecting `NaN` and
/// infinities.
pub fn clamp_zoom_speed(raw: f64) -> f64 {
   if !raw.is_finite() {
      return DEFAULT_ZOOM_SPEED;
   }
   raw.clamp(MIN_ZOOM_SPEED, MAX_ZOOM_SPEED)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct SavedZoomValues {
   zoom: f64,
   size: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct RawSavedZoom {
   zoom: Option<f64>,
   size: Option<f64>,
}

impl<'de> Deserialize<'de> for RawSavedZoom {
   fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
      struct SavedVisitor;
      impl<'de> Visitor<'de> for SavedVisitor {
         type Value = RawSavedZoom;

         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a saved zoom_values JSON object")
         }

         fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = RawSavedZoom::default();
            let mut seen = 0usize;
            while let Some(key) = map.next_key::<&str>()? {
               seen = seen.saturating_add(1);
               if seen > 16 {
                  let _ = map.next_value::<IgnoredAny>()?;
                  continue;
               }
               match key {
                  "zoom" => out.zoom = map.next_value::<OptFiniteF64>()?.0,
                  "size" => out.size = map.next_value::<OptFiniteF64>()?.0,
                  _ => {
                     let _ = map.next_value::<IgnoredAny>()?;
                  },
               }
            }
            Ok(out)
         }
      }
      d.deserialize_map(SavedVisitor)
   }
}

struct OptFiniteF64(Option<f64>);

impl<'de> Deserialize<'de> for OptFiniteF64 {
   fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
      struct NumVisitor;
      impl<'de> Visitor<'de> for NumVisitor {
         type Value = OptFiniteF64;

         fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a finite number or null")
         }

         fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
            Ok(OptFiniteF64(v.is_finite().then_some(v)))
         }

         fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            let f = v as f64;
            Ok(OptFiniteF64(f.is_finite().then_some(f)))
         }

         fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            let f = v as f64;
            Ok(OptFiniteF64(f.is_finite().then_some(f)))
         }

         fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(OptFiniteF64(None))
         }

         fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(OptFiniteF64(None))
         }

         fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
            Ok(OptFiniteF64(None))
         }

         fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
            Ok(OptFiniteF64(None))
         }

         fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(OptFiniteF64(None))
         }

         fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(OptFiniteF64(None))
         }
      }
      d.deserialize_any(NumVisitor)
   }
}

fn parse_saved_zoom(raw: &str) -> Option<RawSavedZoom> {
   if raw.is_empty() || raw.len() > MAX_STORE_JSON_BYTES {
      return None;
   }
   serde_json::from_str::<RawSavedZoom>(raw).ok()
}

/// Settings schema matching `plugins/catalog/entries_b.rs` 1-to-1.
#[derive(Clone, Debug, PartialEq, phencord_sdk::Settings)]
pub struct ImageZoomSettings {
   #[setting(
      key = "saveZoomValues",
      label = "Save Zoom Values",
      description = "Whether to save zoom and lens size values",
      default = true
   )]
   pub save_zoom_values: bool,

   #[setting(
      key = "invertScroll",
      label = "Invert Scroll",
      description = "Invert scroll",
      default = true
   )]
   pub invert_scroll: bool,

   #[setting(
      key = "nearestNeighbour",
      label = "Nearest Neighbour",
      description = "Use Nearest Neighbour Interpolation when scaling images",
      default = false
   )]
   pub nearest_neighbour: bool,

   #[setting(
      key = "square",
      label = "Square",
      description = "Make the lens square",
      default = false
   )]
   pub square: bool,

   #[setting(
      key = "zoom",
      label = "Zoom",
      description = "Zoom of the lens",
      default = 2.0,
      min = 1.0,
      max = 50.0,
      step = 0.5,
      unit = "x"
   )]
   pub zoom: f64,

   #[setting(
      key = "size",
      label = "Size",
      description = "Radius / Size of the lens",
      default = 100.0,
      min = 50.0,
      max = 1000.0,
      step = 25.0,
      unit = "px"
   )]
   pub size: f64,

   #[setting(
      key = "zoomSpeed",
      label = "Zoom Speed",
      description = "How fast the zoom / lens size changes",
      default = 0.5,
      min = 0.1,
      max = 5.0,
      step = 0.1,
      unit = "x"
   )]
   pub zoom_speed: f64,
}

impl Default for ImageZoomSettings {
   fn default() -> Self {
      Self {
         save_zoom_values:  true,
         invert_scroll:     true,
         nearest_neighbour: false,
         square:            false,
         zoom:              DEFAULT_ZOOM,
         size:              f64::from(DEFAULT_SIZE),
         zoom_speed:        DEFAULT_ZOOM_SPEED,
      }
   }
}

/// Sanitized snapshot published to `SettingsPanelSnapshot` and exposed for
/// tests.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageZoomState {
   pub save_zoom_values:  bool,
   pub invert_scroll:     bool,
   pub nearest_neighbour: bool,
   pub square:            bool,
   pub zoom:              f64,
   pub size:              u32,
   pub zoom_speed:        f64,
}

impl Default for ImageZoomState {
   fn default() -> Self {
      Self {
         save_zoom_values:  true,
         invert_scroll:     true,
         nearest_neighbour: false,
         square:            false,
         zoom:              DEFAULT_ZOOM,
         size:              DEFAULT_SIZE,
         zoom_speed:        DEFAULT_ZOOM_SPEED,
      }
   }
}

impl ImageZoomState {
   fn from_settings(s: &ImageZoomSettings) -> Self {
      Self {
         save_zoom_values:  s.save_zoom_values,
         invert_scroll:     s.invert_scroll,
         nearest_neighbour: s.nearest_neighbour,
         square:            s.square,
         zoom:              clamp_zoom(s.zoom),
         size:              clamp_size(s.size),
         zoom_speed:        clamp_zoom_speed(s.zoom_speed),
      }
   }
}

#[phencord_sdk::plugin_v2(
    id = "imageZoom",
    name = "ImageZoom",
    description = "Lets you zoom in to images and gifs. Use scroll wheel to zoom in and shift + scroll wheel to increase lens radius / size",
    authors = ["aerosstube"],
    tags = ["Media", "Utility"],
    default_enabled = false,
    requires_restart = true,
    deps = [],
    needs = [LocalStore],
    needs_v2 = [ClientPolicy, SettingsPanelSnapshot],
)]
#[derive(Debug, Default)]
pub struct ImageZoom {
   enabled: bool,
   state:   ImageZoomState,
}

impl ImageZoom {
   pub fn is_enabled(&self) -> bool {
      self.enabled
   }

   pub fn state(&self) -> &ImageZoomState {
      &self.state
   }

   fn persist_saved_values(&self, cx: &mut CxV2<'_, ImageZoomSettings>) {
      if !self.state.save_zoom_values {
         return;
      }
      let saved = SavedZoomValues {
         zoom: self.state.zoom,
         size: self.state.size,
      };
      if let Ok(json) = serde_json::to_string(&saved) {
         if json.len() <= MAX_STORE_JSON_BYTES {
            let _ = cx.store().set(STORE_KEY, &json);
         }
      }
   }

   fn publish_snapshot(&self, cx: &mut CxV2<'_, ImageZoomSettings>) {
      if let Ok(json) = serde_json::to_string(&self.state) {
         let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &json);
      }
   }
}

impl Plugin for ImageZoom {
   type Settings = ImageZoomSettings;

   fn manifest() -> PluginManifest {
      ImageZoom::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ImageZoom {
   fn manifest_v2() -> PluginManifestV2 {
      ImageZoom::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      // Leave `zoom_x100` as `None` because host `AVATAR_ZOOM_X100` serves
      // `unlockedAvatarZoom`.
      cx.policy()
         .set_client_ui_policy(POLICY_IMAGE_ZOOM, None, None)?;
      let mut next = ImageZoomState::from_settings(cx.settings());
      if next.save_zoom_values {
         if let Ok(Some(raw)) = cx.store().get(STORE_KEY) {
            if let Some(saved) = parse_saved_zoom(&raw) {
               if let Some(z) = saved.zoom {
                  next.zoom = clamp_zoom(z);
               }
               if let Some(sz) = saved.size {
                  next.size = clamp_size(sz);
               }
            }
         }
      }
      self.state = next;
      self.enabled = true;
      self.publish_snapshot(cx);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
      let _ = cx.policy().set_client_ui_policy(0, None, None);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      let mut persist = false;
      match (key, value) {
         ("saveZoomValues", SettingValue::Bool(v)) => {
            let was = self.state.save_zoom_values;
            self.state.save_zoom_values = *v;
            if *v {
               persist = true;
            } else if was {
               let _ = cx.store().remove(STORE_KEY);
            }
         },
         ("invertScroll", SettingValue::Bool(v)) => self.state.invert_scroll = *v,
         ("nearestNeighbour", SettingValue::Bool(v)) => self.state.nearest_neighbour = *v,
         ("square", SettingValue::Bool(v)) => self.state.square = *v,
         ("zoom", SettingValue::Number(v)) => {
            if !v.is_finite() {
               return;
            }
            self.state.zoom = clamp_zoom(*v);
            persist = self.state.save_zoom_values;
         },
         ("size", SettingValue::Number(v)) => {
            if !v.is_finite() {
               return;
            }
            self.state.size = clamp_size(*v);
            persist = self.state.save_zoom_values;
         },
         ("zoomSpeed", SettingValue::Number(v)) => {
            if !v.is_finite() {
               return;
            }
            self.state.zoom_speed = clamp_zoom_speed(*v);
         },
         _ => return,
      }
      if persist {
         self.persist_saved_values(cx);
      }
      self.publish_snapshot(cx);
   }
}

#[cfg(test)] mod tests;
