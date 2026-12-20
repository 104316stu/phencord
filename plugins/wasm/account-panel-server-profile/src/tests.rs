//! Unit tests for `accountPanelServerProfile` anchor binding,
//! `visible_channel` -> `StoreQuery::Channel` guild resolution, owner-gated
//! open-profile dispatch, right/left click prioritization, and bounded parsing.

#![forbid(unsafe_code)]

use phencord_sdk::{
   DispatchPhase,
   MenuKind,
   MenuTarget,
   MouseButton,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   ToastKind,
   UiLeafTarget,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use super::*;

const SELF_UID: &str = "111111111111111111";
const OTHER_UID: &str = "222222222222222222";
const CH_ID: &str = "333333333333333333";
const GUILD_ID: &str = "444444444444444444";

fn snap_for(id: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some(id.to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            Some(1),
      nearest_id:         Some(id.to_owned()),
      ancestors:          Vec::new(),
   }
}

fn mouse_ev(action_id: &str, button: MouseButton, target: &str) -> UiMouseEvent {
   UiMouseEvent {
      action_id: action_id.to_owned(),
      target_id: Some(target.to_owned()),
      button,
      phase: DispatchPhase::Capture,
      shift: false,
      ctrl: false,
      alt: false,
      meta: false,
      payload_json: None,
      clicks: 1,
   }
}

fn user_menu(user_id: Option<&str>, guild_id: Option<&str>) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::User,
      guild_id:   guild_id.map(str::to_owned),
      channel_id: None,
      message_id: None,
      user_id:    user_id.map(str::to_owned),
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

#[test]
fn targets_all_three_verified_anchors_and_handles_default_right_click_flow() {
   let mut host = MockHostV2::for_plugin::<AccountPanelServerProfile>();
   host.v1.current_user_id = Some(SELF_UID.to_owned());
   let mut h = TestHarnessV2::<AccountPanelServerProfile>::with_host(host);
   h.enable().expect("enable");

   assert_eq!(h.host().ui_targets, vec![
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
         ANCHOR_ACCOUNT_TRIGGER.to_owned()
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
         ANCHOR_ACCOUNT_TARGET.to_owned()
      )),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation(ANCHOR_ACCOUNT_ROW.to_owned())),
   ]);
   assert_eq!(h.host().menu_contributors, vec![MenuKind::User]);

   for anchor in [
      ANCHOR_ACCOUNT_TRIGGER,
      ANCHOR_ACCOUNT_TARGET,
      ANCHOR_ACCOUNT_ROW,
   ] {
      let ops = h.dispatch_ui(&snap_for(anchor));
      assert_eq!(ops.len(), 1, "default mode attaches right-click only");
      let UiOp::AttachMouseDown(b) = &ops[0] else {
         panic!("expected AttachMouseDown");
      };
      assert_eq!(b.action_id, ACTION_ALT_CLICK);
      assert_eq!(b.button, MouseButton::Right);
      assert_eq!(b.phase, DispatchPhase::Capture);
      assert_eq!(b.target_id.as_deref(), Some(anchor));
   }

   // Right-click triggers request_visible_channel -> StoreQuery::Channel ->
   // openProfile with resolved guildId.
   let verdict = h.dispatch_ui_mouse_action(&mouse_ev(
      ACTION_ALT_CLICK,
      MouseButton::Right,
      ANCHOR_ACCOUNT_ROW,
   ));
   assert!(verdict.stop_propagation);
   let req_id = h.host().next_req_id;
   h.dispatch_visible_channel(req_id, Some(CH_ID));
   let store_req_id = h.host().next_req_id;
   assert!(
      h.host()
         .store_reads
         .last()
         .is_some_and(|(_, batch)| batch.as_slice() == [StoreQuery::Channel(CH_ID.to_owned())])
   );
   h.dispatch_store_response(
      store_req_id,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!(r#"{{"id":"{CH_ID}","guild_id":"{GUILD_ID}"}}"#)),
      }]),
   );
   assert_eq!(h.plugin().active_guild_id(), Some(GUILD_ID));
   assert_eq!(h.plugin().last_mode(), ProfileMode::Server);
   assert_eq!(
      h.host()
         .panel_snapshots
         .get(OPEN_PROFILE_PANEL_ID)
         .map(String::as_str),
      Some(format!(r#"{{"userId":"{SELF_UID}","guildId":"{GUILD_ID}"}}"#).as_str())
   );

   // Context menu hides items for other users and shows View Server Profile for
   // self when a guild is known.
   assert!(
      h.dispatch_build_menu_items(&user_menu(Some(OTHER_UID), Some(GUILD_ID)))
         .is_empty()
   );
   let self_items = h.dispatch_build_menu_items(&user_menu(Some(SELF_UID), Some(GUILD_ID)));
   assert_eq!(self_items.len(), 1);
   assert_eq!(self_items[0].item_id, ITEM_VIEW_SERVER_PROFILE);

   h.disable();
   assert!(!h.plugin().is_enabled());
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().menu_contributors.is_empty());
}

