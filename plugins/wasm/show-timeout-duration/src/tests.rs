use phencord_sdk::{
    testing::TestHarnessV2, GatewayEvent, Grant, GrantV2, ImplementedHooks, SelectChoice,
    SettingKind, SettingValue, UiAncestorInfo, UiElement, UiLeafElement, UiLeafTarget,
    UiNodeSnapshot, UiOp, UiTarget,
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
    node_with_idx(0, id_name, id_number, ancestors)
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
    let m = ShowTimeoutDuration::manifest_v2();
    assert_eq!(m.base.id, "showTimeoutDuration");
    assert_eq!(m.base.name, "ShowTimeoutDuration");
    assert_eq!(
        m.base.description,
        "Shows how much longer a user's timeout will last, either in the timeout icon tooltip or next to it"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Servers", "Utility"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert!(m.base.dependencies.is_empty());
    assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::Time, Grant::UiSurface]);
    assert_eq!(m.needs_v2, vec![GrantV2::UiTapLayout, GrantV2::Timers]);
    assert_eq!(
        m.gateway_events,
        vec![
            "GUILD_CREATE",
            "GUILD_MEMBER_UPDATE",
            "MESSAGE_CREATE",
            "MESSAGE_UPDATE",
        ]
    );
    assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
    assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
    assert!(m.hooks.contains(ImplementedHooks::TIMER_CALLBACK));
    assert_eq!(m.base.settings.len(), 1);
    let s = &m.base.settings[0];
    assert_eq!(s.key, "displayStyle");
    assert_eq!(s.label, "Display Style");
    assert_eq!(s.description, "How to display the timeout duration");
    assert!(!s.requires_restart);
    match &s.kind {
        SettingKind::Select(spec) => {
            assert_eq!(spec.default_val, "ssalggnikool");
            assert_eq!(
                spec.options,
                vec![
                    SelectChoice {
                        label: "In the Tooltip".to_owned(),
                        value: "tooltip".to_owned(),
                    },
                    SelectChoice {
                        label: "Next to the timeout icon".to_owned(),
                        value: "ssalggnikool".to_owned(),
                    },
                ]
            );
        }
        other => panic!("unexpected setting kind: {other:?}"),
    }
}

