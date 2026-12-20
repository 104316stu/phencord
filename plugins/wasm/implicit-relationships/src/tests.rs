//! Unit tests for `implicitRelationships`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    GatewayEvent, Grant, GrantV2, ImplementedHooks, SettingKind, SettingValue, UiActionEvent,
    UiElement, UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget, Verdict,
};
use serde_json::{json, Value};

use crate::{
    extract_user_id_from_node, implicit_ui_targets, ImplicitRelationships, MAX_RELATIONSHIPS,
    MAX_TRACKED_USERS, PANEL_ID,
};

const SELF_ID: &str = "100000000000000001";
const ALICE_ID: &str = "100000000000000002";
const BOB_ID: &str = "100000000000000003";
const CAROL_ID: &str = "100000000000000004";
const FRIEND_ID: &str = "100000000000000005";
const BLOCKED_ID: &str = "100000000000000006";
const GUILD_1: &str = "200000000000000001";
const GUILD_2: &str = "200000000000000002";
const DM_CH_1: &str = "300000000000000001";
const GROUP_CH_1: &str = "300000000000000002";
const GUILD_CH_1: &str = "300000000000000003";

fn gw(name: &str, payload: Value) -> GatewayEvent {
    GatewayEvent {
        name: name.to_owned(),
        payload_json: payload.to_string(),
        current_user_id: Some(SELF_ID.to_owned()),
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
    let m = ImplicitRelationships::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "implicitRelationships");
    assert_eq!(m.base.name, "ImplicitRelationships");
    assert_eq!(
        m.base.description,
        "Shows your implicit relationships in the Friends tab."
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Friends", "Servers"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert_eq!(m.base.settings.len(), 1);
    let s = &m.base.settings[0];
    assert_eq!(s.key, "sortByAffinity");
    assert_eq!(s.label, "Sort By Affinity");
    assert_eq!(
        s.description,
        "Whether to sort implicit relationships by their affinity to you."
    );
    assert_eq!(s.kind, SettingKind::Bool(true));
    assert!(s.requires_restart);
    assert!(m.base.needs.contains(&Grant::Gateway));
    assert!(m.base.needs.contains(&Grant::OutgoingMessage));
    assert!(m.base.needs.contains(&Grant::UiSurface));
    assert!(m.base.needs.contains(&Grant::Time));
    assert!(m.gateway_events.iter().any(|e| e == "RELATIONSHIP_UPDATE"));
    assert!(m.needs_v2.contains(&GrantV2::UiTapLayout));
    assert!(m.needs_v2.contains(&GrantV2::SettingsPanelSnapshot));
    assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
    assert!(m.hooks.contains(ImplementedHooks::OUTGOING_MESSAGE));
    assert!(m.hooks.contains(ImplementedHooks::UI_LAYOUT));
    assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
}

#[test]
fn computes_affinity_and_excludes_self_friends_and_blocked() {
    let mut h = TestHarnessV2::<ImplicitRelationships>::new();
    h.enable().expect("enable");
    h.dispatch_gateway(&gw(
        "READY",
        json!({
            "user": { "id": SELF_ID, "username": "me" },
            "users": [
                { "id": ALICE_ID, "global_name": "Zoe" },
                { "id": BOB_ID, "username": "bob" },
                { "id": CAROL_ID, "username": "carol" },
                { "id": FRIEND_ID, "username": "friend" },
                { "id": BLOCKED_ID, "username": "blocked" }
            ],
            "relationships": [
                { "id": FRIEND_ID, "type": 1 },
                { "id": BLOCKED_ID, "type": 2 },
                { "id": CAROL_ID, "type": 3 }
            ],
            "private_channels": [
                { "id": DM_CH_1, "type": 1, "recipient_ids": [ALICE_ID, FRIEND_ID] },
                { "id": GROUP_CH_1, "type": 3, "recipient_ids": [BOB_ID, BLOCKED_ID] }
            ],
            "guilds": [
                {
                    "id": GUILD_1,
                    "members": [
                        { "user": { "id": ALICE_ID } },
                        { "user": { "id": CAROL_ID } },
                        { "user": { "id": FRIEND_ID } }
                    ]
                }
            ]
        }),
    ));

    // Zoe (ALICE_ID): 1 DM (50) + 1 guild (10) = 60
    // bob (BOB_ID): 1 group DM (20) = 20
    // carol (CAROL_ID): incoming req (not friend/blocked) + 1 guild (10) = 10
    let sorted = h.plugin().tracker().ranked_implicit(true);
    let ids: Vec<&str> = sorted.iter().map(|c| c.user_id.as_str()).collect();
    assert_eq!(ids, vec![ALICE_ID, BOB_ID, CAROL_ID]);
    assert_eq!(sorted[0].score, 60);
    assert_eq!(sorted[1].score, 20);
    assert_eq!(sorted[2].score, 10);

    // Non-affinity mode sorts alphabetically by display name (bob, carol, Zoe).
    let alpha = h.plugin().tracker().ranked_implicit(false);
    let alpha_names: Vec<&str> = alpha.iter().map(|c| c.display_name.as_str()).collect();
    assert_eq!(alpha_names, vec!["bob", "carol", "Zoe"]);

    // Adding a message + mention in guild boosts CAROL above BOB.
    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        json!({
            "channel_id": GUILD_CH_1,
            "guild_id": GUILD_1,
            "author": { "id": CAROL_ID, "username": "carol" },
            "mentions": [{ "id": SELF_ID }]
        }),
    ));
    // carol: 10 + 3 + 12 = 25
    assert_eq!(h.plugin().tracker().score_for(CAROL_ID), Some(25));
    // DM reply from self boosts ALICE by +15
    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        json!({
            "channel_id": DM_CH_1,
            "author": { "id": SELF_ID, "username": "me" }
        }),
    ));
    assert_eq!(h.plugin().tracker().score_for(ALICE_ID), Some(75));

    // Friending ALICE via RELATIONSHIP_ADD excludes her; removing restores her.
    h.dispatch_gateway(&gw(
        "RELATIONSHIP_ADD",
        json!({ "id": ALICE_ID, "type": 1 }),
    ));
    assert_eq!(h.plugin().tracker().score_for(ALICE_ID), None);
    h.dispatch_gateway(&gw("RELATIONSHIP_REMOVE", json!({ "id": ALICE_ID })));
    assert_eq!(h.plugin().tracker().score_for(ALICE_ID), Some(75));

    // RELATIONSHIP_UPDATE updates relationship type (e.g., pending -> friend -> excluded).
    h.dispatch_gateway(&gw(
        "RELATIONSHIP_UPDATE",
        json!({ "id": ALICE_ID, "type": 1 }),
    ));
    assert_eq!(h.plugin().tracker().score_for(ALICE_ID), None);
    h.dispatch_gateway(&gw(
        "RELATIONSHIP_UPDATE",
        json!({ "id": ALICE_ID, "type": 3 }),
    ));
    assert_eq!(h.plugin().tracker().score_for(ALICE_ID), Some(75));

    // Incremental GUILD_CREATE adds shared guild to BOB.
    h.dispatch_gateway(&gw(
        "GUILD_CREATE",
        json!({
            "id": GUILD_2,
            "members": [{ "user": { "id": BOB_ID, "username": "bob" } }]
        }),
    ));
    assert_eq!(h.plugin().tracker().score_for(BOB_ID), Some(30));
}

