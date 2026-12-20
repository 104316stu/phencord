//! Unit tests for `ValidReply` caching, deduped `GetMessage` fetches, negative caching, and UI badges.

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    GatewayEvent, GetMessageRoute, Grant, GrantV2, HostError, ImplementedHooks,
    RestInterceptClass, RestInterceptEvent, RestResponse, RestRoute, UiElement, UiLeafElement,
    UiNodeSnapshot, UiOp, Verdict,
};
use serde_json::json;

use crate::{
    is_valid_snowflake, parse_bounded_messages, valid_reply_targets, ValidReply,
    MAX_CACHED_MESSAGES, MAX_IN_FLIGHT, MAX_INTERCEPT_MESSAGES, NEGATIVE_TTL_MS,
    RATE_LIMIT_BACKOFF_MS,
};

const CH: &str = "100000000000000001";
const REPLY_MSG: &str = "200000000000000001";
const TARGET_MSG: &str = "300000000000000001";

fn reply_bar_node(msg_id: &str) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some(format!("reply-bar-{msg_id}")),
        id_number: None,
        automation_id: None,
        label: None,
        child_count: 3,
        background_rgba: None,
        view_id: Some(1),
        nearest_id: Some(format!("reply-bar-{msg_id}")),
        ancestors: Vec::new(),
    }
}

fn broken_reply_event(reply_id: &str, target_id: &str) -> GatewayEvent {
    GatewayEvent {
        name: "MESSAGE_CREATE".to_owned(),
        payload_json: json!({
            "id": reply_id,
            "channel_id": CH,
            "author": { "username": "bob" },
            "content": "replying",
            "message_reference": { "channel_id": CH, "message_id": target_id },
            "referenced_message": null
        })
        .to_string(),
        current_user_id: None,
    }
}

#[test]
fn manifest_matches_catalog_and_declares_minimal_grants() {
    let m = ValidReply::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "validReply");
    assert_eq!(m.base.name, "ValidReply");
    assert_eq!(
        m.base.description,
        "Fixes \"Message could not be loaded\" upon hovering over the reply"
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
            GrantV2::DiscordRestRead,
            GrantV2::DiscordRestIntercept,
        ]
    );
    assert_eq!(
        m.gateway_events,
        vec!["MESSAGE_CREATE", "MESSAGE_UPDATE", "MESSAGE_DELETE"]
    );
    assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
    assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
    assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
}

#[test]
fn resolves_cached_reply_from_gateway_and_rest_intercept() {
    let mut harness = TestHarnessV2::<ValidReply>::new();
    harness.enable().expect("enable");
    assert_eq!(harness.host().ui_targets, valid_reply_targets());
    assert_eq!(
        harness.host().rest_intercept_subs,
        vec![RestInterceptClass::ChannelMessages]
    );

    // Populate target message via REST intercept before the reply arrives.
    let intercept = RestInterceptEvent {
        class: RestInterceptClass::ChannelMessages,
        status_code: 200,
        channel_id: Some(CH.to_owned()),
        guild_id: None,
        body_json: json!([
            {
                "id": TARGET_MSG,
                "channel_id": CH,
                "author": { "username": "alice", "global_name": "Alice" },
                "content": "hello   from\noriginal"
            }
        ])
        .to_string(),
    };
    assert_eq!(harness.dispatch_rest_intercept(&intercept), Verdict::Pass);

    harness.dispatch_gateway(&broken_reply_event(REPLY_MSG, TARGET_MSG));
    let ops = harness.dispatch_ui(&reply_bar_node(REPLY_MSG));
    assert!(harness.host().rest_requests.is_empty());
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec))) => {
            assert_eq!(spec.text, "@Alice: hello from original");
        }
        other => panic!("expected Text badge, got {other:?}"),
    }

    // Deleting the target clears it cleanly.
    harness.dispatch_gateway(&GatewayEvent {
        name: "MESSAGE_DELETE".to_owned(),
        payload_json: json!({ "id": TARGET_MSG }).to_string(),
        current_user_id: None,
    });
    assert!(harness.plugin().cache().messages.get(&TARGET_MSG.to_owned()).is_none());
}