#[test]
fn parses_rfc3339_utc_offsets_fractions_and_leap_years() {
    assert_eq!(parse_rfc3339_utc_ms("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_rfc3339_utc_ms("1970-01-01T00:00:01.25Z"), Some(1_250));
    assert_eq!(
        parse_rfc3339_utc_ms("1970-01-01T00:00:01.123456789Z"),
        Some(1_123)
    );
    assert_eq!(parse_rfc3339_utc_ms("1970-01-01T02:00:00+02:00"), Some(0));
    assert_eq!(parse_rfc3339_utc_ms("1969-12-31T18:30:00-05:30"), Some(0));
    assert_eq!(parse_rfc3339_utc_ms("1970-01-01T00:00:05+0000"), Some(5_000));
    assert!(parse_rfc3339_utc_ms("2024-02-29T12:00:00Z").is_some());
    assert!(parse_rfc3339_utc_ms("2000-02-29T12:00:00Z").is_some());
    assert_eq!(parse_rfc3339_utc_ms("2023-02-29T12:00:00Z"), None);
    assert_eq!(parse_rfc3339_utc_ms("1900-02-29T12:00:00Z"), None);
    assert_eq!(parse_rfc3339_utc_ms("2024-13-01T00:00:00Z"), None);
    assert_eq!(parse_rfc3339_utc_ms("2024-01-32T00:00:00Z"), None);
    assert_eq!(parse_rfc3339_utc_ms("2024-01-01T24:00:00Z"), None);
    assert_eq!(parse_rfc3339_utc_ms("2024-01-01T00:60:00Z"), None);
    assert_eq!(parse_rfc3339_utc_ms("2024-01-01T00:00:60Z"), None);
    assert_eq!(parse_rfc3339_utc_ms("1969-12-31T23:59:59Z"), None);
    assert_eq!(parse_rfc3339_utc_ms("not-a-timestamp"), None);
    assert_eq!(parse_rfc3339_utc_ms("2024-01-01T00:00:00+24:00"), None);
}

#[test]
fn formats_remaining_durations_cleanly() {
    let day = 86_400_000u64;
    let hour = 3_600_000u64;
    let min = 60_000u64;
    assert_eq!(format_remaining_duration(2 * day + 4 * hour + 12 * min), "2d 4h 12m");
    assert_eq!(format_remaining_duration(day + 3 * hour), "1d 3h");
    assert_eq!(format_remaining_duration(day), "1d");
    assert_eq!(format_remaining_duration(3 * hour + 5 * min), "3h 5m");
    assert_eq!(format_remaining_duration(2 * hour), "2h");
    assert_eq!(format_remaining_duration(5 * min + 10_000), "5m 10s");
    assert_eq!(format_remaining_duration(42_000), "42s");
    assert_eq!(format_remaining_duration(1), "1s");
    assert_eq!(format_remaining_duration(0), "0s");
}

#[test]
fn gateway_timer_lifecycle_and_display_styles() {
    let mut h = TestHarnessV2::<ShowTimeoutDuration>::new();
    let base_ms = parse_rfc3339_utc_ms("2026-01-01T00:00:00Z").expect("valid timestamp");
    h.host_mut().v1.unix_ms = base_ms;
    h.enable().expect("enable ok");

    // No timer is armed until an active timeout exists.
    assert!(h.host().active_timers.is_empty());
    assert_eq!(h.plugin().active_timer_id(), None);
    // Exactly one member anchor (`member-styled-name-`) plus chat `username-badges-` is registered.
    assert_eq!(
        h.host().ui_targets,
        vec![
            UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
                "member-styled-name-".to_owned()
            )),
            UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
                "username-badges-".to_owned()
            )),
        ]
    );

    // Already-expired timeout is ignored.
    h.dispatch_gateway(&gw(
        "GUILD_MEMBER_UPDATE",
        r#"{"guild_id":"100000000000000001","user":{"id":"200000000000000001"},"communication_disabled_until":"2025-12-31T23:59:59Z"}"#,
    ));
    assert_eq!(h.plugin().tracked_timeout_count(), 0);
    assert!(h.host().active_timers.is_empty());

    // GUILD_CREATE seeds timed-out member and arms one repeating timer.
    h.dispatch_gateway(&gw(
        "GUILD_CREATE",
        r#"{"id":"100000000000000001","members":[
            {"user":{"id":"200000000000000001"},"communication_disabled_until":"2026-01-03T04:12:00Z"},
            {"user":{"id":"200000000000000002"},"communication_disabled_until":null}
        ]}"#,
    ));
    assert_eq!(h.plugin().tracked_timeout_count(), 1);
    let timer_id = h.plugin().active_timer_id().expect("timer armed");
    assert_eq!(h.host().active_timers.get(&timer_id), Some(&(30_000, true)));
    assert_eq!(
        h.plugin()
            .remaining_for_user(Some("100000000000000001"), "200000000000000001", base_ms)
            .as_deref(),
        Some("2d 4h 12m")
    );

    // Inline display style emits text element only on canonical `member-styled-name-` anchor.
    let ops = h.dispatch_ui(&node(
        Some("member-styled-name-200000000000000001"),
        None,
        vec![guild_ancestor(100_000_000_000_000_001)],
    ));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec))) => {
            assert_eq!(spec.text, " (2d 4h 12m)");
            assert_eq!(spec.tooltip.as_deref(), Some("Timed out for 2d 4h 12m"));
        }
        other => panic!("expected text element, got {other:?}"),
    }

    // Nested `member-row-`, `member-avatar-`, and `member-row-host-` must emit zero elements.
    for other_id in [
        "member-row-200000000000000001-0",
        "member-avatar-200000000000000001",
        "member-row-host-200000000000000001-0",
    ] {
        assert!(h
            .dispatch_ui(&node(
                Some(other_id),
                None,
                vec![guild_ancestor(100_000_000_000_000_001)],
            ))
            .is_empty());
    }

    // Switching to tooltip mode emits icon with duration tooltip instead of inline text.
    h.set_setting("displayStyle", SettingValue::String("tooltip".to_owned()));
    let ops = h.dispatch_ui(&node(
        Some("member-styled-name-200000000000000001"),
        None,
        vec![guild_ancestor(100_000_000_000_000_001)],
    ));
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Icon(spec))) => {
            assert_eq!(spec.icon_name, "CircleInformation");
            assert_eq!(spec.tooltip.as_deref(), Some("Timed out for 2d 4h 12m"));
        }
        other => panic!("expected icon element, got {other:?}"),
    }

    // Timer ticks use wall-clock unix_ms (NOT monotonic parameter) and auto-cancel after expiry.
    h.host_mut().v1.unix_ms = parse_rfc3339_utc_ms("2026-01-03T04:12:01Z").expect("valid");
    h.dispatch_timer(timer_id, 42_000);
    assert_eq!(h.plugin().tracked_timeout_count(), 0);
    assert_eq!(h.plugin().active_timer_id(), None);
    assert!(h.host().active_timers.is_empty());
    assert!(h.host().cancelled_timers.contains(&timer_id));
    assert!(h.host().v1.badges.is_empty());
}