#[test]
fn slash_command_and_ui_surfaces_and_disable_cleanup() {
    let mut h = TestHarnessV2::<ImplicitRelationships>::new();
    h.enable().expect("enable");
    assert_eq!(h.host().ui_targets, implicit_ui_targets());
    assert!(implicit_ui_targets().contains(&UiTarget::Leaf(
        UiLeafTarget::IdOrAutomationPrefix("friends-row-".to_owned())
    )));

    h.dispatch_gateway(&gw(
        "CHANNEL_CREATE",
        json!({
            "id": DM_CH_1,
            "type": 1,
            "recipients": [{ "id": ALICE_ID, "username": "alice" }]
        }),
    ));

    // Normal message passes untouched.
    assert_eq!(
        h.dispatch_outgoing(&json!({ "content": "hello world", "channel_id": GUILD_CH_1 }).to_string()),
        Verdict::Pass
    );
    // Unrelated slash command passes untouched.
    assert_eq!(
        h.dispatch_outgoing(&json!({ "content": "/help", "channel_id": GUILD_CH_1 }).to_string()),
        Verdict::Pass
    );
    // Command blocks and emits local notice.
    assert_eq!(
        h.dispatch_outgoing(
            &json!({ "content": "/implicit-relationships 5", "channel_id": GUILD_CH_1 }).to_string()
        ),
        Verdict::Block
    );
    assert_eq!(h.host().v1.local_notices.len(), 1);
    assert!(h.host().v1.local_notices[0].1.contains("alice"));
    assert!(h.host().v1.local_notices[0].1.contains("score 50"));

    // No channel_id falls back to typed toast.
    assert_eq!(
        h.dispatch_outgoing(&json!({ "content": "/implicit-relationships" }).to_string()),
        Verdict::Block
    );
    assert!(!h.host().typed_toasts.is_empty());

    // Setting change republishes panel snapshot.
    h.set_setting("sortByAffinity", SettingValue::Bool(false));
    let snap = h
        .host()
        .panel_snapshots
        .get(PANEL_ID)
        .expect("panel snapshot");
    assert!(snap.contains("\"sortByAffinity\":false"));

    // on_ui renders badge on matching row and ignores member-row-host-*.
    assert_eq!(
        extract_user_id_from_node(&node(&format!("member-row-host-{ALICE_ID}-0"))),
        None
    );
    let ops = h.dispatch_ui(&node(&format!("rail-dm-{DM_CH_1}-{ALICE_ID}")));
    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0],
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t))) if t.text == "Affinity 50"
    ));

    // Clicking panel item fires typed toast.
    let toast_before = h.host().typed_toasts.len();
    h.dispatch_ui_action(&UiActionEvent {
        action_id: "implicit-relationships-show-list".to_owned(),
        target_id: None,
        payload_json: None,
    });
    assert_eq!(h.host().typed_toasts.len(), toast_before + 1);

    // Disable clears all registrations and state.
    h.disable();
    assert!(h.host().ui_targets.is_empty());
    assert!(h.host().panel_snapshots.is_empty());
    assert!(h.host().v1.badges.is_empty());
    assert!(h.host().v1.panel_items.is_empty());
    assert_eq!(h.plugin().tracker().tracked_signal_count(), 0);
}

