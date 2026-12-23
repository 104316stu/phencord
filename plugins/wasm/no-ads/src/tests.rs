//! Unit tests for `NoAds`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   SettingValue,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};

use crate::NoAds;

const TOGGLES: [(&str, bool, &str); 6] = [
   ("quests", true, "quest-bar"),
   ("questsTab", true, "dm-quests"),
   ("shopMarketing", true, "shop-nagbar"),
   ("shopTab", false, "dm-shop-row"),
   ("nitroPromos", true, "premium-marketing-nagbar"),
   ("nitroTab", false, "dm-nitro-row"),
];

fn hides(h: &mut TestHarnessV2<NoAds>, id: &str) -> bool {
   let node = |id_name: Option<&str>, automation_id: Option<&str>| {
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
   };
   let by_id = h.dispatch_ui(&node(Some(id), None));
   assert_eq!(by_id, h.dispatch_ui(&node(None, Some(id))));
   by_id == [UiOp::Hide]
}

#[test]
fn asks_only_for_the_layout_tap() {
   let manifest = NoAds::manifest_v2();
   assert!(manifest.base.needs.is_empty());
   assert_eq!(manifest.needs_v2, [GrantV2::UiTapLayout]);
   assert!(!manifest.base.default_enabled);
}

#[test]
fn every_toggle_controls_its_own_elements() {
   let mut h = TestHarnessV2::<NoAds>::new();
   assert!(!hides(&mut h, "quest-bar"), "off");
   h.enable().unwrap();
   for (_, default, id) in TOGGLES {
      assert_eq!(hides(&mut h, id), default, "{id}");
   }
   for (key, default, id) in TOGGLES {
      let others = |h: &mut TestHarnessV2<NoAds>| -> Vec<bool> {
         TOGGLES
            .iter()
            .filter(|(k, ..)| *k != key)
            .map(|(_, _, other)| hides(h, other))
            .collect()
      };
      let before = others(&mut h);
      h.set_setting(key, SettingValue::Bool(!default));
      assert_eq!(hides(&mut h, id), !default, "{key}");
      assert_eq!(others(&mut h), before, "{key} changed another group");
      h.set_setting(key, SettingValue::Bool(default));
   }
}

#[test]
fn leaves_pages_dialogs_and_other_rows_alone() {
   let mut h = TestHarnessV2::<NoAds>::new();
   h.enable().unwrap();
   for (key, ..) in TOGGLES {
      h.set_setting(key, SettingValue::Bool(true));
   }
   for id in [
      "quest-home",
      "nitro-home",
      "shop-home",
      "dm-friends-row",
      "active",
      "friends-active-now-list",
      "dm-list",
      "premium-badge",
      "premium-checkout-item",
      "nitro-shop-reward-modal",
      "message-row-1",
   ] {
      assert!(!hides(&mut h, id), "{id}");
   }
   // The host accepts at most 32 targets per plugin.
   assert!(h.host().ui_targets.len() <= 32);
}

#[test]
fn disable_removes_the_targets() {
   let mut h = TestHarnessV2::<NoAds>::new();
   h.enable().unwrap();
   assert!(!h.host().ui_targets.is_empty());
   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(!hides(&mut h, "quest-bar"));
}
