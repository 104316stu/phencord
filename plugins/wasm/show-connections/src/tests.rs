//! Unit tests for `showConnections`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    Grant, GrantV2, ImplementedHooks, RestInterceptClass, RestInterceptEvent, SettingKind,
    SettingValue, UiActionEvent, UiAncestorInfo, UiElement, UiLeafElement, UiLeafTarget,
    UiNodeSnapshot, UiOp, UiTarget, Verdict,
};
use serde_json::{json, Value};

use crate::{
    build_connection_url, connections_ui_targets, percent_encode_segment, validate_connection_url,
    ShowConnections, MAX_CACHED_USERS, PANEL_ID,
};

const USER_1: &str = "100000000000000010";
const DM_1: &str = "300000000000000010";

fn profile_ev(status_code: u16, body: Value) -> RestInterceptEvent {
    RestInterceptEvent {
        class: RestInterceptClass::UserProfile,
        status_code,
        channel_id: None,
        guild_id: None,
        body_json: body.to_string(),
    }
}

fn node(id_name: &str) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some(id_name.to_owned()),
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
fn manifest_matches_catalog_exactly() {
    let m = ShowConnections::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "showConnections");
    assert_eq!(m.base.name, "ShowConnections");
    assert_eq!(
        m.base.description,
        "Show connected accounts in user popouts and the DM sidebar"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Friends", "Appearance"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert_eq!(m.base.settings.len(), 2);
    assert_eq!(m.base.settings[0].key, "iconSize");
    assert_eq!(m.base.settings[0].label, "Icon Size");
    assert!(matches!(
        &m.base.settings[0].kind,
        SettingKind::Number(r) if r.default_val == 32.0 && r.min == 8.0 && r.max == 128.0 && r.step == 1.0 && r.unit == "px"
    ));
    assert_eq!(m.base.settings[1].key, "iconSpacing");
    assert_eq!(m.base.settings[1].label, "Icon Spacing");
    assert!(matches!(
        &m.base.settings[1].kind,
        SettingKind::Select(s) if s.default_val == "1" && s.options.len() == 3
    ));
    assert!(m.base.needs.contains(&Grant::UiSurface));
    assert!(m.needs_v2.contains(&GrantV2::DiscordRestIntercept));
    assert!(m.needs_v2.contains(&GrantV2::UiTapLayout));
    assert!(m.needs_v2.contains(&GrantV2::OpenUrl));
    assert!(m.needs_v2.contains(&GrantV2::ClipboardWrite));
    assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
    assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
    assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
    assert!(!m.hooks.contains(ImplementedHooks::URL_EVAL));
}

#[test]
fn url_builder_encodes_safely_and_rejects_injection_and_ssrf() {
    assert_eq!(
        build_connection_url("github", "1", "aerosstube"),
        Some("https://github.com/aerosstube".to_owned())
    );
    assert_eq!(
        build_connection_url("github", "1", "a/b?x=1#frag"),
        Some("https://github.com/a%2Fb%3Fx%3D1%23frag".to_owned())
    );
    assert_eq!(
        build_connection_url("steam", "76561198000000001", "player"),
        Some("https://steamcommunity.com/profiles/76561198000000001".to_owned())
    );
    // Reject non-SteamID64, traversal, arbitrary domain, mastodon, control/BiDi chars.
    assert_eq!(build_connection_url("steam", "12345", "player"), None);
    assert_eq!(build_connection_url("github", "1", ".."), None);
    assert_eq!(build_connection_url("github", "1", "bad\u{202E}name"), None);
    assert_eq!(build_connection_url("github", "1", "bad\r\nname"), None);
    assert_eq!(
        build_connection_url("domain", "evil.local", "127.0.0.1"),
        None
    );
    assert_eq!(
        build_connection_url("mastodon", "id", "user@127.0.0.1"),
        None
    );
    assert_eq!(percent_encode_segment("hello world"), Some("hello%20world".to_owned()));

    // Direct URL validation rejects http, userinfo, port, backslash, localhost, evil host.
    assert!(validate_connection_url("https://github.com/aerosstube"));
    assert!(!validate_connection_url("http://github.com/aerosstube"));
    assert!(!validate_connection_url("https://user@github.com/aerosstube"));
    assert!(!validate_connection_url("https://github.com:443/aerosstube"));
    assert!(!validate_connection_url("https://github.com\\evil"));
    assert!(!validate_connection_url("https://127.0.0.1/aerosstube"));
    assert!(!validate_connection_url("https://evil.example/github.com"));
}

