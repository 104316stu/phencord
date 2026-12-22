//! `HideSoundboardMute` (`hideSoundboardMute`): hides the "Soundboard muted by
//! you" indicators. Muted soundboards stay muted.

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
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
};

/// Icon in the voice user list of a channel.
const VOICE_USER_ICON: &str = "vu-soundboard-mute";
/// Icon on the tile of a person in a call.
const CALL_TILE_ICON: &str = "call-tile-soundboard-muted";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct HideSoundboardMuteSettings {
   #[setting(
      key = "voiceList",
      label = "Voice Channel List",
      description = "Hide the icon next to people in the voice channel list",
      default = true
   )]
   pub voice_list: bool,
   #[setting(
      key = "callTiles",
      label = "Call Tiles",
      description = "Hide the icon on people's tiles in a call",
      default = true
   )]
   pub call_tiles: bool,
}

/// Ids of the indicators to hide. Discord may give the same icon on several
/// people a suffix, so ids are matched by prefix.
fn hidden_ids(settings: HideSoundboardMuteSettings) -> impl Iterator<Item = &'static str> {
   [
      (settings.voice_list, VOICE_USER_ICON),
      (settings.call_tiles, CALL_TILE_ICON),
   ]
   .into_iter()
   .filter_map(|(on, id)| on.then_some(id))
}

#[phencord_sdk::plugin_v2(
    id = "hideSoundboardMute",
    name = "HideSoundboardMute",
    description = "Hides the soundboard mute icon on people in voice channels and calls.",
    authors = ["104316stu"],
    tags = ["Voice", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [UiTapLayout],
    hooks = [UiLayout],
)]
#[derive(Debug, Default)]
pub struct HideSoundboardMute {
   enabled: bool,
}

impl HideSoundboardMute {
   fn sync(cx: &mut CxV2<'_, HideSoundboardMuteSettings>) -> Result<(), PluginError> {
      let targets: Vec<UiTarget> = hidden_ids(*cx.settings())
         .map(|id| UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(id.to_owned())))
         .collect();
      cx.ui_tap().set_ui_targets(&targets)?;
      Ok(())
   }
}

impl Plugin for HideSoundboardMute {
   type Settings = HideSoundboardMuteSettings;

   fn manifest() -> PluginManifest {
      HideSoundboardMute::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for HideSoundboardMute {
   fn manifest_v2() -> PluginManifestV2 {
      HideSoundboardMute::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      Self::sync(cx)?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if self.enabled {
         let _ = Self::sync(cx);
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let is_hidden = [&node.id_name, &node.automation_id]
         .into_iter()
         .flatten()
         .any(|id| hidden_ids(*cx.settings()).any(|prefix| id.starts_with(prefix)));
      if is_hidden {
         vec![UiOp::Hide]
      } else {
         Vec::new()
      }
   }
}

#[cfg(test)] mod tests;
