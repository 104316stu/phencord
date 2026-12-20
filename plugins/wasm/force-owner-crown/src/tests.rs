use phencord_sdk::{
    testing::TestHarnessV2, GatewayEvent, Grant, GrantV2, ImplementedHooks, UiAncestorInfo,
    UiElement, UiLeafElement, UiNodeSnapshot, UiOp,
};

use super::*;

fn gw(name: &str, payload_json: &str) -> GatewayEvent {
    GatewayEvent {
        name: name.to_owned(),
        payload_json: payload_json.to_owned(),
        current_user_id: None,
    }
}

fn node_with_idx(
    matched_target_idx: u16,
    id_name: Option<&str>,
    id_number: Option<u64>,
    ancestors: Vec<UiAncestorInfo>,
) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 0,
        matched_target_idx,
        id_name: id_name.map(str::to_owned),
        id_number,
        automation_id: None,
        label: None,
        child_count: 1,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors,
    }
}

fn node(
    id_name: Option<&str>,
    id_number: Option<u64>,
    ancestors: Vec<UiAncestorInfo>,
) -> UiNodeSnapshot {
    node_with_idx(1, id_name, id_number, ancestors)
}

fn guild_ancestor(gid: u64) -> UiAncestorInfo {
    UiAncestorInfo {
        id_name: Some("channel-list-box".to_owned()),
        id_number: Some(gid),
        automation_id: None,
        label: None,
    }
}

#[test]
fn manifest_matches_catalog_exactly() {
    let m = ForceOwnerCrown::manifest_v2();
    assert_eq!(m.base.id, "forceOwnerCrown");
    assert_eq!(m.base.name, "ForceOwnerCrown");
    assert_eq!(
        m.base.description,
        "Force the owner crown next to usernames even if the server is large."
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Roles", "Appearance", "Servers"]);
    assert!(!m.base.default_enabled);
    assert!(m.base.requires_restart);
    assert!(m.base.settings.is_empty());
    assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::UiSurface]);
    assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout]);
    assert_eq!(
        m.gateway_events,
        vec![
            "READY",
            "GUILD_CREATE",
            "GUILD_UPDATE",
            "GUILD_DELETE",
            "MESSAGE_CREATE",
            "MESSAGE_UPDATE",
        ]
    );
    assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
    assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
}

