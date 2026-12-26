//! Unit tests for `sortFriendRequests`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   CxV2,
   GatewayEvent,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   NarratorUtterance,
   PluginV2,
   SettingKind,
   SettingReader,
   SettingValue,
   StoreQuery,
   StoreSnapshotEntry,
   ThemeToken,
   UiBadge,
   UiElement,
   UiInsert,
   UiLeafElement,
   UiMenuItem,
   UiNodeSnapshot,
   UiOp,
   UiPanelItem,
   UiTarget,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};

use crate::{
   FRIEND_SORT_DESC,
   MAX_RELATIONSHIPS,
   POLICY_SORT_FRIEND_REQUESTS,
   SortFriendRequestsPlugin,
   format_since_chip,
};

const ALICE: &str = "100000000000000001";
const BOB: &str = "100000000000000002";
const CAROL: &str = "100000000000000003";

fn gw_ev(name: &str, payload: &str) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_owned(),
      current_user_id: None,
   }
}

/// The row of a person on the Friends page of Discord 2.0.102043.
fn friend_row(user_id: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      id_number: user_id.parse().ok(),
      child_count: 7,
      ..row_node("friend")
   }
}

fn row_node(anchor: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some(anchor.to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

#[test]
fn manifest_matches_catalog_and_grants() {
   let m = SortFriendRequestsPlugin::manifest_v2();
   assert_eq!(m.base.id, "sortFriendRequests");
   assert_eq!(m.base.name, "SortFriendRequests");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Friends", "Organisation"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert_eq!(m.base.needs, vec![Grant::Gateway]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ClientPolicy,
      GrantV2::DiscordStoreRead,
      GrantV2::UiTapLayout
   ]);
   assert_eq!(m.gateway_events, vec![
      "READY",
      "RELATIONSHIP_ADD",
      "RELATIONSHIP_UPDATE",
      "RELATIONSHIP_REMOVE"
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::GATEWAY_EVENT
         .union(ImplementedHooks::UI_LAYOUT)
         .union(ImplementedHooks::ASYNC_CALLBACKS)
   );
   assert_eq!(POLICY_SORT_FRIEND_REQUESTS, 1 << 9);
   assert_eq!(m.base.settings.len(), 1);
   let s = &m.base.settings[0];
   assert_eq!(s.key, "showDates");
   assert_eq!(s.label, "Show Dates");
   assert_eq!(
      s.description,
      "Show the day each incoming friend request arrived"
   );
   assert!(!s.requires_restart);
   assert_eq!(s.kind, SettingKind::Bool(true));
}

#[test]
fn since_chip_formatting_validates_dates_and_leap_years() {
   assert_eq!(
      format_since_chip("2026-05-14T12:34:56.000Z").as_deref(),
      Some("May 14, 2026")
   );
   assert_eq!(
      format_since_chip("2024-02-29T00:00:00Z").as_deref(),
      Some("Feb 29, 2024")
   );
   assert_eq!(format_since_chip("2025-02-29T00:00:00Z"), None);
   assert_eq!(format_since_chip("2026-13-01T00:00:00Z"), None);
   assert_eq!(format_since_chip("not-a-date"), None);
}

#[test]
fn policy_ready_cache_store_fallback_and_disable() {
   let mut host = MockHostV2::for_plugin::<SortFriendRequestsPlugin>();
   host.v1.set_bool("showDates", false);
   let mut h = TestHarnessV2::<SortFriendRequestsPlugin>::with_host(host);
   h.enable().unwrap();
   assert_eq!(
      h.host().wave3_client_policy,
      Some((POLICY_SORT_FRIEND_REQUESTS, None, Some(FRIEND_SORT_DESC)))
   );
   // Without the dates no elements are asked for.
   assert!(h.host().ui_targets.is_empty());

   // READY caches incoming pending requests (type 3) only.
   let ready = format!(
      r#"{{"relationships":[
            {{"id":"{ALICE}","type":3,"since":"2026-05-14T10:00:00Z"}},
            {{"id":"{BOB}","type":1,"since":"2025-01-01T00:00:00Z"}}
        ]}}"#
   );
   h.dispatch_gateway(&gw_ev("READY", &ready));
   assert_eq!(h.plugin().cached_date(ALICE), Some("May 14, 2026"));
   assert_eq!(h.plugin().cached_date(BOB), None);

   // Turning showDates on live registers the rows.
   h.set_setting("showDates", SettingValue::Bool(true));
   assert_eq!(h.host().ui_targets.len(), 2);

   // Cached row emits formatted date chip immediately.
   let ops = h.dispatch_ui(&friend_row(ALICE));
   assert_eq!(ops.len(), 1);
   let UiOp::InsertElement(UiInsert {
      index: 4,
      element: UiElement::Leaf(UiLeafElement::Text(spec)),
   }) = &ops[0]
   else {
      panic!("expected the date before the buttons, {ops:?}");
   };
   assert_eq!(spec.text, "May 14, 2026");
   assert_eq!(
      h.dispatch_ui(&row_node(&format!("fsb-request-row-{ALICE}")))
         .len(),
      1
   );

   // Uncached row triggers StoreQuery::Relationship once.
   let ops_missing = h.dispatch_ui(&friend_row(CAROL));
   assert!(ops_missing.is_empty());
   assert_eq!(h.host().store_reads.len(), 1);
   let (req_id, queries) = &h.host().store_reads[0];
   assert_eq!(queries, &[StoreQuery::Relationship(CAROL.to_owned())]);
   let req_id = *req_id;

   // Duplicate render while in flight does not spam store_read.
   let _ = h.dispatch_ui(&friend_row(CAROL));
   assert_eq!(h.host().store_reads.len(), 1);

   let snap = format!(r#"{{"user_id":"{CAROL}","kind":3,"since":"2026-01-09T05:00:00Z"}}"#);
   h.dispatch_store_response(
      req_id,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(snap),
      }]),
   );
   assert_eq!(h.plugin().cached_date(CAROL), Some("Jan 9, 2026"));

   let ops_carol = h.dispatch_ui(&friend_row(CAROL));
   assert_eq!(ops_carol.len(), 1);

   // RELATIONSHIP_REMOVE drops cached entry.
   h.dispatch_gateway(&gw_ev(
      "RELATIONSHIP_REMOVE",
      &format!(r#"{{"id":"{ALICE}"}}"#),
   ));
   assert_eq!(h.plugin().cached_date(ALICE), None);

   // Turning showDates off clears UI targets.
   h.set_setting("showDates", SettingValue::Bool(false));
   assert!(h.host().ui_targets.is_empty());

   h.disable();
   assert!(!h.plugin().is_active());
   assert_eq!(h.plugin().cached_count(), 0);
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn enable_rolls_back_policy_when_ui_tap_grant_missing() {
   let host = MockHostV2::new([Grant::Gateway], [GrantV2::ClientPolicy]);
   let mut h = TestHarnessV2::<SortFriendRequestsPlugin>::with_host(host);
   assert!(h.enable().is_err());
   assert!(!h.plugin().is_active());
   assert_eq!(h.host().wave3_client_policy, Some((0, None, None)));
}

#[test]
fn ready_handles_null_field_null_elements_and_numeric_or_invalid_ids() {
   let mut h = TestHarnessV2::<SortFriendRequestsPlugin>::new();
   h.enable().unwrap();

   let with_nulls = format!(
      r#"{{"relationships":[
            null,
            {{"id":{ALICE},"type":3,"since":"2026-05-14T10:00:00Z"}},
            null,
            {{"id":123,"type":3,"since":"2026-05-14T10:00:00Z"}},
            {{"id":-5,"type":3,"since":"2026-05-14T10:00:00Z"}},
            {{"id":true,"type":3,"since":"2026-05-14T10:00:00Z"}},
            {{"id":[1,2],"type":3,"since":"2026-05-14T10:00:00Z"}},
            {{"id":{{"nested":[1]}},"type":3,"since":"2026-05-14T10:00:00Z"}},
            {{"id":"not-a-snowflake","type":3,"since":"2026-05-14T10:00:00Z"}},
            {{"id":" {BOB} ","type":3,"since":"2026-06-01T00:00:00Z"}}
        ]}}"#
   );
   h.dispatch_gateway(&gw_ev("READY", &with_nulls));
   assert_eq!(h.plugin().cached_count(), 2);
   assert_eq!(h.plugin().cached_date(ALICE), Some("May 14, 2026"));
   assert_eq!(h.plugin().cached_date(BOB), Some("Jun 1, 2026"));

   // Numeric u64 ID works for removal too.
   h.dispatch_gateway(&gw_ev(
      "RELATIONSHIP_REMOVE",
      &format!(r#"{{"id":{ALICE}}}"#),
   ));
   assert_eq!(h.plugin().cached_date(ALICE), None);
   assert_eq!(h.plugin().cached_count(), 1);

   // "relationships": null succeeds cleanly and clears stale cache.
   h.dispatch_gateway(&gw_ev("READY", r#"{"relationships":null}"#));
   assert_eq!(h.plugin().cached_count(), 0);
}

#[test]
fn ready_bounds_retained_and_scanned_relationships() {
   let mut h = TestHarnessV2::<SortFriendRequestsPlugin>::new();
   h.enable().unwrap();

   // 2200 valid incoming requests (> 2000): retains MAX_RELATIONSHIPS and
   // drains excess.
   let mut items = Vec::with_capacity(2200);
   for i in 0..2200u64 {
      let id = 100_000_000_000_000_000u64 + i;
      items.push(format!(
         r#"{{"id":"{id}","type":3,"since":"2026-05-14T10:00:00Z"}}"#
      ));
   }
   let ready = format!(r#"{{"relationships":[{}]}}"#, items.join(","));
   h.dispatch_gateway(&gw_ev("READY", &ready));
   assert_eq!(h.plugin().cached_count(), MAX_RELATIONSHIPS);
   assert_eq!(
      h.plugin().cached_date("100000000000000000"),
      Some("May 14, 2026")
   );
   assert_eq!(h.plugin().cached_date("100000000000002199"), None);

   // 2500 non-pending friends followed by 1 pending request: still found within
   // 16_384 scan cap.
   let mut friends = Vec::with_capacity(2501);
   for i in 0..2500u64 {
      let id = 200_000_000_000_000_000u64 + i;
      friends.push(format!(
         r#"{{"id":"{id}","type":1,"since":"2025-01-01T00:00:00Z"}}"#
      ));
   }
   friends.push(format!(
      r#"{{"id":"{CAROL}","type":3,"since":"2026-07-04T00:00:00Z"}}"#
   ));
   let ready_friends = format!(r#"{{"relationships":[{}]}}"#, friends.join(","));
   h.dispatch_gateway(&gw_ev("READY", &ready_friends));
   assert_eq!(h.plugin().cached_count(), 1);
   assert_eq!(h.plugin().cached_date(CAROL), Some("Jul 4, 2026"));

   // 16_384 non-pending entries followed by 1 pending request: stops scanning
   // and drains remainder.
   let mut overflow = String::with_capacity(16_385 * 56);
   overflow.push_str(r#"{"relationships":["#);
   for i in 0..16_384u64 {
      if i > 0 {
         overflow.push(',');
      }
      overflow.push_str(r#"{"id":"300000000000000001","type":1}"#);
   }
   overflow.push_str(&format!(
      r#",{{"id":"{ALICE}","type":3,"since":"2026-08-01T00:00:00Z"}}"#,
   ));
   overflow.push_str("]}");
   h.dispatch_gateway(&gw_ev("READY", &overflow));
   assert_eq!(h.plugin().cached_count(), 0);
   assert_eq!(h.plugin().cached_date(ALICE), None);
}

#[test]
fn friends_have_the_same_row_and_get_no_date() {
   let mut h = TestHarnessV2::<SortFriendRequestsPlugin>::new();
   h.enable().unwrap();
   assert!(h.dispatch_ui(&friend_row(BOB)).is_empty());
   let (request, _) = h.host().store_reads[0].clone();
   let friend = format!(r#"{{"user_id":"{BOB}","kind":1,"since":"2025-01-01T00:00:00Z"}}"#);
   h.dispatch_store_response(
      request,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(friend),
      }]),
   );
   assert!(h.dispatch_ui(&friend_row(BOB)).is_empty());
   assert_eq!(h.host().store_reads.len(), 1);
}

#[derive(Default)]
struct RateLimitedHost {
   limit_store: bool,
   store_reads: Vec<(u64, Vec<StoreQuery>)>,
   next_id:     u64,
}

impl SettingReader for RateLimitedHost {
   fn get_bool(&self, _: &str) -> Option<bool> {
      None
   }
   fn get_string(&self, _: &str) -> Option<String> {
      None
   }
   fn get_number(&self, _: &str) -> Option<f64> {
      None
   }
}

impl HostApi for RateLimitedHost {
   fn log(&mut self, _: LogLevel, _: &str) {}
   fn now_ms(&mut self) -> Result<u64, HostError> {
      Ok(0)
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      Ok(0)
   }
   fn store_get(&mut self, _: &str) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn store_set(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_remove(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn is_own_account(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn is_foreign_user(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn emit_local_notice(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_call_idle_policy(&mut self, _: bool, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn set_notification_volume_scale(&mut self, _: Option<f32>) -> Result<(), HostError> {
      Ok(())
   }
   fn set_volume_boost(&mut self, _: Option<f64>) -> Result<(), HostError> {
      Ok(())
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      Ok(None)
   }
   fn request_streamer_mode(&mut self, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_speak(&mut self, _: &NarratorUtterance) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn show_toast(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_badge(&mut self, _: &UiBadge) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_badge(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_panel_item(&mut self, _: &UiPanelItem) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_panel_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn register_menu_item(&mut self, _: &UiMenuItem) -> Result<(), HostError> {
      Ok(())
   }
   fn unregister_menu_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_css(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn set_semantic_tokens(&mut self, _: &[ThemeToken]) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      Ok(())
   }
}

impl HostApiV2 for RateLimitedHost {
   fn set_wave3_client_policy(
      &mut self,
      _: u32,
      _: Option<u32>,
      _: Option<u8>,
   ) -> Result<(), HostError> {
      Ok(())
   }
   fn set_ui_targets(&mut self, _: &[UiTarget]) -> Result<(), HostError> {
      Ok(())
   }
   fn store_read(&mut self, queries: &[StoreQuery]) -> Result<u64, HostError> {
      if self.limit_store {
         return Err(HostError::LimitExceeded);
      }
      self.next_id += 1;
      self.store_reads.push((self.next_id, queries.to_vec()));
      Ok(self.next_id)
   }
}

#[test]
fn skips_store_reads_for_known_friends_invalid_ids_and_retries_rate_limit() {
   let mut h = TestHarnessV2::<SortFriendRequestsPlugin>::new();
   h.enable().unwrap();

   // 600 accepted friends (> MAX_QUERIED_MISSING = 512) + 1 blocked + 1
   // pending.
   let mut items = Vec::with_capacity(602);
   for i in 0..600u64 {
      let id = 200_000_000_000_000_000u64 + i;
      items.push(format!(r#"{{"id":"{id}","type":1}}"#));
   }
   items.push(format!(r#"{{"id":"{BOB}","type":2}}"#));
   items.push(format!(
      r#"{{"id":"{ALICE}","type":3,"since":"2026-05-14T10:00:00Z"}}"#
   ));
   h.dispatch_gateway(&gw_ev(
      "READY",
      &format!(r#"{{"relationships":[{}]}}"#, items.join(",")),
   ));

   // Scrolling through all 600 friends and the blocked user issues zero store
   // reads.
   for i in 0..600u64 {
      let id = (200_000_000_000_000_000u64 + i).to_string();
      assert!(h.dispatch_ui(&friend_row(&id)).is_empty());
   }
   assert!(h.dispatch_ui(&friend_row(BOB)).is_empty());
   assert!(h.host().store_reads.is_empty());

   // Accepting ALICE's request marks her as non-pending without re-querying.
   h.dispatch_gateway(&gw_ev(
      "RELATIONSHIP_UPDATE",
      &format!(r#"{{"id":"{ALICE}","type":1}}"#),
   ));
   assert!(h.dispatch_ui(&friend_row(ALICE)).is_empty());
   assert!(h.host().store_reads.is_empty());

   // Invalid non-snowflake friend row IDs are ignored.
   for bad in [Some(0), Some(42)] {
      let mut bad_row = row_node("friend");
      bad_row.id_number = bad;
      assert!(h.dispatch_ui(&bad_row).is_empty());
   }
   assert!(h.host().store_reads.is_empty());

   // Async LimitExceeded on an unknown row does not permanently suppress
   // retries.
   assert!(h.dispatch_ui(&friend_row(CAROL)).is_empty());
   assert_eq!(h.host().store_reads.len(), 1);
   let req1 = h.host().store_reads[0].0;
   h.dispatch_store_response(req1, Err(HostError::LimitExceeded));
   assert!(h.dispatch_ui(&friend_row(CAROL)).is_empty());
   assert_eq!(h.host().store_reads.len(), 2);

   // Sync LimitExceeded from store_read also allows retrying on the next frame.
   let mut host = RateLimitedHost {
      limit_store: true,
      ..Default::default()
   };
   let mut p = SortFriendRequestsPlugin::default();
   p.enable_v2(&mut CxV2::new(&mut host)).unwrap();
   assert!(
      p.on_ui(&mut CxV2::new(&mut host), &friend_row(CAROL))
         .is_empty()
   );
   assert!(host.store_reads.is_empty());

   host.limit_store = false;
   assert!(
      p.on_ui(&mut CxV2::new(&mut host), &friend_row(CAROL))
         .is_empty()
   );
   assert_eq!(host.store_reads.len(), 1);
   let (req, _) = host.store_reads[0].clone();
   let snap = format!(r#"{{"user_id":"{CAROL}","kind":3,"since":"2026-01-09T05:00:00Z"}}"#);
   p.on_store_response(
      &mut CxV2::new(&mut host),
      req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(snap),
      }]),
   );
   assert_eq!(
      p.on_ui(&mut CxV2::new(&mut host), &friend_row(CAROL)).len(),
      1
   );
}
