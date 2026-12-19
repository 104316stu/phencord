//! Unit tests for `AccountPanelServerProfile`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   ABI_VERSION_V2,
   CxV2,
   DispatchPhase,
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   MouseButton,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   SettingKind,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   ToastKind,
   UiLeafTarget,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   Verdict,
   testing::MockHostV2,
};

use super::{
   ACTION_VIEW_SERVER_PROFILE,
   ACTION_VIEW_SERVER_PROFILE_LEFT,
   ANCHOR_ACCOUNT_TRIGGER,
   AccountPanelServerProfile,
   ITEM_VIEW_MAIN_PROFILE,
   ITEM_VIEW_SERVER_PROFILE,
   PANEL_ID,
   ProfileMode,
};

const GUILD_ID: &str = "111111111111111111";
const USER_ID: &str = "222222222222222222";

fn node(matched_target_idx: u16) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle: 1,
      matched_target_idx,
      id_name: Some(ANCHOR_ACCOUNT_TRIGGER.to_owned()),
      id_number: None,
      automation_id: Some(ANCHOR_ACCOUNT_TRIGGER.to_owned()),
      label: None,
      child_count: 0,
      background_rgba: None,
      view_id: Some(4),
      nearest_id: Some(ANCHOR_ACCOUNT_TRIGGER.to_owned()),
      ancestors: Vec::new(),
   }
}

fn mouse_ev(
   action_id: &str,
   button: MouseButton,
   phase: DispatchPhase,
   payload: Option<&str>,
) -> UiMouseEvent {
   UiMouseEvent {
      action_id: action_id.to_owned(),
      target_id: Some(ANCHOR_ACCOUNT_TRIGGER.to_owned()),
      button,
      phase,
      shift: false,
      ctrl: false,
      alt: false,
      meta: false,
      payload_json: payload.map(str::to_owned),
      clicks: 1,
   }
}

fn user_menu(guild_id: Option<&str>) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::User,
      guild_id:   guild_id.map(str::to_owned),
      channel_id: None,
      message_id: None,
      user_id:    Some(USER_ID.to_owned()),
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

#[test]
fn manifest_and_settings_match_catalog_exactly() {
   let m = AccountPanelServerProfile::manifest_v2();
   assert_eq!(m.base.abi_version, ABI_VERSION_V2);
   assert_eq!(m.base.id, "accountPanelServerProfile");
   assert_eq!(m.base.name, "AccountPanelServerProfile");
   assert_eq!(
      m.base.description,
      "Right click your account panel in the bottom left to view your profile in the current server"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Appearance", "Servers"]);
   assert!(!m.base.default_enabled);
   assert!(m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert_eq!(m.base.needs, vec![Grant::Notifications]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::UiTapMouse,
      GrantV2::ContextMenus,
      GrantV2::SettingsPanelSnapshot,
      GrantV2::DiscordStoreRead,
      GrantV2::DiscordRestIntercept,
   ]);
   assert!(m.gateway_events.is_empty());
   assert_eq!(
      m.hooks,
      ImplementedHooks::UI_LAYOUT
         | ImplementedHooks::UI_MOUSE
         | ImplementedHooks::MENU_CONTRIBUTOR
         | ImplementedHooks::ASYNC_CALLBACKS
   );

   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "prioritizeServerProfile");
   assert_eq!(s.label, "Prioritize Server Profile");
   assert_eq!(
      s.description,
      "Prioritize Server Profile when left clicking your account panel"
   );
   assert_eq!(s.kind, SettingKind::Bool(false));
   assert!(!s.requires_restart);
}

#[test]
fn enable_registers_single_anchor_and_rollback_clears_partial_state() {
   let mut host = MockHostV2::for_plugin::<AccountPanelServerProfile>();
   let mut plugin = AccountPanelServerProfile::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   assert!(plugin.is_enabled());
   assert_eq!(plugin.last_mode(), ProfileMode::Main);
   assert_eq!(host.ui_targets, vec![UiTarget::Leaf(
      UiLeafTarget::IdOrAutomation(ANCHOR_ACCOUNT_TRIGGER.to_owned())
   )]);
   assert_eq!(host.menu_contributors, vec![MenuKind::User]);
   assert_eq!(host.rest_intercept_subs, vec![
      RestInterceptClass::UserProfile
   ]);
   assert!(host.panel_snapshots.contains_key(PANEL_ID));

   plugin.disable_v2(&mut CxV2::new(&mut host));
   assert!(!plugin.is_enabled());
   assert!(host.ui_targets.is_empty());
   assert!(host.menu_contributors.is_empty());
   assert!(host.rest_intercept_subs.is_empty());
   assert!(!host.panel_snapshots.contains_key(PANEL_ID));

   // Missing DiscordRestIntercept rolls back UI targets and menu contributors.
   let mut partial = MockHostV2::new([Grant::Notifications], [
      GrantV2::UiTapLayout,
      GrantV2::ContextMenus,
   ]);
   assert!(plugin.enable_v2(&mut CxV2::new(&mut partial)).is_err());
   assert!(partial.ui_targets.is_empty());
   assert!(partial.menu_contributors.is_empty());
}