#[test]
fn tracks_large_server_owner_transfers_and_renders_allowlisted_icon() {
    let mut h = TestHarnessV2::<ForceOwnerCrown>::new();
    h.enable().expect("enable ok");

    h.dispatch_gateway(&gw(
        "READY",
        r#"{"guilds":[
            {"id":"100000000000000001","name":"Mega Guild","owner_id":"200000000000000001","member_count":150000},
            {"id":"100000000000000002","properties":{"name":"Nested Guild","owner_id":"200000000000000002"},"member_count":50000}
        ]}"#,
    ));
    assert_eq!(h.plugin().guild_count(), 2);
    assert!(h
        .plugin()
        .is_owner_in_guild("100000000000000001", "200000000000000001"));
    assert!(h
        .plugin()
        .is_owner_in_guild("100000000000000002", "200000000000000002"));
    assert!(!h
        .plugin()
        .is_owner_in_guild("100000000000000002", "200000000000000001"));

    // Exactly three non-overlapping targets: channel-list-box, member-styled-name-, username-badges-.
    assert_eq!(
        h.host().ui_targets,
        vec![
            UiTarget::Leaf(UiLeafTarget::IdOrAutomation("channel-list-box".to_owned())),
            UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
                "member-styled-name-".to_owned()
            )),
            UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
                "username-badges-".to_owned()
            )),
        ]
    );

    // Renders native Crown vector icon only on canonical `member-styled-name-` anchor.
    let ops = h.dispatch_ui(&node(
        Some("member-styled-name-200000000000000001"),
        None,
        vec![guild_ancestor(100_000_000_000_000_001)],
    ));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(spec))) => {
            assert_eq!(spec.icon_name, "Crown");
            assert_eq!(spec.color, Some(UiColor::Rgba(0xF0B2_32FF)));
            assert_eq!(
                spec.tooltip.as_deref(),
                Some("Server Owner (150000 members)")
            );
        }
        other => panic!("expected owner icon, got {other:?}"),
    }

    // Non-owner, nested member-row/avatar, and member-row-host- get no crown.
    for ignored_id in [
        "member-styled-name-200000000000000002",
        "member-row-200000000000000001-0",
        "member-avatar-200000000000000001",
        "member-row-host-200000000000000001-0",
    ] {
        assert!(h
            .dispatch_ui(&node(
                Some(ignored_id),
                None,
                vec![guild_ancestor(100_000_000_000_000_001)],
            ))
            .is_empty());
    }

    // Observing channel-list-box sets active guild fallback when ancestor is omitted.
    assert!(h
        .dispatch_ui(&node_with_idx(
            0,
            Some("channel-list-box"),
            Some(100_000_000_000_000_002),
            Vec::new(),
        ))
        .is_empty());
    let fallback_ops = h.dispatch_ui(&node(
        Some("member-styled-name-200000000000000002"),
        None,
        Vec::new(),
    ));
    assert_eq!(fallback_ops.len(), 1);

    // Ownership transfer via GUILD_UPDATE moves crown and badge immediately.
    h.dispatch_gateway(&gw(
        "GUILD_UPDATE",
        r#"{"id":"100000000000000001","owner_id":"200000000000000099"}"#,
    ));
    assert_eq!(
        h.plugin().owner_of("100000000000000001"),
        Some("200000000000000099")
    );
    assert_eq!(
        h.host()
            .v1
            .badges
            .get("owner-crown-100000000000000001")
            .map(|b| b.target_id.as_str()),
        Some("200000000000000099")
    );

    // Outage GUILD_DELETE keeps entry; real GUILD_DELETE removes entry and badge.
    h.dispatch_gateway(&gw(
        "GUILD_DELETE",
        r#"{"id":"100000000000000001","unavailable":true}"#,
    ));
    assert_eq!(h.plugin().guild_count(), 2);
    h.dispatch_gateway(&gw("GUILD_DELETE", r#"{"id":"100000000000000001"}"#));
    assert_eq!(h.plugin().guild_count(), 1);
    assert!(!h
        .host()
        .v1
        .badges
        .contains_key("owner-crown-100000000000000001"));

    h.disable();
    assert_eq!(h.plugin().guild_count(), 0);
    assert!(h.host().v1.badges.is_empty());
    assert!(h.host().ui_targets.is_empty());
}

#[test]
fn evicts_oldest_guild_and_badge_past_cap() {
    let mut h = TestHarnessV2::<ForceOwnerCrown>::new();
    h.enable().expect("enable ok");
    for i in 0..(MAX_GUILDS + 10) {
        let gid = 100_000_000_000_000_000u64 + i as u64;
        let oid = 200_000_000_000_000_000u64 + i as u64;
        h.dispatch_gateway(&gw(
            "GUILD_CREATE",
            &format!(r#"{{"id":"{gid}","owner_id":"{oid}","name":"G{i}"}}"#),
        ));
    }
    assert_eq!(h.plugin().guild_count(), MAX_GUILDS);
    assert_eq!(h.host().v1.badges.len(), MAX_GUILDS);
    assert_eq!(h.plugin().owner_of("100000000000000000"), None);
    assert!(h
        .plugin()
        .owner_of(&format!("{}", 100_000_000_000_000_000u64 + MAX_GUILDS as u64 + 9))
        .is_some());
}

#[test]
fn username_badges_maps_message_id_through_cache_and_rejects_non_snowflakes() {
    let mut h = TestHarnessV2::<ForceOwnerCrown>::new();
    h.enable().expect("enable ok");

    let gid = "100000000000000001";
    let owner = "200000000000000001";
    let other = "200000000000000002";
    let msg_id = "300000000000000001";

    h.dispatch_gateway(&gw(
        "GUILD_CREATE",
        &format!(r#"{{"id":"{gid}","name":"Mega","owner_id":"{owner}"}}"#),
    ));

    // Even when `username-badges-<id>` matches the owner user_id, it must NOT render without msg_authors.
    assert!(h
        .dispatch_ui(&node_with_idx(
            2,
            Some(&format!("username-badges-{owner}")),
            None,
            vec![guild_ancestor(100_000_000_000_000_001)],
        ))
        .is_empty());

    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        &format!(r#"{{"id":"{msg_id}","guild_id":"{gid}","author":{{"id":"{owner}"}}}}"#),
    ));
    assert_eq!(
        h.dispatch_ui(&node_with_idx(
            2,
            Some(&format!("username-badges-{msg_id}")),
            None,
            Vec::new(),
        ))
        .len(),
        1
    );

    // Partial MESSAGE_UPDATE without author keeps cached entry; update changing author drops crown.
    h.dispatch_gateway(&gw("MESSAGE_UPDATE", &format!(r#"{{"id":"{msg_id}"}}"#)));
    assert_eq!(
        h.dispatch_ui(&node_with_idx(
            2,
            Some(&format!("username-badges-{msg_id}")),
            None,
            Vec::new(),
        ))
        .len(),
        1
    );
    h.dispatch_gateway(&gw(
        "MESSAGE_UPDATE",
        &format!(r#"{{"id":"{msg_id}","author":{{"id":"{other}"}}}}"#),
    ));
    assert!(h
        .dispatch_ui(&node_with_idx(
            2,
            Some(&format!("username-badges-{msg_id}")),
            None,
            Vec::new(),
        ))
        .is_empty());

    // Small non-snowflake id_number never short-circuits ancestor lookup or active_guild_id.
    assert_eq!(
        extract_member_user_id(&node(
            Some("member-styled-name"),
            Some(3),
            vec![UiAncestorInfo {
                id_name: Some(format!("member-styled-name-{owner}")),
                id_number: None,
                automation_id: None,
                label: None,
            }],
        ))
        .as_deref(),
        Some(owner)
    );
    assert!(h
        .dispatch_ui(&node_with_idx(
            0,
            Some("channel-list-box"),
            Some(42),
            Vec::new(),
        ))
        .is_empty());
    assert_eq!(h.plugin().active_guild_id, None);

    // Bounded msg_authors cache enforces MAX_MSG_AUTHORS cap and clears on disable.
    for i in 0..(MAX_MSG_AUTHORS + 10) {
        let mid = 400_000_000_000_000_000u64 + i as u64;
        h.dispatch_gateway(&gw(
            "MESSAGE_CREATE",
            &format!(r#"{{"id":"{mid}","guild_id":"{gid}","author":{{"id":"{owner}"}}}}"#),
        ));
    }
    assert_eq!(h.plugin().cached_msg_author_count(), MAX_MSG_AUTHORS);
    h.disable();
    assert_eq!(h.plugin().cached_msg_author_count(), 0);
}
