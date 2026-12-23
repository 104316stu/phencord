//! Unit tests for `HideSoundboardMute`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   SettingValue,
   UiAncestorInfo,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};

use crate::{
   CALL_TILE_ICON,
   DM_BADGE_RGBA,
   HideSoundboardMute,
   POLICY_HIDE_SOUNDBOARD_MUTE,
   VOICE_USER_ICON,
};

fn node(id_name: Option<&str>, automation_id: Option<&str>) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            id_name.map(str::to_owned),
      id_number:          None,
      automation_id:      automation_id.map(str::to_owned),
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

fn hides(h: &mut TestHarnessV2<HideSoundboardMute>, id: &str) -> bool {
   let by_id = h.dispatch_ui(&node(Some(id), None));
   let by_automation = h.dispatch_ui(&node(None, Some(id)));
   assert_eq!(by_id, by_automation);
   by_id == [UiOp::Hide]
}

#[test]
fn asks_only_for_the_layout_tap_and_the_policy() {
   let manifest = HideSoundboardMute::manifest_v2();
   assert!(manifest.base.needs.is_empty());
   assert_eq!(manifest.needs_v2, [
      GrantV2::UiTapLayout,
      GrantV2::ClientPolicy
   ]);
   assert!(!manifest.base.default_enabled);
}

#[test]
fn hides_both_indicators_and_nothing_else() {
   let mut h = TestHarnessV2::<HideSoundboardMute>::new();
   assert!(!hides(&mut h, VOICE_USER_ICON), "off");
   h.enable().unwrap();
   assert!(hides(&mut h, VOICE_USER_ICON));
   assert!(hides(&mut h, CALL_TILE_ICON));
   assert!(hides(&mut h, "vu-soundboard-mute-100000000000000001"));
   for other in ["vu-mute", "vu-deaf", "call-tile", "soundboard"] {
      assert!(!hides(&mut h, other), "{other}");
   }
}

#[test]
fn each_place_has_its_own_toggle() {
   let mut h = TestHarnessV2::<HideSoundboardMute>::new();
   h.enable().unwrap();
   h.set_setting("callTiles", SettingValue::Bool(false));
   assert!(hides(&mut h, VOICE_USER_ICON));
   assert!(!hides(&mut h, CALL_TILE_ICON));
   assert_eq!(h.host().ui_targets.len(), 1);
   h.set_setting("voiceList", SettingValue::Bool(false));
   assert!(!hides(&mut h, VOICE_USER_ICON));
   assert!(h.host().ui_targets.is_empty(), "nothing to look for");
}

#[test]
fn disable_removes_the_targets() {
   let mut h = TestHarnessV2::<HideSoundboardMute>::new();
   h.enable().unwrap();
   assert_eq!(h.host().ui_targets.len(), 3);
   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(!hides(&mut h, VOICE_USER_ICON));
}

#[test]
fn avatars_in_direct_calls_follow_the_call_setting() {
   const ON: Option<(u32, Option<u32>, Option<u8>)> =
      Some((POLICY_HIDE_SOUNDBOARD_MUTE, None, None));
   const OFF: Option<(u32, Option<u32>, Option<u8>)> = Some((0, None, None));
   assert_eq!(POLICY_HIDE_SOUNDBOARD_MUTE, 1 << 27);
   let mut h = TestHarnessV2::<HideSoundboardMute>::new();
   h.enable().unwrap();
   assert_eq!(h.host().wave3_client_policy, ON);
   h.set_setting("callTiles", SettingValue::Bool(false));
   assert_eq!(h.host().wave3_client_policy, OFF);
   h.set_setting("callTiles", SettingValue::Bool(true));
   assert_eq!(h.host().wave3_client_policy, ON);
   h.disable();
   assert_eq!(h.host().wave3_client_policy, OFF);
}

/// A badge on an avatar with this id and label.
fn badge(avatar: &str, label: Option<&str>) -> UiNodeSnapshot {
   let mut badge = node(Some("badge"), None);
   badge.ancestors = vec![UiAncestorInfo {
      id_name:       Some("el".to_owned()),
      id_number:     None,
      automation_id: Some(avatar.to_owned()),
      label:         label.map(str::to_owned),
   }];
   badge
}

#[test]
fn hides_the_badge_in_direct_calls_only_for_the_soundboard() {
   const AVATAR: &str = "dm-call-avatar-100000000000000001";
   let mut h = TestHarnessV2::<HideSoundboardMute>::new();
   h.enable().unwrap();
   let muted = badge(AVATAR, Some("Ann, Soundboard muted by you"));
   assert_eq!(h.dispatch_ui(&muted), [UiOp::Hide]);

   let mut by_fill = muted.clone();
   by_fill.id_name = Some("el".to_owned());
   assert!(h.dispatch_ui(&by_fill).is_empty(), "some other part");
   by_fill.background_rgba = Some(DM_BADGE_RGBA);
   assert_eq!(h.dispatch_ui(&by_fill), [UiOp::Hide]);

   for label in [
      Some("Ann, Muted"),
      Some("Ann, Deafened"),
      Some("Ann, Muted by you"),
      Some("Ann"),
      None,
   ] {
      let other = badge(AVATAR, label);
      assert!(h.dispatch_ui(&other).is_empty(), "{label:?}");
   }
   let ring = badge(
      "dm-call-avatar-ring-1",
      Some("Ann, Soundboard muted by you"),
   );
   assert!(h.dispatch_ui(&ring).is_empty(), "not the avatar");

   h.set_setting("callTiles", SettingValue::Bool(false));
   assert!(h.dispatch_ui(&muted).is_empty(), "off");
}
