//! Unit tests for `NoPendingCount`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   ImplementedHooks,
   SettingValue,
   UiAncestorInfo,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};

use super::{
   NoPendingCount,
   NoPendingCountSettings,
   build_css,
   pending_count_targets,
};

fn make_node(
   id_name: Option<&str>,
   label: Option<&str>,
   child_count: u32,
   ancestor: Option<&str>,
) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle: 1,
      matched_target_idx: 0,
      id_name: id_name.map(str::to_owned),
      id_number: None,
      automation_id: None,
      label: label.map(str::to_owned),
      child_count,
      background_rgba: None,
      view_id: None,
      nearest_id: None,
      ancestors: ancestor
         .into_iter()
         .map(|a| {
            UiAncestorInfo {
               id_name:       Some(a.to_owned()),
               id_number:     None,
               automation_id: None,
               label:         None,
            }
         })
         .collect(),
   }
}

#[test]
fn manifest_and_settings_match_catalog() {
   let m = NoPendingCount::manifest_v2();
   assert_eq!(m.base.id, "noPendingCount");
   assert_eq!(m.base.name, "NoPendingCount");
   assert_eq!(
      m.base.description,
      "Removes the ping count of incoming friend requests, message requests, and nitro offers."
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Notifications", "Appearance"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::DynamicTheme]);
   assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout]);
   assert_eq!(m.hooks, ImplementedHooks::UI_LAYOUT);

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "hideFriendRequestsCount",
      "hideMessageRequestsCount",
      "hidePremiumOffersCount",
   ]);
}

#[test]
fn css_rules_and_targets_reflect_each_toggle() {
   let all_on = NoPendingCountSettings {
      hide_friend_requests_count:  true,
      hide_message_requests_count: true,
      hide_premium_offers_count:   true,
   };
   let css = build_css(all_on).unwrap();
   assert!(css.contains("___friends"));
   assert!(css.contains("___message-requests"));
   assert!(css.contains("___nitro"));
   assert_eq!(pending_count_targets(all_on).len(), 8);

   let only_friends = NoPendingCountSettings {
      hide_friend_requests_count:  true,
      hide_message_requests_count: false,
      hide_premium_offers_count:   false,
   };
   let css_f = build_css(only_friends).unwrap();
   assert!(css_f.contains("___friends"));
   assert!(!css_f.contains("___message-requests"));
   assert!(!css_f.contains("___nitro"));
   assert_eq!(pending_count_targets(only_friends).len(), 2);

   let only_msg_req = NoPendingCountSettings {
      hide_friend_requests_count:  false,
      hide_message_requests_count: true,
      hide_premium_offers_count:   false,
   };
   let css_m = build_css(only_msg_req).unwrap();
   assert!(!css_m.contains("___friends"));
   assert!(css_m.contains("___message-requests"));
   assert!(!css_m.contains("___nitro"));

   let only_nitro = NoPendingCountSettings {
      hide_friend_requests_count:  false,
      hide_message_requests_count: false,
      hide_premium_offers_count:   true,
   };
   let css_n = build_css(only_nitro).unwrap();
   assert!(!css_n.contains("___friends"));
   assert!(!css_n.contains("___message-requests"));
   assert!(css_n.contains("___nitro"));

   let all_off = NoPendingCountSettings {
      hide_friend_requests_count:  false,
      hide_message_requests_count: false,
      hide_premium_offers_count:   false,
   };
   assert!(build_css(all_off).is_none());
   assert!(pending_count_targets(all_off).is_empty());
}

#[test]
fn ui_layout_hides_only_badges_and_clears_on_disable() {
   let mut h = TestHarnessV2::<NoPendingCount>::new();
   h.enable().unwrap();
   assert!(h.host().v1.css.is_some());
   assert_eq!(h.host().ui_targets.len(), 8);

   // Direct badge hides.
   assert_eq!(
      h.dispatch_ui(&make_node(
         Some("friend-requests-badge-1"),
         Some("3"),
         0,
         None
      )),
      vec![UiOp::Hide]
   );
   // Numeric leaf badge inside container hides.
   assert_eq!(
      h.dispatch_ui(&make_node(None, Some("99+"), 0, Some("message-requests"))),
      vec![UiOp::Hide]
   );
   // Parent tab container itself is never hidden.
   assert!(
      h.dispatch_ui(&make_node(
         Some("friend-requests"),
         Some("Friends"),
         3,
         None
      ))
      .is_empty()
   );
   // Token-boundary matching rejects substrings like "account"/"discount",
   // non-pending badges, and multi-child headers.
   assert_eq!(
      h.dispatch_ui(&make_node(
         Some("message-requests-count"),
         None,
         0,
         Some("message-requests")
      )),
      vec![UiOp::Hide]
   );
   assert_eq!(
      h.dispatch_ui(&make_node(Some("number-badge"), None, 0, Some("nitro-tab"))),
      vec![UiOp::Hide]
   );
   assert!(
      h.dispatch_ui(&make_node(Some("account-row"), None, 0, Some("nitro-tab")))
         .is_empty()
   );
   assert!(
      h.dispatch_ui(&make_node(
         Some("discount-banner"),
         None,
         0,
         Some("store-tab")
      ))
      .is_empty()
   );
   assert!(
      h.dispatch_ui(&make_node(
         Some("profile-badge"),
         None,
         0,
         Some("friend-requests")
      ))
      .is_empty()
   );
   assert!(
      h.dispatch_ui(&make_node(
         Some("unread-count-header"),
         None,
         2,
         Some("message-requests")
      ))
      .is_empty()
   );

   // Disabling all toggles clears CSS and layout targets.
   h.set_setting("hideFriendRequestsCount", SettingValue::Bool(false));
   h.set_setting("hideMessageRequestsCount", SettingValue::Bool(false));
   h.set_setting("hidePremiumOffersCount", SettingValue::Bool(false));
   assert!(h.host().v1.css.is_none());
   assert!(h.host().ui_targets.is_empty());

   // Re-enabling nitro offers restores only nitro targets.
   h.set_setting("hidePremiumOffersCount", SettingValue::Bool(true));
   assert!(h.host().v1.css.as_deref().unwrap().contains("___nitro"));
   assert_eq!(h.host().ui_targets.len(), 4);

   h.disable();
   assert!(h.host().v1.css.is_none());
   assert!(h.host().ui_targets.is_empty());
}
