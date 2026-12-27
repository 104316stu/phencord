//! Safe host synchronization for declarative panel snapshots that drive live
//! plugin detours (`shikiCodeblocks.desktop`, `imageZoom`, `pinDms`).
//!
//! Calls into `crate::plugin_bus` happen strictly after `STORE` locks are
//! released, and each snapshot is accepted only from its owning `plugin_id`.

#![forbid(unsafe_code)]

use phencord_themes::highlight::{
   OwnedHighlightTheme,
   themes::DARK_PLUS,
};
use serde::Deserialize;

use crate::{
   plugin_bus::{
      self,
      PIN_DMS_PANEL_ID,
      PIN_DMS_PLUGIN_ID,
      STREAM_CLIPS_PANEL_ID,
      STREAM_CLIPS_PLUGIN_ID,
   },
   wasm_v2_io::deferred::{
      IO_DIRTY_BUS_RESYNC,
      mark_io_dirty,
   },
};

pub(super) const SHIKI_PLUGIN_ID: &str = "shikiCodeblocks.desktop";
pub(super) const SHIKI_PANEL_ID: &str = "shikiCodeblocks";
pub(super) const IMAGE_ZOOM_PLUGIN_ID: &str = "imageZoom";
pub(super) const IMAGE_ZOOM_PANEL_ID: &str = "imageZoom";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImageZoomSnapshotMsg {
   #[serde(default)]
   zoom:          Option<f64>,
   #[serde(default)]
   zoom_speed:    Option<f64>,
   #[serde(default)]
   invert_scroll: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShikiSnapshotMsg {
   #[serde(default)]
   active:     Option<bool>,
   #[serde(default)]
   source:     Option<String>,
   #[serde(default)]
   theme_id:   Option<String>,
   #[serde(default)]
   theme_name: Option<String>,
   #[serde(default)]
   bg_hex:     Option<String>,
   #[serde(default)]
   fg_hex:     Option<String>,
   #[serde(default)]
   palette:    Option<ShikiPaletteMsg>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShikiPaletteMsg {
   #[serde(default)]
   keyword:      Option<String>,
   #[serde(default)]
   control_flow: Option<String>,
   #[serde(default)]
   type_name:    Option<String>,
   #[serde(default)]
   function:     Option<String>,
   #[serde(default)]
   string:       Option<String>,
   #[serde(default)]
   number:       Option<String>,
   #[serde(default)]
   comment:      Option<String>,
   #[serde(default)]
   operator:     Option<String>,
   #[serde(default)]
   property:     Option<String>,
   #[serde(default)]
   constant:     Option<String>,
   #[serde(default)]
   tag:          Option<String>,
   #[serde(default)]
   diff_add:     Option<String>,
   #[serde(default)]
   diff_del:     Option<String>,
}

fn parse_strict_hex_rgb(raw: &str) -> Option<[u8; 3]> {
   let hex = raw.trim().strip_prefix('#')?;
   if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
      return None;
   }
   let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
   let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
   let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
   Some([r, g, b])
}

fn override_fg(slot: &mut phencord_themes::highlight::TokenStyle, raw: Option<&str>) {
   if let Some(rgb) = raw.and_then(parse_strict_hex_rgb) {
      slot.fg = Some(rgb);
   }
}

fn build_custom_theme(msg: &ShikiSnapshotMsg, pal: &ShikiPaletteMsg) -> OwnedHighlightTheme {
   let mut colors = DARK_PLUS.colors;
   override_fg(&mut colors.keyword, pal.keyword.as_deref());
   override_fg(&mut colors.control_flow, pal.control_flow.as_deref());
   override_fg(&mut colors.type_name, pal.type_name.as_deref());
   override_fg(&mut colors.function, pal.function.as_deref());
   override_fg(&mut colors.string, pal.string.as_deref());
   override_fg(&mut colors.number, pal.number.as_deref());
   override_fg(&mut colors.comment, pal.comment.as_deref());
   override_fg(&mut colors.operator, pal.operator.as_deref());
   override_fg(&mut colors.property, pal.property.as_deref());
   override_fg(&mut colors.constant, pal.constant.as_deref());
   override_fg(&mut colors.tag, pal.tag.as_deref());
   override_fg(&mut colors.diff_add, pal.diff_add.as_deref());
   override_fg(&mut colors.diff_del, pal.diff_del.as_deref());
   let bg = msg
      .bg_hex
      .as_deref()
      .and_then(parse_strict_hex_rgb)
      .unwrap_or(DARK_PLUS.bg);
   let fg = msg
      .fg_hex
      .as_deref()
      .and_then(parse_strict_hex_rgb)
      .unwrap_or(DARK_PLUS.fg);
   let id = msg
      .theme_id
      .as_deref()
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .unwrap_or("custom")
      .chars()
      .take(64)
      .collect();
   let name = msg
      .theme_name
      .as_deref()
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .unwrap_or("Custom Theme")
      .chars()
      .take(64)
      .collect();
   OwnedHighlightTheme {
      id,
      name,
      bg,
      fg,
      colors,
   }
}

fn apply_shiki_snapshot(snapshot_json: &str) {
   let Ok(msg) = serde_json::from_str::<ShikiSnapshotMsg>(snapshot_json) else {
      return;
   };
   if msg.active == Some(false) {
      plugin_bus::clear_shiki_theme();
      return;
   }
   if msg.source.as_deref() == Some("custom") {
      if let Some(ref pal) = msg.palette {
         plugin_bus::set_shiki_custom_theme(Some(build_custom_theme(&msg, pal)));
         return;
      }
   }
   if let Some(theme_id) = msg.theme_id.as_deref() {
      plugin_bus::set_shiki_theme_by_name(theme_id);
   }
}

fn apply_image_zoom_snapshot(snapshot_json: &str) {
   let Ok(msg) = serde_json::from_str::<ImageZoomSnapshotMsg>(snapshot_json) else {
      return;
   };
   let max_zoom = msg
      .zoom
      .filter(|v| v.is_finite())
      .map_or(plugin_bus::DEFAULT_IMAGE_ZOOM_MAX, |v| v as f32);
   let speed = msg
      .zoom_speed
      .filter(|v| v.is_finite())
      .map_or(plugin_bus::DEFAULT_IMAGE_ZOOM_SPEED, |v| v as f32);
   let invert_scroll = msg.invert_scroll.unwrap_or(false);
   plugin_bus::set_image_zoom_settings(max_zoom, speed, invert_scroll);
}

fn reset_image_zoom_defaults() {
   plugin_bus::set_image_zoom_settings(
      plugin_bus::DEFAULT_IMAGE_ZOOM_MAX,
      plugin_bus::DEFAULT_IMAGE_ZOOM_SPEED,
      false,
   );
}

pub(super) fn sync_panel_published(plugin_id: &str, panel_id: &str, snapshot_json: &str) {
   match (plugin_id, panel_id) {
      (SHIKI_PLUGIN_ID, SHIKI_PANEL_ID) => apply_shiki_snapshot(snapshot_json),
      (IMAGE_ZOOM_PLUGIN_ID, IMAGE_ZOOM_PANEL_ID) => apply_image_zoom_snapshot(snapshot_json),
      (PIN_DMS_PLUGIN_ID, PIN_DMS_PANEL_ID) if plugin_bus::set_dm_pins(snapshot_json) => {
         mark_io_dirty(IO_DIRTY_BUS_RESYNC);
      },
      (STREAM_CLIPS_PLUGIN_ID, STREAM_CLIPS_PANEL_ID)
         if plugin_bus::set_stream_clips(snapshot_json) =>
      {
         mark_io_dirty(IO_DIRTY_BUS_RESYNC);
      },
      _ => {},
   }
}

pub(super) fn sync_panel_cleared(plugin_id: &str, panel_id: &str) {
   match (plugin_id, panel_id) {
      (SHIKI_PLUGIN_ID, SHIKI_PANEL_ID) => plugin_bus::clear_shiki_theme(),
      (IMAGE_ZOOM_PLUGIN_ID, IMAGE_ZOOM_PANEL_ID) => reset_image_zoom_defaults(),
      (PIN_DMS_PLUGIN_ID, PIN_DMS_PANEL_ID) => plugin_bus::clear_dm_pins(),
      (STREAM_CLIPS_PLUGIN_ID, STREAM_CLIPS_PANEL_ID) => plugin_bus::clear_stream_clips(),
      _ => {},
   }
}

pub(super) fn sync_plugin_revoked(plugin_id: &str) {
   match plugin_id {
      SHIKI_PLUGIN_ID => plugin_bus::clear_shiki_theme(),
      IMAGE_ZOOM_PLUGIN_ID => reset_image_zoom_defaults(),
      PIN_DMS_PLUGIN_ID => plugin_bus::clear_dm_pins(),
      STREAM_CLIPS_PLUGIN_ID => plugin_bus::clear_stream_clips(),
      _ => {},
   }
}

#[cfg(test)]
pub(super) fn reset_panels_for_tests() {
   plugin_bus::clear_shiki_theme();
   reset_image_zoom_defaults();
}

#[cfg(test)]
mod tests {
   use phencord_themes::highlight::{
      available_themes,
      theme_by_name,
   };

   use super::*;

   struct PanelTestGuard {
      _lock: std::sync::MutexGuard<'static, ()>,
   }

   impl PanelTestGuard {
      fn enter() -> Self {
         let lock = crate::plugins::api::THEME_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
         reset_panels_for_tests();
         Self { _lock: lock }
      }
   }

   impl Drop for PanelTestGuard {
      fn drop(&mut self) {
         reset_panels_for_tests();
      }
   }

   #[test]
   fn shiki_snapshot_updates_theme_only_for_owning_plugin_and_resets_on_revoke() {
      let _guard = PanelTestGuard::enter();
      let dracula_idx = available_themes()
         .iter()
         .position(|t| t.id == theme_by_name("dracula").id)
         .expect("dracula index");

      // Non-owning plugin ID cannot hijack Shiki theme.
      sync_panel_published(
         "otherPlugin",
         SHIKI_PANEL_ID,
         r#"{"active":true,"source":"builtin","themeId":"dracula"}"#,
      );
      assert_eq!(plugin_bus::shiki_theme_preset_id(), 0);

      // Owning plugin selects Dracula preset.
      sync_panel_published(
         SHIKI_PLUGIN_ID,
         SHIKI_PANEL_ID,
         r#"{"active":true,"source":"builtin","themeId":"dracula"}"#,
      );
      assert_eq!(plugin_bus::shiki_theme_preset_id(), dracula_idx);

      // Custom palette with invalid hex falls back safely without panicking.
      let custom_json = r##"{"active":true,"source":"custom","themeId":"custom","bgHex":"bad","fgHex":"#eeeeee","palette":{"keyword":"#ff00aa","comment":"#nothex"}}"##;
      let parsed: ShikiSnapshotMsg = serde_json::from_str(custom_json).expect("parse custom msg");
      let built = build_custom_theme(&parsed, parsed.palette.as_ref().expect("palette"));
      assert_eq!(built.bg, DARK_PLUS.bg);
      assert_eq!(built.fg, [0xEE, 0xEE, 0xEE]);
      assert_eq!(built.colors.keyword.fg, Some([0xFF, 0x00, 0xAA]));
      assert_eq!(built.colors.comment.fg, DARK_PLUS.colors.comment.fg);
      assert!(built.colors.comment.italic);
      sync_panel_published(SHIKI_PLUGIN_ID, SHIKI_PANEL_ID, custom_json);

      // Revocation restores default preset and clears custom theme.
      sync_plugin_revoked(SHIKI_PLUGIN_ID);
      assert_eq!(plugin_bus::shiki_theme_preset_id(), 0);
   }

   #[test]
   fn image_zoom_snapshot_updates_settings_only_for_owning_plugin_and_resets() {
      let _guard = PanelTestGuard::enter();

      sync_panel_published(
         "otherPlugin",
         IMAGE_ZOOM_PANEL_ID,
         r#"{"zoom":12.0,"zoomSpeed":2.5,"invertScroll":true}"#,
      );
      assert_eq!(
         plugin_bus::image_zoom_max(),
         plugin_bus::DEFAULT_IMAGE_ZOOM_MAX
      );

      sync_panel_published(
         IMAGE_ZOOM_PLUGIN_ID,
         IMAGE_ZOOM_PANEL_ID,
         r#"{"zoom":12.5,"zoomSpeed":2.5,"invertScroll":true}"#,
      );
      assert_eq!(plugin_bus::image_zoom_max(), 12.5);
      assert_eq!(plugin_bus::image_zoom_speed(), 2.5);
      assert!(plugin_bus::image_zoom_invert_scroll());

      // Clamping rejects out-of-range values cleanly.
      sync_panel_published(
         IMAGE_ZOOM_PLUGIN_ID,
         IMAGE_ZOOM_PANEL_ID,
         r#"{"zoom":999.0,"zoomSpeed":0.01,"invertScroll":false}"#,
      );
      assert_eq!(plugin_bus::image_zoom_max(), plugin_bus::MAX_IMAGE_ZOOM_MAX);
      assert_eq!(
         plugin_bus::image_zoom_speed(),
         plugin_bus::MIN_IMAGE_ZOOM_SPEED
      );
      assert!(!plugin_bus::image_zoom_invert_scroll());

      sync_panel_cleared(IMAGE_ZOOM_PLUGIN_ID, IMAGE_ZOOM_PANEL_ID);
      assert_eq!(
         plugin_bus::image_zoom_max(),
         plugin_bus::DEFAULT_IMAGE_ZOOM_MAX
      );
      assert_eq!(
         plugin_bus::image_zoom_speed(),
         plugin_bus::DEFAULT_IMAGE_ZOOM_SPEED
      );
   }
}
