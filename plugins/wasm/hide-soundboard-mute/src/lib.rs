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

/// Avatar of a person in a direct call, followed by the user id.
const DM_AVATAR: &str = "dm-call-avatar-";
/// Discord shares one badge between mute, deafen and soundboard mute. Only the
/// label of the avatar, `<name>, <status>`, tells which it is.
const DM_STATUS: &str = ", Soundboard muted by you";
/// Id and fill of that badge; the fill also finds it under a generic id.
const DM_BADGE: &str = "badge";
const DM_BADGE_RGBA: u32 = 0xDA3E_44FF;

/// `POLICY_HIDE_SOUNDBOARD_MUTE` in `phencord_host::plugin_bus::wave3_policy`:
/// avatars in a direct call get neither the badge nor the hole for it. Where
/// that is not possible, hiding the badge is what is left.
pub const POLICY_HIDE_SOUNDBOARD_MUTE: u32 = 1 << 30;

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
      description = "Hide the icon on people's tiles and avatars in a call",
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

/// Whether `node` is the badge of an avatar whose soundboard is muted.
fn is_dm_badge(node: &UiNodeSnapshot) -> bool {
   let is_avatar = |id: &Option<String>| {
      id.as_deref()
         .and_then(|id| id.strip_prefix(DM_AVATAR))
         .is_some_and(|user| !user.is_empty() && user.bytes().all(|b| b.is_ascii_digit()))
   };
   (node.id_name.as_deref() == Some(DM_BADGE) || node.background_rgba == Some(DM_BADGE_RGBA))
      && node
         .ancestors
         .iter()
         .find(|a| is_avatar(&a.id_name) || is_avatar(&a.automation_id))
         .and_then(|a| a.label.as_deref())
         .is_some_and(|label| label.ends_with(DM_STATUS))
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
    needs_v2 = [UiTapLayout, ClientPolicy],
    hooks = [UiLayout],
)]
#[derive(Debug, Default)]
pub struct HideSoundboardMute {
   enabled: bool,
}

impl HideSoundboardMute {
   fn sync(cx: &mut CxV2<'_, HideSoundboardMuteSettings>) -> Result<(), PluginError> {
      let settings = *cx.settings();
      let mut targets: Vec<UiTarget> = hidden_ids(settings)
         .map(|id| UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(id.to_owned())))
         .collect();
      if settings.call_tiles {
         targets.push(UiTarget::Within(UiLeafTarget::IdOrAutomationPrefix(
            DM_AVATAR.to_owned(),
         )));
      }
      let policy = if settings.call_tiles {
         POLICY_HIDE_SOUNDBOARD_MUTE
      } else {
         0
      };
      cx.ui_tap().set_ui_targets(&targets)?;
      cx.policy().set_client_ui_policy(policy, None, None)?;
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
      let _ = cx.policy().set_client_ui_policy(0, None, None);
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
      if is_hidden || (cx.settings().call_tiles && is_dm_badge(node)) {
         vec![UiOp::Hide]
      } else {
         Vec::new()
      }
   }
}

#[cfg(test)] mod tests;
