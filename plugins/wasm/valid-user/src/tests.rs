//! Unit tests for `ValidUser` caching, LRU eviction, typed gateway parsing, and mention resolution.

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    GatewayEvent, Grant, GrantV2, ImplementedHooks, RestInterceptClass, RestInterceptEvent,
    RestResponse, RestRoute, StoreQuery, StoreSnapshotEntry, TextContext, TextRunSpan, UiColor,
    UiElement, UiLeafElement, UiNodeSnapshot, UiOp, UiTextOp, UiTextSnapshot, Verdict,
};
use serde_json::json;

use crate::{
    find_mentions, valid_user_targets, MentionKind, UserEntry, UserLruCache, ValidUser,
    MAX_USERS, NEGATIVE_TTL_MS,
};

const U1: &str = "100000000000000001";
const U2: &str = "100000000000000002";
const U3: &str = "100000000000000003";

fn msg_node(label: &str) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some("message-content-900000000000000001".to_owned()),
        id_number: None,
        automation_id: None,
        label: Some(label.to_owned()),
        child_count: 1,
        background_rgba: None,
        view_id: Some(1),
        nearest_id: None,
        ancestors: Vec::new(),
    }
}

fn mention_node(user_id: &str, label: &str) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 2,
        matched_target_idx: 1,
        id_name: Some(format!("mention-{user_id}")),
        id_number: None,
        automation_id: None,
        label: Some(label.to_owned()),
        child_count: 1,
        background_rgba: None,
        view_id: Some(1),
        nearest_id: None,
        ancestors: Vec::new(),
    }
}

#[test]
fn manifest_matches_catalog_and_only_uses_allowlisted_events() {
    let m = ValidUser::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "validUser");
    assert_eq!(m.base.name, "ValidUser");
    assert_eq!(
        m.base.description,
        "Fix mentions for unknown users showing up as '@unknown-user' (hover over a mention to fix it)"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Chat", "Utility"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert!(m.base.settings.is_empty());
    assert_eq!(
        m.base.needs,
        vec![Grant::Gateway, Grant::Time, Grant::UiSurface]
    );
    assert_eq!(
        m.needs_v2,
        vec![
            GrantV2::UiTapLayout,
            GrantV2::UiTapText,
            GrantV2::DiscordRestIntercept,
            GrantV2::DiscordStoreRead,
            GrantV2::DiscordRestRead,
        ]
    );
    assert_eq!(
        m.gateway_events,
        vec![
            "READY",
            "GUILD_CREATE",
            "GUILD_MEMBER_UPDATE",
            "GUILD_MEMBER_LIST_UPDATE",
            "MESSAGE_CREATE",
            "MESSAGE_UPDATE",
        ]
    );
    assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
    assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
    assert!(m.hooks.contains(ImplementedHooks::UI_TEXT));
    assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
}

#[test]
fn ingests_users_from_typed_gateway_and_rest_intercept_events() {
    let mut harness = TestHarnessV2::<ValidUser>::new();
    harness.enable().expect("enable");
    assert_eq!(harness.host().ui_targets, valid_user_targets());
    assert_eq!(harness.host().ui_text_scopes, valid_user_targets());
    assert_eq!(
        harness.host().rest_intercept_subs,
        vec![
            RestInterceptClass::UserProfile,
            RestInterceptClass::ChannelMessages,
        ]
    );

    harness.dispatch_gateway(&GatewayEvent {
        name: "READY".to_owned(),
        payload_json: json!({
            "user": { "id": U1, "username": "alice", "global_name": "Alice" },
            "guilds": [{ "members": [{ "user": { "id": U2, "username": "bob" } }] }]
        })
        .to_string(),
        current_user_id: None,
    });
    harness.dispatch_gateway(&GatewayEvent {
        name: "GUILD_MEMBER_LIST_UPDATE".to_owned(),
        payload_json: json!({
            "ops": [{ "items": [{ "member": { "user": { "id": U3, "username": "carol", "global_name": "Carol C" } } }] }]
        })
        .to_string(),
        current_user_id: None,
    });

    assert_eq!(harness.plugin_mut().lookup_display_name(U1), Some("Alice"));
    assert_eq!(harness.plugin_mut().lookup_display_name(U2), Some("bob"));
    assert_eq!(harness.plugin_mut().lookup_display_name(U3), Some("Carol C"));

    let u4 = "100000000000000004";
    assert_eq!(
        harness.dispatch_rest_intercept(&RestInterceptEvent {
            class: RestInterceptClass::UserProfile,
            status_code: 200,
            channel_id: None,
            guild_id: None,
            body_json: json!({ "user": { "id": u4, "username": "dave", "global_name": "Dave" } })
                .to_string(),
        }),
        Verdict::Pass
    );
    assert_eq!(harness.plugin_mut().lookup_display_name(u4), Some("Dave"));

    let u5 = "100000000000000005";
    assert_eq!(
        harness.dispatch_rest_intercept(&RestInterceptEvent {
            class: RestInterceptClass::ChannelMessages,
            status_code: 200,
            channel_id: None,
            guild_id: None,
            body_json: json!([
                {
                    "author": { "id": u5, "username": "eve" },
                    "mentions": []
                }
            ])
            .to_string(),
        }),
        Verdict::Pass
    );
    assert_eq!(harness.plugin_mut().lookup_display_name(u5), Some("eve"));
}