#[test]
fn on_ui_and_mouse_actions_respect_prioritize_setting() {
   let mut host = MockHostV2::for_plugin::<AccountPanelServerProfile>();
   let mut plugin = AccountPanelServerProfile::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   assert!(plugin.on_ui(&mut CxV2::new(&mut host), &node(1)).is_empty());
   let ops = plugin.on_ui(&mut CxV2::new(&mut host), &node(0));
   assert_eq!(ops.len(), 1);
   assert!(
      matches!(&ops[0], UiOp::AttachRightClick(b) if b.action_id == ACTION_VIEW_SERVER_PROFILE)
   );

   // Left-click is ignored while prioritizeServerProfile == false.
   plugin.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_ev(
         ACTION_VIEW_SERVER_PROFILE_LEFT,
         MouseButton::Left,
         DispatchPhase::Capture,
         Some(&format!(r#"{{"guild_id":"{GUILD_ID}"}}"#)),
      ),
   );
   assert!(host.store_reads.is_empty());

   // Enabling prioritizeServerProfile adds AttachClick and enables left-click
   // lookup.
   plugin.on_setting_changed_v2(
      &mut CxV2::new(&mut host),
      "prioritizeServerProfile",
      &SettingValue::Bool(true),
   );
   let ops_prio = plugin.on_ui(&mut CxV2::new(&mut host), &node(0));
   assert_eq!(ops_prio.len(), 2);
   assert!(matches!(
       &ops_prio[1],
       UiOp::AttachClick(b) if b.action_id == ACTION_VIEW_SERVER_PROFILE_LEFT
   ));

   let v = plugin.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_ev(
         ACTION_VIEW_SERVER_PROFILE_LEFT,
         MouseButton::Left,
         DispatchPhase::Capture,
         Some(&format!(r#"{{"guild_id":"{GUILD_ID}"}}"#)),
      ),
   );
   assert!(!v.stop_propagation);
   assert_eq!(plugin.active_guild_id(), Some(GUILD_ID));
   assert_eq!(plugin.last_mode(), ProfileMode::Server);
   assert_eq!(host.store_reads.len(), 1);
   let (req_id, queries) = &host.store_reads[0];
   assert_eq!(queries, &vec![StoreQuery::Guild(GUILD_ID.to_owned())]);

   let entry = StoreSnapshotEntry {
      query_index:   0,
      found:         true,
      snapshot_json: Some(format!(
         r#"{{"id":"{GUILD_ID}","name":"Phencord Lab","icon":"abc"}}"#
      )),
   };
   let rid = *req_id;
   plugin.on_store_response(&mut CxV2::new(&mut host), rid, Ok(&[entry]));
   let snap = host.panel_snapshots.get(PANEL_ID).expect("snapshot");
   assert!(snap.contains("Phencord Lab"));
   assert_eq!(
      host.typed_toasts.last().map(|(m, k)| (m.as_str(), *k)),
      Some(("Server profile ready: Phencord Lab", ToastKind::Success))
   );
}

#[test]
fn rest_intercept_and_menus_surface_guild_profile_cleanly() {
   let mut host = MockHostV2::for_plugin::<AccountPanelServerProfile>();
   host.v1.set_bool("prioritizeServerProfile", true);
   let mut plugin = AccountPanelServerProfile::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   let body = format!(
      r#"{{"user":{{"id":"{USER_ID}"}},"guild_member":{{"nick":"AerossSrv"}},"guild_member_profile":{{"guild_id":"{GUILD_ID}","bio":"Server bio","banner":"bn1"}}}}"#
   );
   let verdict = plugin.on_rest_intercept(&mut CxV2::new(&mut host), &RestInterceptEvent {
      class:       RestInterceptClass::UserProfile,
      status_code: 200,
      channel_id:  None,
      guild_id:    Some(GUILD_ID.to_owned()),
      body_json:   body,
   });
   assert_eq!(verdict, Verdict::Pass);
   let cached = plugin.cached_profile(GUILD_ID).expect("cached profile");
   assert_eq!(cached.nick.as_deref(), Some("AerossSrv"));
   assert_eq!(cached.bio.as_deref(), Some("Server bio"));
   assert_eq!(cached.banner.as_deref(), Some("bn1"));

   let menu = user_menu(Some(GUILD_ID));
   let items = plugin.build_menu_items(&mut CxV2::new(&mut host), &menu);
   let ids: Vec<&str> = items.iter().map(|i| i.item_id.as_str()).collect();
   assert_eq!(ids, vec![ITEM_VIEW_SERVER_PROFILE, ITEM_VIEW_MAIN_PROFILE]);

   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_VIEW_MAIN_PROFILE, &menu);
   assert_eq!(plugin.last_mode(), ProfileMode::Main);

   plugin.on_menu_click(&mut CxV2::new(&mut host), ITEM_VIEW_SERVER_PROFILE, &menu);
   assert_eq!(plugin.last_mode(), ProfileMode::Server);
   assert_eq!(host.store_reads.len(), 1);
}

#[test]
fn right_click_without_guild_falls_back_to_main_profile_toast() {
   let mut host = MockHostV2::for_plugin::<AccountPanelServerProfile>();
   let mut plugin = AccountPanelServerProfile::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   plugin.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_ev(
         ACTION_VIEW_SERVER_PROFILE,
         MouseButton::Right,
         DispatchPhase::Capture,
         None,
      ),
   );
   assert_eq!(plugin.last_mode(), ProfileMode::Main);
   assert_eq!(
      host.typed_toasts.last().map(|(m, k)| (m.as_str(), *k)),
      Some(("No active server; showing main profile", ToastKind::Info))
   );
}