#[test]
fn bounds_caches_and_ignores_bots_and_invalid_payloads() {
    let mut h = TestHarnessV2::<ImplicitRelationships>::new();
    h.enable().expect("enable");

    let mut members = Vec::new();
    for i in 0..(MAX_TRACKED_USERS + 50) {
        let id = format!("{:018}", 500_000_000_000_000_000u64 + i as u64);
        members.push(json!({ "user": { "id": id, "username": format!("u{i}") } }));
    }
    // Bot and invalid snowflake must be ignored.
    members.push(json!({ "user": { "id": "not-a-snowflake", "username": "bad" } }));
    members.push(json!({ "user": { "id": ALICE_ID, "username": "bot", "bot": true } }));

    for chunk in members.chunks(200) {
        h.dispatch_gateway(&gw(
            "GUILD_CREATE",
            json!({
                "id": GUILD_1,
                "members": chunk
            }),
        ));
    }
    assert!(h.plugin().tracker().tracked_signal_count() <= MAX_TRACKED_USERS);
    assert_eq!(h.plugin().tracker().score_for(ALICE_ID), None);

    // Relationship cap enforced.
    for i in 0..(MAX_RELATIONSHIPS + 30) {
        let id = format!("{:018}", 600_000_000_000_000_000u64 + i as u64);
        h.dispatch_gateway(&gw("RELATIONSHIP_ADD", json!({ "id": id, "type": 1 })));
    }
    assert_eq!(h.plugin().tracker().relationship_count(), MAX_RELATIONSHIPS);

    // Malformed JSON and multibyte names do not panic.
    h.dispatch_gateway(&GatewayEvent {
        name: "READY".to_owned(),
        payload_json: "{broken".to_owned(),
        current_user_id: None,
    });
    let long_utf8 = "🦀".repeat(100);
    h.dispatch_gateway(&gw(
        "CHANNEL_CREATE",
        json!({
            "id": DM_CH_1,
            "type": 1,
            "recipients": [{ "id": BOB_ID, "global_name": long_utf8 }]
        }),
    ));
    let bob = h
        .plugin()
        .tracker()
        .ranked_implicit(true)
        .into_iter()
        .find(|c| c.user_id == BOB_ID)
        .expect("bob");
    assert!(bob.display_name.len() <= 128);
}

#[test]
fn throttles_message_create_surface_syncs_and_flushes_after_interval() {
    let mut h = TestHarnessV2::<ImplicitRelationships>::new();
    h.host_mut().v1.unix_ms = 10_000;
    h.enable().expect("enable");
    // Advance past the initial 5s window started by enable_v2 so the first message syncs.
    h.host_mut().v1.unix_ms = 15_000;
    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        json!({
            "channel_id": GUILD_CH_1,
            "guild_id": GUILD_1,
            "author": { "id": ALICE_ID, "username": "alice" }
        }),
    ));
    let snap_first = h.host().panel_snapshots.get(PANEL_ID).expect("snapshot");
    assert!(snap_first.contains("\"score\":13"));

    // Within 5s window: tracker still increments score, but panel snapshot is not rewritten.
    h.host_mut().v1.unix_ms = 16_000;
    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        json!({
            "channel_id": GUILD_CH_1,
            "guild_id": GUILD_1,
            "author": { "id": ALICE_ID, "username": "alice" }
        }),
    ));
    assert_eq!(h.plugin().tracker().score_for(ALICE_ID), Some(16)); // 10 guild + 2*3 msgs
    let snap_throttled = h
        .host()
        .panel_snapshots
        .get(PANEL_ID)
        .expect("snapshot")
        .clone();
    assert!(snap_throttled.contains("\"score\":13"));

    // After interval elapses, next MESSAGE_CREATE flushes panel snapshot.
    h.host_mut().v1.unix_ms = 21_000;
    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        json!({
            "channel_id": GUILD_CH_1,
            "guild_id": GUILD_1,
            "author": { "id": ALICE_ID, "username": "alice" }
        }),
    ));
    let snap_flushed = h.host().panel_snapshots.get(PANEL_ID).expect("snapshot");
    assert!(snap_flushed.contains("\"score\":19"));
}