#[test]
fn detects_and_annotates_raw_and_unknown_user_mentions() {
    let spans = find_mentions("Hi <@100000000000000001> and <@!100000000000000002> @unknown-user @unknown-username");
    assert_eq!(spans.len(), 3);
    assert_eq!(spans[0].kind, MentionKind::UserId(U1.to_owned()));
    assert_eq!(spans[1].kind, MentionKind::UserId(U2.to_owned()));
    assert_eq!(spans[2].kind, MentionKind::UnknownPlaceholder);

    let mut harness = TestHarnessV2::<ValidUser>::new();
    harness.enable().expect("enable");
    harness.dispatch_gateway(&GatewayEvent {
        name: "MESSAGE_CREATE".to_owned(),
        payload_json: json!({
            "author": { "id": U1, "username": "alice", "global_name": "Alice" },
            "mentions": [{ "id": U2, "username": "bob", "global_name": "Bob" }]
        })
        .to_string(),
        current_user_id: None,
    });

    let ops = harness.dispatch_ui(&msg_node(&format!("ping <@{U1}> and <@{U2}>")));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec))) => {
            assert_eq!(spec.text, "@Alice, @Bob");
        }
        other => panic!("expected resolved mention annotation, got {other:?}"),
    }

    let ops_unknown = harness.dispatch_ui(&mention_node(U1, "@unknown-user"));
    assert_eq!(ops_unknown.len(), 1);
    match &ops_unknown[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec))) => {
            assert_eq!(spec.text, "@Alice");
            assert_eq!(
                spec.tooltip.as_deref(),
                Some("Resolved @alice (100000000000000001)")
            );
        }
        other => panic!("expected @Alice annotation, got {other:?}"),
    }

    let text = format!("hi <@{U1}>");
    let text_ops = harness.dispatch_ui_text(&UiTextSnapshot {
        matched_scope_idx: 0,
        text: text.clone(),
        context: TextContext::Unknown,
        has_plain_color: false,
        id_path: vec!["message-content-1".to_owned()],
        ancestor_divs: 1,
        runs: vec![TextRunSpan {
            run_index: 0,
            start_byte: 3,
            end_byte: text.len() as u32,
            color_rgba: None,
        }],
    });
    assert_eq!(text_ops.len(), 2);
    match &text_ops[0] {
        UiTextOp::SetRunColor(c) => {
            assert_eq!(c.run_index, 0);
            assert_eq!(c.color, UiColor::SemanticToken("link".to_owned()));
        }
        other => panic!("expected SetRunColor, got {other:?}"),
    }
    assert_eq!(text_ops[1], UiTextOp::SetText("hi @Alice".to_owned()));
}

