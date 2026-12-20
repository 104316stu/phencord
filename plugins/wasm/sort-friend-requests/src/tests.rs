//! Unit tests for `sortFriendRequests`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{
    GatewayEvent, Grant, GrantV2, ImplementedHooks, SettingKind, SettingValue,
    StoreQuery, StoreSnapshotEntry, UiElement, UiLeafElement, UiNodeSnapshot, UiOp,
};

use crate::{
    format_since_chip, SortFriendRequestsPlugin, FRIEND_SORT_DESC, MAX_RELATIONSHIPS,
    POLICY_SORT_FRIEND_REQUESTS,
};

const ALICE: &str = "100000000000000001";
const BOB: &str = "100000000000000002";
const CAROL: &str = "100000000000000003";

fn gw_ev(name: &str, payload: &str) -> GatewayEvent {
    GatewayEvent {
        name: name.to_owned(),
        payload_json: payload.to_owned(),
        current_user_id: None,
    }
}

fn row_node(anchor: &str) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some(anchor.to_owned()),
        id_number: None,
        automation_id: None,
        label: None,
        child_count: 0,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors: Vec::new(),
    }
}

#[test]
fn manifest_matches_catalog_and_grants() {
    let m = SortFriendRequestsPlugin::manifest_v2();
    assert_eq!(m.base.id, "sortFriendRequests");
    assert_eq!(m.base.name, "SortFriendRequests");
    assert_eq!(m.base.description, "Sorts friend requests by date of receipt");
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Friends", "Organisation"]);
    assert!(!m.base.default_enabled);
    assert!(m.base.requires_restart);
    assert_eq!(m.base.needs, vec![Grant::Gateway]);
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::ClientPolicy,
            GrantV2::DiscordStoreRead,
            GrantV2::UiTapLayout
        ]
    );
    assert_eq!(
        m.gateway_events,
        vec![
            "READY",
            "RELATIONSHIP_ADD",
            "RELATIONSHIP_UPDATE",
            "RELATIONSHIP_REMOVE"
        ]
    );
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
    assert_eq!(s.description, "Show dates on friend requests");
    assert!(s.requires_restart);
    assert_eq!(s.kind, SettingKind::Bool(false));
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
    let mut h = TestHarnessV2::<SortFriendRequestsPlugin>::new();
    h.enable().unwrap();
    assert_eq!(
        h.host().wave3_client_policy,
        Some((POLICY_SORT_FRIEND_REQUESTS, None, Some(FRIEND_SORT_DESC)))
    );
    // showDates defaults to false: zero UI targets registered.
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

    // Turning showDates on live registers fsb-request-row- target.
    h.set_setting("showDates", SettingValue::Bool(true));
    assert_eq!(h.host().ui_targets.len(), 1);

    // Cached row emits formatted date chip immediately.
    let ops = h.dispatch_ui(&row_node(&format!("fsb-request-row-{ALICE}")));
    assert_eq!(ops.len(), 1);
    let UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec))) = &ops[0] else {
        panic!("expected text chip");
    };
    assert_eq!(spec.text, "May 14, 2026");

    // Uncached row triggers StoreQuery::Relationship once.
    let ops_missing = h.dispatch_ui(&row_node(&format!("fsb-request-row-{CAROL}")));
    assert!(ops_missing.is_empty());
    assert_eq!(h.host().store_reads.len(), 1);
    let (req_id, queries) = &h.host().store_reads[0];
    assert_eq!(queries, &[StoreQuery::Relationship(CAROL.to_owned())]);
    let req_id = *req_id;

    // Duplicate render while in flight does not spam store_read.
    let _ = h.dispatch_ui(&row_node(&format!("fsb-request-row-{CAROL}")));
    assert_eq!(h.host().store_reads.len(), 1);

    let snap = format!(r#"{{"user_id":"{CAROL}","kind":3,"since":"2026-01-09T05:00:00Z"}}"#);
    h.dispatch_store_response(
        req_id,
        Ok(&[StoreSnapshotEntry {
            query_index: 0,
            found: true,
            snapshot_json: Some(snap),
        }]),
    );
    assert_eq!(h.plugin().cached_date(CAROL), Some("Jan 9, 2026"));

    let ops_carol = h.dispatch_ui(&row_node(&format!("fsb-request-row-{CAROL}")));
    assert_eq!(ops_carol.len(), 1);

    // RELATIONSHIP_REMOVE drops cached entry.
    h.dispatch_gateway(&gw_ev("RELATIONSHIP_REMOVE", &format!(r#"{{"id":"{ALICE}"}}"#)));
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
    h.dispatch_gateway(&gw_ev("RELATIONSHIP_REMOVE", &format!(r#"{{"id":{ALICE}}}"#)));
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

    // 2200 valid incoming requests (> 2000): retains MAX_RELATIONSHIPS and drains excess.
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

    // 2500 non-pending friends followed by 1 pending request: still found within 16_384 scan cap.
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

    // 16_384 non-pending entries followed by 1 pending request: stops scanning and drains remainder.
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
