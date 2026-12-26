//! WASM `@0.3.0` port of `ImageZoom` (`imageZoom`), wired to the live
//! cross-OS pure-float media viewer zoom leaf detours.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
};
use serde::Serialize;

/// Wave 3 client UI policy bit enabling media viewer zoom detours (`1 << 14`).
pub const POLICY_IMAGE_ZOOM: u32 = 1 << 14;
/// Panel snapshot key synced to `image_zoom_hook`.
pub const PANEL_ID: &str = "imageZoom";

pub const DEFAULT_ZOOM: f64 = 50.0;
pub const MIN_ZOOM: f64 = 1.0;
pub const MAX_ZOOM: f64 = 50.0;

pub const DEFAULT_ZOOM_SPEED: f64 = 1.0;
pub const MIN_ZOOM_SPEED: f64 = 0.1;
pub const MAX_ZOOM_SPEED: f64 = 5.0;

/// Clamps maximum zoom multiplier into `1.0..=50.0`, rejecting `NaN` and
/// infinities back to [`DEFAULT_ZOOM`].
pub fn clamp_zoom(raw: f64) -> f64 {
   if !raw.is_finite() {
      return DEFAULT_ZOOM;
   }
   raw.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// Clamps scroll-wheel zoom speed multiplier into `0.1..=5.0`, rejecting `NaN`
/// and infinities back to [`DEFAULT_ZOOM_SPEED`].
pub fn clamp_zoom_speed(raw: f64) -> f64 {
   if !raw.is_finite() {
      return DEFAULT_ZOOM_SPEED;
   }
   raw.clamp(MIN_ZOOM_SPEED, MAX_ZOOM_SPEED)
}

/// Effective settings honored directly by the host's media viewer float
/// detours.
#[derive(Clone, Debug, PartialEq, Settings)]
pub struct ImageZoomSettings {
   #[setting(
      key = "zoom",
      label = "Max Zoom",
      description = "How many times larger the viewer can make an image. Discord's own limit stays if it is higher.",
      default = 50.0,
      min = 1.0,
      max = 50.0,
      step = 0.5,
      unit = "x",
      requires_restart = false
   )]
   pub zoom: f64,

   #[setting(
      key = "zoomSpeed",
      label = "Zoom Speed",
      description = "How fast the mouse wheel zooms, where 1 is Discord's own speed",
      default = 1.0,
      min = 0.1,
      max = 5.0,
      step = 0.1,
      unit = "x",
      requires_restart = false
   )]
   pub zoom_speed: f64,

   #[setting(
      key = "invertScroll",
      label = "Invert Scroll",
      description = "Reverse the direction in which the mouse wheel zooms",
      default = false,
      requires_restart = false
   )]
   pub invert_scroll: bool,
}

impl Default for ImageZoomSettings {
   fn default() -> Self {
      Self {
         zoom:          DEFAULT_ZOOM,
         zoom_speed:    DEFAULT_ZOOM_SPEED,
         invert_scroll: false,
      }
   }
}

/// Sanitized snapshot published to `SettingsPanelSnapshot` and synced to the
/// host's `image_zoom_hook` atomics.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageZoomState {
   pub zoom:          f64,
   pub zoom_speed:    f64,
   pub invert_scroll: bool,
}

impl Default for ImageZoomState {
   fn default() -> Self {
      Self {
         zoom:          DEFAULT_ZOOM,
         zoom_speed:    DEFAULT_ZOOM_SPEED,
         invert_scroll: false,
      }
   }
}

impl ImageZoomState {
   fn from_settings(s: &ImageZoomSettings) -> Self {
      Self {
         zoom:          clamp_zoom(s.zoom),
         zoom_speed:    clamp_zoom_speed(s.zoom_speed),
         invert_scroll: s.invert_scroll,
      }
   }
}

#[phencord_sdk::plugin_v2(
    id = "imageZoom",
    name = "ImageZoom",
    description = "Zooms in on images in the viewer up to 50x, with adjustable scroll speed",
    authors = ["aerosstube"],
    tags = ["Media", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [ClientPolicy, SettingsPanelSnapshot],
    hooks = [],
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
      let next = ImageZoomState::from_settings(cx.settings());
      self.state = next;
      self.publish_snapshot(cx);
      // Leave `zoom_x100` as `None` because host `AVATAR_ZOOM_X100` serves
      // `unlockedAvatarZoom` (capped at 16x).
      if let Err(err) = cx
         .policy()
         .set_client_ui_policy(POLICY_IMAGE_ZOOM, None, None)
      {
         let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
         return Err(err.into());
      }
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.policy().set_client_ui_policy(0, None, None);
      let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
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
      match (key, value) {
         ("zoom", SettingValue::Number(v)) => self.state.zoom = clamp_zoom(*v),
         ("zoomSpeed", SettingValue::Number(v)) => self.state.zoom_speed = clamp_zoom_speed(*v),
         ("invertScroll", SettingValue::Bool(v)) => self.state.invert_scroll = *v,
         _ => return,
      }
      self.publish_snapshot(cx);
   }
}

#[cfg(test)] mod tests;