#[test]
fn queries_store_deduped_and_respects_negative_cache() {
    let mut harness = TestHarnessV2::<ValidUser>::new();
    harness.host_mut().v1.now_ms = 5_000;
    harness.enable().expect("enable");

    // Repeated renders for the same unknown mention issue only one store read.
    assert!(harness.dispatch_ui(&mention_node(U3, "@unknown-user")).is_empty());
    assert!(harness.dispatch_ui(&mention_node(U3, "@unknown-user")).is_empty());
    assert_eq!(harness.host().store_reads.len(), 1);
    assert_eq!(
        harness.host().store_reads[0],
        (1, vec![StoreQuery::User(U3.to_owned())])
    );

    // Store miss falls back to RestRoute::GetUser; REST 404 records negative cache.
    harness.dispatch_store_response(
        1,
        Ok(&[StoreSnapshotEntry {
            query_index: 0,
            found: false,
            snapshot_json: None,
        }]),
    );
    assert_eq!(harness.host().rest_requests.len(), 1);
    assert_eq!(harness.host().rest_requests[0].1, RestRoute::GetUser(U3.to_owned()));
    let rest_req_1 = harness.host().rest_requests[0].0;
    harness.dispatch_rest_response(
        rest_req_1,
        Ok(&RestResponse {
            status_code: 404,
            body_json: "{}".to_owned(),
        }),
    );
    harness.host_mut().v1.now_ms = 5_000 + NEGATIVE_TTL_MS - 1;
    assert!(harness.dispatch_ui(&mention_node(U3, "@unknown-user")).is_empty());
    assert_eq!(harness.host().store_reads.len(), 1);
    assert_eq!(harness.host().rest_requests.len(), 1);

    // After TTL expires, store misses again and REST GetUser resolves mention.
    harness.host_mut().v1.now_ms = 5_000 + NEGATIVE_TTL_MS + 1;
    assert!(harness.dispatch_ui(&mention_node(U3, "@unknown-user")).is_empty());
    assert_eq!(harness.host().store_reads.len(), 2);
    let store_req_2 = harness.host().store_reads[1].0;

    harness.dispatch_store_response(
        store_req_2,
        Ok(&[StoreSnapshotEntry {
            query_index: 0,
            found: false,
            snapshot_json: None,
        }]),
    );
    assert_eq!(harness.host().rest_requests.len(), 2);
    let rest_req_2 = harness.host().rest_requests[1].0;
    harness.dispatch_rest_response(
        rest_req_2,
        Ok(&RestResponse {
            status_code: 200,
            body_json: json!({ "id": U3, "username": "carol", "global_name": "Carol" }).to_string(),
        }),
    );
    assert_eq!(harness.host().v1.refresh_requests, 1);
    let ops = harness.dispatch_ui(&mention_node(U3, "@unknown-user"));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec))) => {
            assert_eq!(spec.text, "@Carol");
        }
        other => panic!("expected @Carol annotation, got {other:?}"),
    }

    harness.disable();
    assert!(harness.host().ui_targets.is_empty());
    assert!(harness.host().ui_text_scopes.is_empty());
    assert!(harness.host().rest_intercept_subs.is_empty());
    assert!(harness.plugin().state().users.is_empty());
}

#[test]
fn lru_cache_evicts_least_recently_used_and_caps_at_4096() {
    let mut cache = UserLruCache::new(3);
    let mk = |name: &str| UserEntry {
        username: name.to_owned(),
        global_name: None,
    };
    cache.insert("a".to_owned(), mk("A"));
    cache.insert("b".to_owned(), mk("B"));
    cache.insert("c".to_owned(), mk("C"));
    // Touch "a" so "b" becomes least recently used.
    assert_eq!(cache.get_touch("a").map(UserEntry::display_name), Some("A"));
    cache.insert("d".to_owned(), mk("D"));

    assert_eq!(cache.len(), 3);
    assert!(cache.contains_key("a"));
    assert!(!cache.contains_key("b"));
    assert!(cache.contains_key("c"));
    assert!(cache.contains_key("d"));

    let mut full = UserLruCache::default();
    for i in 0..(MAX_USERS + 50) {
        full.insert(format!("2000000000000{:05}", i), mk("u"));
    }
    assert_eq!(full.len(), MAX_USERS);
    assert!(!full.contains_key("200000000000000000"));
    assert!(full.contains_key(&format!("2000000000000{:05}", MAX_USERS + 49)));
}
