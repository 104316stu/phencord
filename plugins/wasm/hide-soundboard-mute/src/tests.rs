//! Unit tests for `HideSoundboardMute`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   SettingValue,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};

use crate::{
   CALL_TILE_ICON,
   HideSoundboardMute,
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
fn asks_only_for_the_layout_tap() {
   let manifest = HideSoundboardMute::manifest_v2();
   assert!(manifest.base.needs.is_empty());
   assert_eq!(manifest.needs_v2, [GrantV2::UiTapLayout]);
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
   assert_eq!(h.host().ui_targets.len(), 2);
   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(!hides(&mut h, VOICE_USER_ICON));
}