#[test]
fn pending_request_eviction_and_oversized_payload_guards() {
   let mut host = MockHostV2::for_plugin::<AccountPanelServerProfile>();
   let mut plugin = AccountPanelServerProfile::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   // 10 requests with MAX_PENDING_REQUESTS == 8 cancels the oldest 2.
   for i in 0..10u64 {
      let gid = 111_111_111_111_111_111u64 + i;
      plugin.on_ui_mouse_action(
         &mut CxV2::new(&mut host),
         &mouse_ev(
            ACTION_VIEW_SERVER_PROFILE,
            MouseButton::Right,
            DispatchPhase::Capture,
            Some(&format!(r#"{{"guild_id":"{gid}"}}"#)),
         ),
      );
   }
   assert_eq!(host.store_reads.len(), 10);
   assert_eq!(host.cancelled_requests, vec![
      host.store_reads[0].0,
      host.store_reads[1].0
   ]);

   // Oversized REST intercept payload is ignored without mutating cache.
   let huge = format!(
      r#"{{"guild_member_profile":{{"guild_id":"{GUILD_ID}","bio":"{}"}}}}"#,
      "a".repeat(130 * 1024)
   );
   let v = plugin.on_rest_intercept(&mut CxV2::new(&mut host), &RestInterceptEvent {
      class:       RestInterceptClass::UserProfile,
      status_code: 200,
      channel_id:  None,
      guild_id:    Some(GUILD_ID.to_owned()),
      body_json:   huge,
   });
   assert_eq!(v, Verdict::Pass);
   assert!(plugin.cached_profile(GUILD_ID).is_none());

   // Invalid snowflake in mouse payload falls back to previous active guild.
   let prev = plugin.active_guild_id().map(str::to_owned);
   plugin.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_ev(
         ACTION_VIEW_SERVER_PROFILE,
         MouseButton::Right,
         DispatchPhase::Capture,
         Some(r#"{"guild_id":"not-a-snowflake"}"#),
      ),
   );
   assert_eq!(plugin.active_guild_id(), prev.as_deref());
}

#[test]
fn decoders_skip_seq_and_map_values_without_aborting_struct() {
   let guild = super::decode::parse_store_guild(&format!(
      r#"{{"id":"{GUILD_ID}","name":["x"],"icon":{{"nested":true}}}}"#
   ))
   .expect("guild parsed despite non-string fields");
   assert_eq!(guild.id, GUILD_ID);
   assert_eq!(guild.name, GUILD_ID);
   assert_eq!(guild.icon, None);

   let profile = super::decode::parse_user_profile_event(
        Some(GUILD_ID),
        &format!(
            r#"{{"guild_member":{{"nick":{{"bad":1}}}},"guild_member_profile":{{"guild_id":"{GUILD_ID}","bio":["x"]}}}}"#
        ),
    )
    .expect("profile parsed despite seq/map fields");
   assert_eq!(profile.guild_id, GUILD_ID);
   assert_eq!(profile.nick, None);
   assert_eq!(profile.bio, None);
}

#[test]
fn disable_cancels_inflight_store_reads_and_ignores_late_responses() {
   let mut host = MockHostV2::for_plugin::<AccountPanelServerProfile>();
   let mut plugin = AccountPanelServerProfile::default();
   plugin.enable_v2(&mut CxV2::new(&mut host)).expect("enable");

   plugin.on_ui_mouse_action(
      &mut CxV2::new(&mut host),
      &mouse_ev(
         ACTION_VIEW_SERVER_PROFILE,
         MouseButton::Right,
         DispatchPhase::Capture,
         Some(&format!(r#"{{"guild_id":"{GUILD_ID}"}}"#)),
      ),
   );
   let req_id = host.store_reads[0].0;
   plugin.disable_v2(&mut CxV2::new(&mut host));
   assert_eq!(host.cancelled_requests, vec![req_id]);
   assert!(plugin.cached_profile(GUILD_ID).is_none());

   let toast_count = host.typed_toasts.len();
   plugin.on_store_response(
      &mut CxV2::new(&mut host),
      req_id,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!(r#"{{"id":"{GUILD_ID}","name":"Late"}}"#)),
      }]),
   );
   assert_eq!(host.typed_toasts.len(), toast_count);
}