#[test]
fn clear_update_and_disable_clean_up_timers_and_badges() {
    let mut h = TestHarnessV2::<ShowTimeoutDuration>::new();
    h.host_mut().v1.unix_ms = parse_rfc3339_utc_ms("2026-01-01T00:00:00Z").expect("valid");
    h.enable().expect("enable ok");

    h.dispatch_gateway(&gw(
        "GUILD_MEMBER_UPDATE",
        r#"{"guild_id":"100000000000000001","user":{"id":"200000000000000009"},"communication_disabled_until":"2026-01-01T01:00:00Z"}"#,
    ));
    assert_eq!(h.plugin().tracked_timeout_count(), 1);
    let tid = h.plugin().active_timer_id().expect("timer armed");

    h.dispatch_gateway(&gw(
        "GUILD_MEMBER_UPDATE",
        r#"{"guild_id":"100000000000000001","user":{"id":"200000000000000009"},"communication_disabled_until":null}"#,
    ));
    assert_eq!(h.plugin().tracked_timeout_count(), 0);
    assert_eq!(h.plugin().active_timer_id(), None);
    assert!(h.host().cancelled_timers.contains(&tid));

    h.dispatch_gateway(&gw(
        "GUILD_MEMBER_UPDATE",
        r#"{"guild_id":"100000000000000001","user":{"id":"200000000000000010"},"communication_disabled_until":"2026-01-01T02:00:00Z"}"#,
    ));
    let tid2 = h.plugin().active_timer_id().expect("timer re-armed");
    h.disable();
    assert_eq!(h.plugin().tracked_timeout_count(), 0);
    assert!(h.host().cancelled_timers.contains(&tid2));
    assert!(h.host().v1.badges.is_empty());
    assert!(h.host().ui_targets.is_empty());
}

#[test]
fn enforces_bounded_member_and_guild_caps() {
    let mut store = state::TimeoutStore::default();
    let now = 1_000_000u64;
    let expiry = "2030-01-01T00:00:00Z".to_owned();
    for i in 0..(MAX_MEMBERS + 50) {
        let member = state::MemberPayload {
            guild_id: None,
            user: None,
            user_id: Some(format!("{}", 200_000_000_000_000_000u64 + i as u64)),
            communication_disabled_until: Some(expiry.clone()),
        };
        store.apply_member("100000000000000001", &member, now);
    }
    assert_eq!(store.len(), MAX_MEMBERS);

    for g in 0..(MAX_GUILDS + 20) {
        let guild = state::GuildCreatePayload {
            id: Some(format!("{}", 300_000_000_000_000_000u64 + g as u64)),
            members: vec![state::MemberPayload {
                guild_id: None,
                user: None,
                user_id: Some("200000000000000001".to_owned()),
                communication_disabled_until: Some(expiry.clone()),
            }],
        };
        store.apply_guild_create(&guild, now);
    }
    assert_eq!(store.guild_count(), MAX_GUILDS);
}

#[test]
fn ignores_unknown_gateway_events_without_parsing() {
    let mut h = TestHarnessV2::<ShowTimeoutDuration>::new();
    h.enable().expect("enable ok");
    h.dispatch_gateway(&gw("PRESENCE_UPDATE", "{not-json"));
    assert_eq!(h.plugin().tracked_timeout_count(), 0);
}