#[test]
fn intercepts_profiles_renders_buttons_and_handles_click() {
    let mut h = TestHarnessV2::<ShowConnections>::new();
    h.enable().expect("enable");
    assert_eq!(
        h.host().rest_intercept_subs,
        vec![RestInterceptClass::UserProfile]
    );
    assert_eq!(h.host().ui_targets, connections_ui_targets());
    assert!(!h.host().url_intercept);

    assert_eq!(
        h.dispatch_rest_intercept(&profile_ev(
            200,
            json!({
                "user": { "id": USER_1, "global_name": "Alice" },
                "connected_accounts": [
                    { "type": "github", "id": "42", "name": "alice-gh", "verified": true },
                    { "type": "domain", "id": "example.com", "name": "example.com", "verified": false },
                    { "type": "github", "id": "99", "name": "bad\u{0000}name", "verified": false }
                ]
            })
        )),
        Verdict::Pass
    );
    let cached = h.plugin().cache().get(USER_1).expect("cached user");
    assert_eq!(cached.accounts.len(), 2);
    assert_eq!(
        cached.accounts[0].profile_url.as_deref(),
        Some("https://github.com/alice-gh")
    );
    assert_eq!(cached.accounts[1].profile_url, None);

    // Non-200 status ignored.
    h.dispatch_rest_intercept(&profile_ev(
        404,
        json!({
            "user": { "id": "100000000000000099", "username": "missing" },
            "connected_accounts": [{ "type": "github", "id": "1", "name": "x" }]
        }),
    ));
    assert_eq!(h.plugin().cache().len(), 1);

    // UI renders IconButton row on DM sidebar and profile nodes with configured spacing.
    h.set_setting("iconSpacing", SettingValue::String("2".to_owned()));
    let ops = h.dispatch_ui(&node(&format!("rail-dm-{DM_1}-{USER_1}")));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Row(spec)) => {
            assert_eq!(spec.gap_px, Some(10.0));
            assert_eq!(spec.children.len(), 2);
            assert!(matches!(
                &spec.children[0],
                UiLeafElement::IconButton(b) if b.icon_name == "Code" && b.active
            ));
        }
        other => panic!("unexpected op: {other:?}"),
    }

    // Clicking verified link opens it; clicking unsafe https URL is rejected.
    h.dispatch_ui_action(&UiActionEvent {
        action_id: "show-connections-click".to_owned(),
        target_id: Some(USER_1.to_owned()),
        payload_json: Some("https://github.com/alice-gh".to_owned()),
    });
    assert_eq!(h.host().open_urls, vec!["https://github.com/alice-gh"]);
    assert!(h.host().clipboard_writes.is_empty());
    assert!(!h.host().url_intercept);

    h.dispatch_ui_action(&UiActionEvent {
        action_id: "show-connections-click".to_owned(),
        target_id: Some(USER_1.to_owned()),
        payload_json: Some("https://evil.example/payload".to_owned()),
    });
    assert_eq!(h.host().open_urls.len(), 1);
    assert!(h.host().clipboard_writes.is_empty());

    // Clicking non-URL connection copies `label: name`.
    h.dispatch_ui_action(&UiActionEvent {
        action_id: "show-connections-click".to_owned(),
        target_id: Some(USER_1.to_owned()),
        payload_json: Some("Domain: example.com".to_owned()),
    });
    assert_eq!(h.host().clipboard_writes, vec!["Domain: example.com"]);

    // Disable clears cache, subscriptions, targets, and snapshot.
    h.disable();
    assert_eq!(h.plugin().cache().len(), 0);
    assert!(h.host().rest_intercept_subs.is_empty());
    assert!(h.host().ui_targets.is_empty());
    assert!(!h.host().panel_snapshots.contains_key(PANEL_ID));
    assert!(!h.host().url_intercept);
}

