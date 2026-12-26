//! Unit tests for `ReadAllNotificationsButton`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   HostError,
   ImplementedHooks,
   StoreQuery,
   StoreSnapshotEntry,
   ToastKind,
   UiActionEvent,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use crate::{
   ACTION_READ_ALL,
   MAX_MARK_GUILDS_CHUNK,
   ReadAllNotificationsButton,
   decode::{
      MAX_GUILD_LIST_IDS,
      parse_guild_id_list,
   },
};

fn make_node(matched_target_idx: u16) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle: 1,
      matched_target_idx,
      id_name: Some("rail".to_owned()),
      id_number: None,
      automation_id: None,
      label: None,
      child_count: 1,
      background_rgba: None,
      view_id: Some(7),
      nearest_id: Some("rail".to_owned()),
      ancestors: Vec::new(),
   }
}

fn guild_id(idx: u64) -> String {
   format!("{}", 100_000_000_000_000_000u64 + idx)
}

#[test]
fn manifest_matches_catalog_exactly() {
   let m = ReadAllNotificationsButton::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "readAllNotificationsButton");
   assert_eq!(m.base.name, "ReadAllNotificationsButton");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Notifications", "Shortcuts"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![Grant::Notifications, Grant::UiSurface]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::UiTapLayout,
      GrantV2::DiscordStoreRead,
      GrantV2::ReadStateActions,
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::UI_LAYOUT | ImplementedHooks::UI_ACTION | ImplementedHooks::ASYNC_CALLBACKS
   );
}

#[test]
fn puts_a_check_mark_on_top_of_the_rail_only_while_it_is_on() {
   let mut h = TestHarnessV2::<ReadAllNotificationsButton>::new();
   assert!(h.dispatch_ui(&make_node(0)).is_empty());

   h.enable().unwrap();
   assert_eq!(h.host().ui_targets, vec![UiTarget::Leaf(UiLeafTarget::Id(
      "rail".to_owned()
   ))]);
   assert!(h.dispatch_ui(&make_node(1)).is_empty());
   // Home has no room, the button would push its icon out of the window.
   let mut home = make_node(0);
   home.id_name = Some("rail-home".to_owned());
   assert!(h.dispatch_ui(&home).is_empty());

   let ops = h.dispatch_ui(&make_node(0));
   let [UiOp::InsertElement(insert)] = &ops[..] else {
      panic!("unexpected ui ops: {ops:?}");
   };
   assert_eq!(insert.index, 0);
   let UiElement::Row(row) = &insert.element else {
      panic!("unexpected element: {:?}", insert.element);
   };
   let [UiLeafElement::Text(left), UiLeafElement::IconButton(button)] = &row.children[..] else {
      panic!("unexpected children: {:?}", row.children);
   };
   assert!(left.text.is_empty());
   // As much room on the left as on the right.
   assert_eq!(row.gap_px, Some(22.0));
   assert_eq!(button.action_id, ACTION_READ_ALL);
   assert_eq!(button.icon_name, "CheckmarkSmall");
   assert_eq!(button.tooltip.as_deref(), Some("Mark all servers as read"));

   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(h.dispatch_ui(&make_node(0)).is_empty());
}

#[test]
fn clicks_read_guild_list_chunks_over_256_and_toasts_count() {
   let mut h = TestHarnessV2::<ReadAllNotificationsButton>::new();
   h.enable().unwrap();

   h.dispatch_ui_action(&UiActionEvent {
      action_id:    ACTION_READ_ALL.to_owned(),
      target_id:    None,
      payload_json: None,
   });
   assert!(h.plugin().has_pending_request());
   assert_eq!(h.host().store_reads.len(), 1);
   let (req_id, queries) = &h.host().store_reads[0];
   let req_id = *req_id;
   assert_eq!(queries, &vec![StoreQuery::GuildList]);

   // Second click while in-flight is ignored.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    ACTION_READ_ALL.to_owned(),
      target_id:    None,
      payload_json: None,
   });
   assert_eq!(h.host().store_reads.len(), 1);

   // 300 unique valid guild IDs split cleanly into [256, 44].
   let ids: Vec<String> = (1..=300u64).map(guild_id).collect();
   let json = serde_json::to_string(&ids).unwrap();
   h.dispatch_store_response(
      req_id,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(json),
      }]),
   );
   assert!(!h.plugin().has_pending_request());
   assert_eq!(h.host().marked_guilds_read.len(), 2);
   assert_eq!(h.host().marked_guilds_read[0].len(), MAX_MARK_GUILDS_CHUNK);
   assert_eq!(h.host().marked_guilds_read[1].len(), 44);
   assert_eq!(
      h.host().typed_toasts.last(),
      Some(&("Marked 300 servers as read".to_owned(), ToastKind::Success))
   );
}

#[test]
fn streaming_guild_list_decoder_dedupes_validates_and_bounds() {
   let mut mixed: Vec<serde_json::Value> = vec![
      serde_json::json!(guild_id(1)),
      serde_json::json!(guild_id(1)),
      serde_json::json!("not-a-snowflake"),
      serde_json::json!(0),
      serde_json::json!(12345),
      serde_json::json!({"nested": [1, 2, 3]}),
      serde_json::json!(null),
      serde_json::json!(100_000_000_000_000_002u64),
   ];
   for i in 10..600u64 {
      mixed.push(serde_json::json!(guild_id(i)));
   }
   let parsed = parse_guild_id_list(&serde_json::to_string(&mixed).unwrap());
   assert_eq!(parsed.len(), MAX_GUILD_LIST_IDS);
   assert_eq!(parsed[0], guild_id(1));
   assert_eq!(parsed[1], guild_id(2));
}

#[test]
fn handles_empty_list_store_error_missing_grant_and_disable_cancel() {
   let mut h = TestHarnessV2::<ReadAllNotificationsButton>::new();
   h.enable().unwrap();

   // Empty guild list.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    ACTION_READ_ALL.to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let req1 = h.host().store_reads[0].0;
   h.dispatch_store_response(
      req1,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some("[]".to_owned()),
      }]),
   );
   assert!(h.host().marked_guilds_read.is_empty());
   assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Info);

   // Store error.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    ACTION_READ_ALL.to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let req2 = h.host().store_reads[1].0;
   h.dispatch_store_response(req2, Err(HostError::Unavailable));
   assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Failure);

   // Disable cancels pending request.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    ACTION_READ_ALL.to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let req3 = h.host().store_reads[2].0;
   h.disable();
   assert!(h.host().cancelled_requests.contains(&req3));

   // Missing ReadStateActions grant surfaces failure toast instead of
   // panicking.
   let mut restricted = TestHarnessV2::<ReadAllNotificationsButton>::with_host(MockHostV2::new(
      [Grant::Notifications, Grant::UiSurface],
      [GrantV2::UiTapLayout, GrantV2::DiscordStoreRead],
   ));
   restricted.enable().unwrap();
   restricted.dispatch_ui_action(&UiActionEvent {
      action_id:    ACTION_READ_ALL.to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let req4 = restricted.host().store_reads[0].0;
   restricted.dispatch_store_response(
      req4,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(format!("[\"{}\"]", guild_id(9))),
      }]),
   );
   assert_eq!(
      restricted.host().typed_toasts.last().unwrap().1,
      ToastKind::Failure
   );
}