#[test]
fn username_badges_resolves_message_id_via_author_cache_and_rejects_raw_user_id() {
    let mut h = TestHarnessV2::<ShowTimeoutDuration>::new();
    let base_ms = parse_rfc3339_utc_ms("2026-01-01T00:00:00Z").expect("valid timestamp");
    h.host_mut().v1.unix_ms = base_ms;
    h.enable().expect("enable ok");

    let gid = "100000000000000001";
    let timed_out_uid = "200000000000000001";
    let other_uid = "200000000000000002";
    let msg_id = "300000000000000001";

    h.dispatch_gateway(&gw(
        "GUILD_MEMBER_UPDATE",
        &format!(
            r#"{{"guild_id":"{gid}","user":{{"id":"{timed_out_uid}"}},"communication_disabled_until":"2026-01-01T02:00:00Z"}}"#
        ),
    ));

    // Even if `username-badges-<id>` carries a snowflake equal to a timed-out user_id, it must NOT resolve directly.
    assert!(h
        .dispatch_ui(&node_with_idx(
            1,
            Some(&format!("username-badges-{timed_out_uid}")),
            None,
            vec![guild_ancestor(100_000_000_000_000_001)],
        ))
        .is_empty());

    // Hydrate `msg_id -> (timed_out_uid, gid)` via MESSAGE_CREATE; now `username-badges-<msg_id>` resolves.
    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        &format!(r#"{{"id":"{msg_id}","guild_id":"{gid}","author":{{"id":"{timed_out_uid}"}}}}"#),
    ));
    assert_eq!(h.plugin().cached_msg_author_count(), 1);
    let ops = h.dispatch_ui(&node_with_idx(
        1,
        Some(&format!("username-badges-{msg_id}")),
        None,
        Vec::new(),
    ));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(spec))) => {
            assert_eq!(spec.text, " (2h)");
        }
        other => panic!("expected text element, got {other:?}"),
    }

    // Mismatched target idx never emits.
    assert!(h
        .dispatch_ui(&node_with_idx(
            0,
            Some(&format!("username-badges-{msg_id}")),
            None,
            Vec::new(),
        ))
        .is_empty());

    // Partial MESSAGE_UPDATE without author preserves existing mapping; update with new author replaces it.
    h.dispatch_gateway(&gw("MESSAGE_UPDATE", &format!(r#"{{"id":"{msg_id}"}}"#)));
    assert_eq!(
        h.dispatch_ui(&node_with_idx(
            1,
            Some(&format!("username-badges-{msg_id}")),
            None,
            Vec::new(),
        ))
        .len(),
        1
    );
    h.dispatch_gateway(&gw(
        "MESSAGE_UPDATE",
        &format!(r#"{{"id":"{msg_id}","author":{{"id":"{other_uid}"}}}}"#),
    ));
    assert!(h
        .dispatch_ui(&node_with_idx(
            1,
            Some(&format!("username-badges-{msg_id}")),
            None,
            Vec::new(),
        ))
        .is_empty());

    // Small non-snowflake id_number never short-circuits ancestor lookup.
    assert!(
        extract_member_user_id(&node(
            Some("member-styled-name"),
            Some(2),
            vec![UiAncestorInfo {
                id_name: Some(format!("member-styled-name-{timed_out_uid}")),
                id_number: None,
                automation_id: None,
                label: None,
            }],
        ))
        .as_deref()
            == Some(timed_out_uid)
    );
    assert_eq!(
        extract_member_user_id(&node(Some("member-styled-name"), Some(2), Vec::new())),
        None
    );

    // Bounded msg_authors cache evicts oldest entry past MAX_MSG_AUTHORS.
    for i in 0..(MAX_MSG_AUTHORS + 10) {
        let mid = 400_000_000_000_000_000u64 + i as u64;
        h.dispatch_gateway(&gw(
            "MESSAGE_CREATE",
            &format!(r#"{{"id":"{mid}","guild_id":"{gid}","author":{{"id":"{timed_out_uid}"}}}}"#),
        ));
    }
    assert_eq!(h.plugin().cached_msg_author_count(), MAX_MSG_AUTHORS);
    h.disable();
    assert_eq!(h.plugin().cached_msg_author_count(), 0);
}

#[test]
fn guild_create_captures_timed_out_members_past_index_2048() {
    let mut members = Vec::with_capacity(MAX_MEMBERS + 51);
    for i in 0..(MAX_MEMBERS + 50) {
        let uid = 200_000_000_000_000_000u64 + i as u64;
        members.push(format!(
            r#"{{"user":{{"id":"{uid}"}},"communication_disabled_until":null}}"#
        ));
    }
    let late_uid = 200_000_000_000_999_999u64;
    members.push(format!(
        r#"{{"user":{{"id":"{late_uid}"}},"communication_disabled_until":"2030-01-01T00:00:00Z"}}"#
    ));
    let payload = format!(
        r#"{{"id":"100000000000000001","members":[{}]}}"#,
        members.join(",")
    );
    let parsed: state::GuildCreatePayload = serde_json::from_str(&payload).expect("valid json");
    assert_eq!(parsed.members.len(), 1);
    assert_eq!(
        parsed.members[0].resolved_user_id(),
        Some("200000000000999999")
    );
}