#[test]
fn clamps_long_utf8_tooltip_to_256_bytes() {
    let mut h = TestHarnessV2::<ShowConnections>::new();
    h.enable().expect("enable");
    // 32 four-byte emojis = 128 UTF-8 bytes; percent-encoded reddit URL = 412 bytes.
    // Raw tooltip exceeds host MAX_UI_ELEMENT_TEXT_BYTES (512 B).
    let long_name = "🦀".repeat(40);
    h.dispatch_rest_intercept(&profile_ev(
        200,
        json!({
            "user": { "id": USER_1, "username": "crab" },
            "connected_accounts": [
                { "type": "reddit", "id": "1", "name": long_name, "verified": true }
            ]
        }),
    ));
    let cached = h.plugin().cache().get(USER_1).expect("cached user");
    let acc = &cached.accounts[0];
    let url = acc.profile_url.as_deref().expect("reddit profile url");
    let raw_tooltip = format!("{} — {} (click to open link: {url})", acc.label, acc.name);
    assert!(
        raw_tooltip.len() > 512,
        "test fixture should exceed 512 B, got {}",
        raw_tooltip.len()
    );

    let ops = h.dispatch_ui(&node(&format!("profile-body-{USER_1}")));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Row(spec)) => {
            assert_eq!(spec.children.len(), 1);
            match &spec.children[0] {
                UiLeafElement::IconButton(btn) => {
                    let tip = btn.tooltip.as_deref().expect("button tooltip");
                    assert!(tip.len() <= 256, "tooltip len {} > 256", tip.len());
                    assert!(std::str::from_utf8(tip.as_bytes()).is_ok());
                    assert!(tip.starts_with("Reddit — "));
                }
                other => panic!("unexpected leaf: {other:?}"),
            }
        }
        other => panic!("unexpected op: {other:?}"),
    }

    let badge = h
        .host()
        .v1
        .badges
        .values()
        .next()
        .expect("connection badge");
    let badge_tip = badge.tooltip.as_deref().expect("badge tooltip");
    assert!(badge_tip.len() <= 256, "badge tooltip len {} > 256", badge_tip.len());
    assert!(std::str::from_utf8(badge_tip.as_bytes()).is_ok());
}

#[test]
fn enforces_user_cache_bound() {
    let mut h = TestHarnessV2::<ShowConnections>::new();
    h.enable().expect("enable");
    for i in 0..(MAX_CACHED_USERS + 40) {
        let uid = format!("{:018}", 700_000_000_000_000_000u64 + i as u64);
        h.dispatch_rest_intercept(&profile_ev(
            200,
            json!({
                "user": { "id": uid, "username": format!("u{i}") },
                "connected_accounts": [{ "type": "github", "id": "1", "name": format!("g{i}") }]
            }),
        ));
    }
    assert_eq!(h.plugin().cache().len(), MAX_CACHED_USERS);
    // Oldest user evicted.
    assert!(h.plugin().cache().get("700000000000000000").is_none());
    // Latest user retained.
    let latest = format!("{:018}", 700_000_000_000_000_000u64 + (MAX_CACHED_USERS + 39) as u64);
    assert!(h.plugin().cache().get(&latest).is_some());
}

#[test]
fn open_url_error_falls_back_to_clipboard() {
    let mut h = TestHarnessV2::<ShowConnections>::new();
    h.enable().expect("enable");
    h.host_mut().grants_v2.remove(&GrantV2::OpenUrl);

    h.dispatch_ui_action(&UiActionEvent {
        action_id: "show-connections-click".to_owned(),
        target_id: Some(USER_1.to_owned()),
        payload_json: Some("https://github.com/alice-gh".to_owned()),
    });
    assert!(h.host().open_urls.is_empty());
    assert_eq!(h.host().clipboard_writes, vec!["https://github.com/alice-gh"]);
}

#[test]
fn emits_no_duplicates_for_nonzero_target_or_nested_profile_body() {
    assert_eq!(
        connections_ui_targets(),
        vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            "profile-body".to_owned()
        ))]
    );

    let mut h = TestHarnessV2::<ShowConnections>::new();
    h.enable().expect("enable");
    h.dispatch_rest_intercept(&profile_ev(
        200,
        json!({
            "user": { "id": USER_1, "global_name": "Alice" },
            "connected_accounts": [
                { "type": "github", "id": "42", "name": "alice-gh", "verified": true }
            ]
        }),
    ));

    let member_ancestor = UiAncestorInfo {
        id_name: Some(format!("member-row-{USER_1}-0")),
        id_number: None,
        automation_id: None,
        label: None,
    };
    let mut anchor = node("profile-body");
    anchor.ancestors = vec![member_ancestor.clone()];
    assert_eq!(h.dispatch_ui(&anchor).len(), 1);

    let mut nonzero_idx = anchor.clone();
    nonzero_idx.matched_target_idx = 1;
    assert!(h.dispatch_ui(&nonzero_idx).is_empty());

    let mut nested_by_id = anchor.clone();
    nested_by_id.ancestors = vec![
        UiAncestorInfo {
            id_name: Some("profile-body".to_owned()),
            id_number: None,
            automation_id: None,
            label: None,
        },
        member_ancestor.clone(),
    ];
    assert!(h.dispatch_ui(&nested_by_id).is_empty());

    let mut nested_by_automation = anchor;
    nested_by_automation.ancestors = vec![
        UiAncestorInfo {
            id_name: None,
            id_number: None,
            automation_id: Some("profile-body".to_owned()),
            label: None,
        },
        member_ancestor,
    ];
    assert!(h.dispatch_ui(&nested_by_automation).is_empty());
}
