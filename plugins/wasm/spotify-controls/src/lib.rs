//! `SpotifyControls` (`spotifyControls`): a player above the account.
//!
//! Phencord itself asks Windows what Spotify plays and draws the player, since
//! a plugin can neither place it there nor draw a cover. The plugin switches it
//! on and hands over the settings.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   Plugin,
   PluginError,
   PluginManifest,
   SettingValue,
   Settings,
   UiPanelItem,
};
use serde_json::json;

/// Phencord draws the player for this panel item.
pub const PANEL_ID: &str = "spotifyControls:player";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct SpotifyControlsSettings {
   #[setting(
      key = "hoverControls",
      label = "Hover Controls",
      description = "Show controls on hover",
      default = false
   )]
   pub hover_controls:                 bool,
   #[setting(
      key = "useSpotifyUris",
      label = "Use Spotify Uris",
      description = "Open Spotify URIs instead of Spotify URLs. Will only work if you have Spotify installed and might not work on all platforms",
      default = false
   )]
   pub use_spotify_uris:               bool,
   #[setting(
      key = "previousButtonRestartsTrack",
      label = "Previous Button Restarts Track",
      description = "Restart currently playing track when pressing the previous button if playtime is >3s",
      default = true
   )]
   pub previous_button_restarts_track: bool,
}

#[phencord_sdk::plugin(
    id = "spotifyControls",
    name = "SpotifyControls",
    description = "Adds a Spotify player above the account panel",
    authors = ["aerosstube"],
    tags = ["Media", "Activity"],
    default_enabled = false,
    requires_restart = false,
    needs = [UiSurface],
)]
#[derive(Debug, Default)]
pub struct SpotifyControls;

impl SpotifyControls {
   fn show(cx: &mut Cx<'_, SpotifyControlsSettings>) -> Result<(), PluginError> {
      let settings = *cx.settings();
      cx.ui().upsert_panel_item(&UiPanelItem {
         id:        PANEL_ID.to_owned(),
         title:     json!({
            "hoverControls": settings.hover_controls,
            "useSpotifyUris": settings.use_spotify_uris,
            "previousButtonRestartsTrack": settings.previous_button_restarts_track,
         })
         .to_string(),
         subtitle:  None,
         action_id: None,
      })?;
      Ok(())
   }
}

impl Plugin for SpotifyControls {
   type Settings = SpotifyControlsSettings;

   fn manifest() -> PluginManifest {
      SpotifyControls::manifest()
   }

   fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Self::show(cx)
   }

   fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
      let _ = cx.ui().remove_panel_item(PANEL_ID);
   }

   fn on_setting_changed(
      &mut self,
      cx: &mut Cx<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if Self::show(cx).is_err() {
         cx.log()
            .warn("[spotifyControls] the settings were not taken");
      }
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::{
      SettingValue,
      testing::TestHarness,
   };

   use super::{
      PANEL_ID,
      SpotifyControls,
   };

   #[test]
   fn hands_the_settings_over_while_it_is_on() {
      let mut harness = TestHarness::<SpotifyControls>::new();
      harness.enable().unwrap();
      let told = |harness: &TestHarness<SpotifyControls>| {
         harness.host().panel_items[PANEL_ID].title.clone()
      };
      assert!(told(&harness).contains(r#""previousButtonRestartsTrack":true"#));
      assert!(told(&harness).contains(r#""hoverControls":false"#));
      harness.set_setting("hoverControls", SettingValue::Bool(true));
      assert!(told(&harness).contains(r#""hoverControls":true"#));
      harness.disable();
      assert!(harness.host().panel_items.is_empty());
   }
}
