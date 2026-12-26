//! Unit tests for `NoPendingCount`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GrantV2,
   ImplementedHooks,
   SettingValue,
   UiAncestorInfo,
   UiNodeSnapshot,
   UiOp,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use super::{
   NoPendingCount,
   PLACES,
   pending_count_targets,
};

#[test]
fn manifest_and_settings_match_catalog() {
   let m = NoPendingCount::manifest_v2();
   assert_eq!(m.base.id, "noPendingCount");
   assert_eq!(m.base.name, "NoPendingCount");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Notifications", "Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.needs.is_empty());
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout]);
   assert_eq!(m.hooks, ImplementedHooks::UI_LAYOUT);

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "hideFriendRequestsCount",
      "hideMessageRequestsCount",
      "hidePremiumOffersCount",
   ]);
}

/// A number as Discord 2.0.102043 draws it at `place`, in the rows `rows`.
fn count(place: &str, rows: &[&str]) -> UiNodeSnapshot {
   let ancestor = |id: &str| {
      UiAncestorInfo {
         id_name:       (!id.is_empty()).then(|| id.to_owned()),
         id_number:     None,
         automation_id: None,
         label:         None,
      }
   };
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: PLACES.iter().position(|&p| p == place).unwrap() as u16,
      id_name:            None,
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    Some(0xD22D_39FF),
      view_id:            None,
      nearest_id:         Some("leyline::badge::native::NumberBadge".to_owned()),
      ancestors:          rows.iter().map(|id| ancestor(id)).collect(),
   }
}

fn at_home() -> UiNodeSnapshot {
   count("home", &["", "", "", "", "home-face", "", "home"])
}
fn at_friends() -> UiNodeSnapshot {
   count("dm-top-item", &[
      "el",
      "dm-friends-row",
      "",
      "",
      "dm-top-item",
   ])
}
fn at_message_requests() -> UiNodeSnapshot {
   count("dm-top-item", &["el", "", "dm-top-item"])
}
fn at_nitro() -> UiNodeSnapshot {
   count("dm-top-item", &["el", "", "dm-nitro-row", "dm-top-item"])
}
fn at_pending_tab() -> UiNodeSnapshot {
   count("friends-main", &["el", "el", "el", "el", "el"])
}

fn enabled(friends: bool, messages: bool, nitro: bool) -> TestHarnessV2<NoPendingCount> {
   let mut host = MockHostV2::for_plugin::<NoPendingCount>();
   for (key, on) in [
      ("hideFriendRequestsCount", friends),
      ("hideMessageRequestsCount", messages),
      ("hidePremiumOffersCount", nitro),
   ] {
      host
         .v1
         .settings
         .insert(key.to_owned(), SettingValue::Bool(on));
   }
   let mut harness = TestHarnessV2::with_host(host);
   harness.enable().unwrap();
   harness
}

/// Which counts are left at Home, Friends, Message Requests, Nitro and the
/// Pending tab.
fn left(h: &mut TestHarnessV2<NoPendingCount>) -> [bool; 5] {
   [
      at_home(),
      at_friends(),
      at_message_requests(),
      at_nitro(),
      at_pending_tab(),
   ]
   .map(|node| {
      let ops = h.dispatch_ui(&node);
      assert!(ops.is_empty() || ops == [UiOp::Hide], "{ops:?}");
      ops.is_empty()
   })
}

#[test]
fn every_switch_hides_its_own_count() {
   assert_eq!(left(&mut enabled(true, true, true)), [false; 5]);
   // The number at Home counts all of them, so it stays as long as one does.
   assert_eq!(left(&mut enabled(true, false, false)), [
      true, false, true, true, false
   ]);
   assert_eq!(left(&mut enabled(false, true, false)), [
      true, true, false, true, true
   ]);
   assert_eq!(left(&mut enabled(false, false, true)), [
      true, true, true, false, true
   ]);
   assert_eq!(left(&mut enabled(false, false, false)), [true; 5]);
}

#[test]
fn everything_else_there_stays() {
   let mut h = enabled(true, true, true);
   let shop = count("dm-top-item", &[
      "el",
      "dm-shop-row-item",
      "dm-shop-row",
      "dm-top-item",
   ]);
   let quests = count("dm-top-item", &["el", "dm-quests", "dm-top-item"]);
   let icon = UiNodeSnapshot {
      nearest_id: Some("leyline::half_pill::NativeHalfPill".to_owned()),
      ..at_home()
   };
   let around = UiNodeSnapshot {
      background_rgba: None,
      ..at_friends()
   };
   for node in [shop, quests, icon, around] {
      assert!(h.dispatch_ui(&node).is_empty(), "{node:?}");
   }
}

#[test]
fn a_disabled_plugin_looks_at_nothing() {
   let mut h = enabled(true, true, true);
   assert_eq!(h.host().ui_targets, pending_count_targets());
   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert_eq!(left(&mut h), [true; 5]);
}