#[test]
fn fetches_missing_reply_with_deduped_in_flight_get_message() {
    let mut harness = TestHarnessV2::<ValidReply>::new();
    harness.host_mut().v1.now_ms = 1_000;
    harness.enable().expect("enable");

    harness.dispatch_gateway(&broken_reply_event(REPLY_MSG, TARGET_MSG));
    // Multiple renders must issue only one REST GetMessage call.
    assert!(harness.dispatch_ui(&reply_bar_node(REPLY_MSG)).is_empty());
    assert!(harness.dispatch_ui(&reply_bar_node(REPLY_MSG)).is_empty());
    assert_eq!(harness.host().rest_requests.len(), 1);
    assert_eq!(
        harness.host().rest_requests[0],
        (
            1,
            RestRoute::GetMessage(GetMessageRoute {
                channel_id: CH.to_owned(),
                message_id: TARGET_MSG.to_owned(),
            })
        )
    );

    let ok_resp = RestResponse {
        status_code: 200,
        body_json: json!({
            "id": TARGET_MSG,
            "channel_id": CH,
            "author": { "username": "carol" },
            "member": { "nick": "CarolNick" },
            "content": "",
            "attachments": [{ "id": "1" }]
        })
        .to_string(),
    };
    harness.dispatch_rest_response(1, Ok(&ok_resp));
    assert!(harness.plugin().cache().in_flight.is_empty());
    assert_eq!(harness.host().v1.refresh_requests, 1);

    let ops = harness.dispatch_ui(&reply_bar_node(REPLY_MSG));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec))) => {
            assert_eq!(spec.text, "@CarolNick: [attachment]");
        }
        other => panic!("expected resolved reply badge, got {other:?}"),
    }
}

#[test]
fn negative_cache_and_rate_limit_backoff_prevent_spam() {
    let mut harness = TestHarnessV2::<ValidReply>::new();
    harness.host_mut().v1.now_ms = 10_000;
    harness.enable().expect("enable");

    harness.dispatch_gateway(&broken_reply_event(REPLY_MSG, TARGET_MSG));
    let _ = harness.dispatch_ui(&reply_bar_node(REPLY_MSG));
    assert_eq!(harness.host().rest_requests.len(), 1);

    let not_found = RestResponse {
        status_code: 404,
        body_json: "{}".to_owned(),
    };
    harness.dispatch_rest_response(1, Ok(&not_found));

    // Within TTL: must not re-fetch.
    harness.host_mut().v1.now_ms = 10_000 + NEGATIVE_TTL_MS - 1;
    let _ = harness.dispatch_ui(&reply_bar_node(REPLY_MSG));
    assert_eq!(harness.host().rest_requests.len(), 1);

    // After TTL expires: re-fetch is allowed, then 429 triggers backoff.
    harness.host_mut().v1.now_ms = 10_000 + NEGATIVE_TTL_MS + 1;
    let _ = harness.dispatch_ui(&reply_bar_node(REPLY_MSG));
    assert_eq!(harness.host().rest_requests.len(), 2);

    let too_many = RestResponse {
        status_code: 429,
        body_json: "{}".to_owned(),
    };
    harness.dispatch_rest_response(2, Ok(&too_many));

    let other_reply = "200000000000000002";
    let other_target = "300000000000000002";
    harness.dispatch_gateway(&broken_reply_event(other_reply, other_target));
    harness.host_mut().v1.now_ms = 10_000 + NEGATIVE_TTL_MS + RATE_LIMIT_BACKOFF_MS - 10;
    let _ = harness.dispatch_ui(&reply_bar_node(other_reply));
    assert_eq!(harness.host().rest_requests.len(), 2);

    // Stale error callback after disable does not panic or pollute cache.
    harness.disable();
    assert!(harness.host().ui_targets.is_empty());
    assert!(harness.host().rest_intercept_subs.is_empty());
    harness.dispatch_rest_response(2, Err(HostError::Internal));
    assert!(harness.plugin().cache().messages.is_empty());
}

#[test]
fn enforces_in_flight_cap_and_bounded_caches() {
    let mut harness = TestHarnessV2::<ValidReply>::new();
    harness.enable().expect("enable");

    for i in 0..(MAX_IN_FLIGHT + 3) {
        let r = format!("20000000000000{:04}", i + 1);
        let t = format!("30000000000000{:04}", i + 1);
        harness.dispatch_gateway(&broken_reply_event(&r, &t));
        let _ = harness.dispatch_ui(&reply_bar_node(&r));
    }
    assert_eq!(harness.host().rest_requests.len(), MAX_IN_FLIGHT);

    // Bounded message cache caps at MAX_CACHED_MESSAGES.
    for i in 0..(MAX_CACHED_MESSAGES + 25) {
        let id = format!("4000000000000{:05}", i + 1);
        assert!(is_valid_snowflake(&id));
        harness.dispatch_gateway(&GatewayEvent {
            name: "MESSAGE_CREATE".to_owned(),
            payload_json: json!({
                "id": id,
                "channel_id": CH,
                "author": { "username": "u" },
                "content": "hi"
            })
            .to_string(),
            current_user_id: None,
        });
    }
    assert_eq!(harness.plugin().cache().messages.len(), MAX_CACHED_MESSAGES);

    // Bounded REST intercept parser discards trailing elements.
    let many: Vec<_> = (0..(MAX_INTERCEPT_MESSAGES + 20))
        .map(|i| json!({ "id": format!("5000000000000{:05}", i + 1), "content": "x" }))
        .collect();
    let parsed = parse_bounded_messages(&serde_json::Value::Array(many).to_string());
    assert_eq!(parsed.len(), MAX_INTERCEPT_MESSAGES);
}