#[test]
fn prioritize_mode_swaps_left_server_and_right_main_clicks() {
   let mut host = MockHostV2::for_plugin::<AccountPanelServerProfile>();
   host.v1.current_user_id = Some(SELF_UID.to_owned());
   host.v1.settings.insert(
      "prioritizeServerProfile".to_owned(),
      SettingValue::Bool(true),
   );
   let mut h = TestHarnessV2::<AccountPanelServerProfile>::with_host(host);
   h.enable().expect("enable");

   let ops = h.dispatch_ui(&snap_for(ANCHOR_ACCOUNT_TARGET));
   assert_eq!(ops.len(), 2);
   assert!(matches!(&ops[0], UiOp::AttachMouseDown(b) if b.button == MouseButton::Right));
   assert!(matches!(&ops[1], UiOp::AttachMouseDown(b) if b.button == MouseButton::Left));

   // Right-click in prioritize mode immediately opens Main Profile (guildId:
   // null).
   let right_verdict = h.dispatch_ui_mouse_action(&mouse_ev(
      ACTION_ALT_CLICK,
      MouseButton::Right,
      ANCHOR_ACCOUNT_TARGET,
   ));
   assert!(right_verdict.stop_propagation);
   assert_eq!(h.plugin().last_mode(), ProfileMode::Main);
   assert_eq!(
      h.host()
         .panel_snapshots
         .get(OPEN_PROFILE_PANEL_ID)
         .map(String::as_str),
      Some(format!(r#"{{"userId":"{SELF_UID}","guildId":null}}"#).as_str())
   );

   // Left-click in prioritize mode queries visible channel; DM channel (`None`)
   // falls back cleanly to Main Profile with an informational toast.
   let left_verdict = h.dispatch_ui_mouse_action(&mouse_ev(
      ACTION_PRIMARY_CLICK,
      MouseButton::Left,
      ANCHOR_ACCOUNT_TARGET,
   ));
   assert!(left_verdict.stop_propagation);
   let req_id = h.host().next_req_id;
   h.dispatch_visible_channel(req_id, None);
   assert!(
      h.host()
         .typed_toasts
         .iter()
         .any(|(msg, kind)| msg.contains("No active server") && *kind == ToastKind::Info)
   );

   let items = h.dispatch_build_menu_items(&user_menu(Some(SELF_UID), Some(GUILD_ID)));
   assert_eq!(items.len(), 2);
   assert_eq!(items[0].item_id, ITEM_VIEW_SERVER_PROFILE);
   assert_eq!(items[1].item_id, ITEM_VIEW_MAIN_PROFILE);
}

#[test]
fn live_setting_toggle_dm_menu_fail_closed_and_rest_profile_self_filter() {
   use phencord_sdk::{
      RestInterceptClass,
      RestInterceptEvent,
      Verdict,
   };

   let mut host = MockHostV2::for_plugin::<AccountPanelServerProfile>();
   host.v1.current_user_id = Some(SELF_UID.to_owned());
   let mut h = TestHarnessV2::<AccountPanelServerProfile>::with_host(host);
   h.enable().expect("enable");

   // Toggle prioritizeServerProfile live without restarting.
   assert_eq!(h.dispatch_ui(&snap_for(ANCHOR_ACCOUNT_ROW)).len(), 1);
   h.dispatch_setting_changed("prioritizeServerProfile", &SettingValue::Bool(true));
   assert_eq!(h.plugin().last_mode(), ProfileMode::Server);
   assert_eq!(h.dispatch_ui(&snap_for(ANCHOR_ACCOUNT_ROW)).len(), 2);
   assert_eq!(
      h.dispatch_build_menu_items(&user_menu(Some(SELF_UID), Some(GUILD_ID)))
         .len(),
      2
   );
   h.dispatch_setting_changed("prioritizeServerProfile", &SettingValue::Bool(false));
   assert_eq!(h.plugin().last_mode(), ProfileMode::Main);
   assert_eq!(h.dispatch_ui(&snap_for(ANCHOR_ACCOUNT_ROW)).len(), 1);
   assert_eq!(
      h.dispatch_build_menu_items(&user_menu(Some(SELF_UID), Some(GUILD_ID)))
         .len(),
      1
   );

   // Foreign UserProfile REST response must be ignored (neither cached nor
   // setting active_guild_id).
   let other_ev = RestInterceptEvent {
      class:       RestInterceptClass::UserProfile,
      method:      "GET".to_owned(),
      path:        format!("/users/{OTHER_UID}/profile"),
      status_code: 200,
      guild_id:    Some(GUILD_ID.to_owned()),
      channel_id:  None,
      body_json:   format!(
         r#"{{"user":{{"id":"{OTHER_UID}"}},"guild_member":{{"nick":"Other"}},"guild_member_profile":{{"guild_id":"{GUILD_ID}"}}}}"#
      ),
   };
   assert_eq!(h.dispatch_rest_intercept(&other_ev), Verdict::Pass);
   assert_eq!(h.plugin().cached_profile(GUILD_ID), None);
   assert_eq!(h.plugin().active_guild_id(), None);

   // Self UserProfile REST response is accepted and sets active_guild_id.
   let self_ev = RestInterceptEvent {
      path: format!("/users/{SELF_UID}/profile"),
      body_json: format!(
         r#"{{"user":{{"id":"{SELF_UID}"}},"guild_member":{{"nick":"Me"}},"guild_member_profile":{{"guild_id":"{GUILD_ID}"}}}}"#
      ),
      ..other_ev
   };
   assert_eq!(h.dispatch_rest_intercept(&self_ev), Verdict::Pass);
   assert_eq!(h.plugin().active_guild_id(), Some(GUILD_ID));
   assert_eq!(
      h.plugin()
         .cached_profile(GUILD_ID)
         .and_then(|p| p.nick.as_deref()),
      Some("Me")
   );

   // After visiting a server, a DM menu (`target.guild_id = None`) must not
   // show View Server Profile or reuse stale `active_guild_id`.
   assert!(
      h.dispatch_build_menu_items(&user_menu(Some(SELF_UID), None))
         .is_empty()
   );
   assert!(
      h.dispatch_build_menu_items(&user_menu(None, Some(GUILD_ID)))
         .is_empty()
   );
   let before_req = h.host().next_req_id;
   h.dispatch_menu_click(ITEM_VIEW_SERVER_PROFILE, &user_menu(Some(SELF_UID), None));
   assert!(h.host().next_req_id > before_req);

   // Unknown current_user_id fails closed in build_menu_items.
   let mut no_uid_host = MockHostV2::for_plugin::<AccountPanelServerProfile>();
   no_uid_host.v1.current_user_id = None;
   let mut h2 = TestHarnessV2::<AccountPanelServerProfile>::with_host(no_uid_host);
   h2.enable().expect("enable");
   assert!(
      h2.dispatch_build_menu_items(&user_menu(Some(SELF_UID), Some(GUILD_ID)))
         .is_empty()
   );
}

#[test]
fn channel_decoder_rejects_malformed_and_oversized_inputs() {
   assert_eq!(parse_store_channel_guild(""), None);
   assert_eq!(parse_store_channel_guild("not json"), None);
   assert_eq!(
      parse_store_channel_guild(&format!(r#"{{"id":"{CH_ID}","guild_id":null}}"#)),
      Some((CH_ID.to_owned(), None))
   );
   assert_eq!(
      parse_store_channel_guild(&format!(r#"{{"id":"{CH_ID}","guild_id":"{GUILD_ID}"}}"#)),
      Some((CH_ID.to_owned(), Some(GUILD_ID.to_owned())))
   );
   assert_eq!(
      parse_store_channel_guild(r#"{"id":"bad","guild_id":"444444444444444444"}"#),
      None
   );
   assert_eq!(
      parse_store_channel_guild(&" ".repeat(decode::MAX_STORE_JSON_BYTES + 1)),
      None
   );
}
