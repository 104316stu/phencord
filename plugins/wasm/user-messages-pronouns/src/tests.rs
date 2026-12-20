//! Unit tests for `UserMessagesPronouns` (`@0.2.0`).

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    GrantV2, HttpResponseEvent, ImplementedHooks, PluginV2, RestInterceptClass,
    RestInterceptEvent, RestResponse, RestRoute, SettingKind, SettingValue, UiElement,
    UiLeafElement, UiNodeSnapshot, UiOp, Verdict,
};
use serde_json::json;

use crate::parse::{
    build_pronoundb_url, clamp_tooltip, format_pronouns, parse_incoming_meta, parse_pronoundb_v2,
    parse_user_profile_pronouns, MAX_MSG_AUTHORS, MAX_TOOLTIP_BYTES,
};
use crate::{parse_message_id_from_badge_anchor, UserMessagesPronouns};

fn badge_node(anchor: &str) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some(anchor.to_owned()),
        id_number: None,
        automation_id: Some(anchor.to_owned()),
        label: None,
        child_count: 0,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors: Vec::new(),
    }
}

#[test]
fn manifest_matches_catalog() {
    let m = <UserMessagesPronouns as PluginV2>::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "userMessagesPronouns");
    assert_eq!(m.base.name, "UserMessagesPronouns");
    assert_eq!(m.base.tags, vec!["Chat", "Appearance"]);
    assert!(m.base.dependencies.is_empty());
    assert!(m.needs_v2.contains(&GrantV2::HttpFetch));
    assert!(m.needs_v2.contains(&GrantV2::DiscordRestIntercept));
    assert!(m.needs_v2.contains(&GrantV2::DiscordRestRead));
    assert!(m.hooks.contains(ImplementedHooks::HTTP_RESPONSE));

    let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, vec!["pronounsFormat", "showSelf"]);
    match &m.base.settings[0].kind {
        SettingKind::Select(spec) => {
            assert_eq!(spec.default_val, "LOWERCASE");
            let vals: Vec<&str> = spec.options.iter().map(|o| o.value.as_str()).collect();
            assert_eq!(vals, vec!["LOWERCASE", "CAPITALIZED"]);
        }
        other => panic!("expected select, got {other:?}"),
    }
}

#[test]
fn parsers_and_formatter_handle_discord_and_pronoundb_v2() {
    assert_eq!(
        parse_message_id_from_badge_anchor("username-badges-140000000000000010"),
        Some("140000000000000010".to_owned())
    );
    assert!(parse_message_id_from_badge_anchor("username-badges-short").is_none());

    let profile = json!({
        "user": {"id": "110000000000000001"},
        "user_profile": {"pronouns": "she/her\u{202E}"},
        "mutual_guilds": [{"id": "1"}]
    })
    .to_string();
    assert_eq!(
        parse_user_profile_pronouns(&profile),
        Some(("110000000000000001".to_owned(), Some("she/her".to_owned())))
    );

    let pdb = json!({
        "110000000000000002": {"sets": {"en": ["he", "they"], "fr": ["il"]}},
        "110000000000000003": {"sets": {"en": ["she"]}},
        "110000000000000004": {"sets": {}},
        "not-a-snowflake": {"sets": {"en": ["it"]}}
    })
    .to_string();
    let rows = parse_pronoundb_v2(pdb.as_bytes());
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].1.as_deref(), Some("he/they"));
    assert_eq!(rows[1].1.as_deref(), Some("she/her"));
    assert_eq!(rows[2].1, None);

    assert_eq!(format_pronouns("HE/THEY", "LOWERCASE"), "he/they");
    assert_eq!(format_pronouns("he/they", "CAPITALIZED"), "He/They");
    assert_eq!(
        build_pronoundb_url(&["110000000000000002".to_owned(), "bad".to_owned()]).as_deref(),
        Some("https://pronoundb.org/api/v2/lookup?platform=discord&ids=110000000000000002")
    );
    assert!(clamp_tooltip(&"p".repeat(400)).len() <= MAX_TOOLTIP_BYTES);
}

#[test]
fn maps_msg_authors_prefers_native_pronouns_falls_back_to_pronoundb_and_honors_show_self() {
    let mut h = TestHarnessV2::<UserMessagesPronouns>::new();
    h.host_mut().v1.current_user_id = Some("110000000000000099".to_owned());
    h.enable().unwrap();
    assert_eq!(
        h.host().rest_intercept_subs,
        vec![RestInterceptClass::UserProfile]
    );
    assert_eq!(h.host().ui_targets.len(), 1);

    // Crucial invariant: `username-badges-<uid>` with NO `msg_authors` entry MUST emit nothing and fetch nothing!
    let unmapped_ops = h.dispatch_ui(&badge_node("username-badges-110000000000000001"));
    assert!(unmapped_ops.is_empty());
    assert!(h.host().http_requests.is_empty());

    // Incoming message indexes `msg_id -> author_id` and triggers PronounDB lookup.
    let msg = json!({
        "id": "140000000000000001",
        "author": {"id": "110000000000000001"}
    })
    .to_string();
    assert_eq!(h.dispatch_incoming(&msg), Verdict::Pass);
    assert_eq!(
        h.plugin().author_for_message("140000000000000001"),
        Some("110000000000000001")
    );
    assert_eq!(h.host().http_requests.len(), 1);
    let (http_id, req) = h.host().http_requests[0].clone();
    assert_eq!(
        req.url,
        "https://pronoundb.org/api/v2/lookup?platform=discord&ids=110000000000000001"
    );

    h.dispatch_http_response(&HttpResponseEvent {
        req_id: http_id,
        status: 200,
        headers: Vec::new(),
        body: json!({"110000000000000001": {"sets": {"en": ["they"]}}})
            .to_string()
            .into_bytes(),
        error: None,
    });
    assert_eq!(
        h.plugin().cached_pronouns("110000000000000001"),
        Some("they/them")
    );

    let ops = h.dispatch_ui(&badge_node("username-badges-140000000000000001"));
    assert!(matches!(
        &ops[0],
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t))) if t.text == "they/them"
    ));

    // Capitalized formatting setting.
    h.set_setting("pronounsFormat", SettingValue::String("CAPITALIZED".to_owned()));
    let cap_ops = h.dispatch_ui(&badge_node("username-badges-140000000000000001"));
    assert!(matches!(
        &cap_ops[0],
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t))) if t.text == "They/Them"
    ));

    // Discord native UserProfile REST intercept overrides PronounDB value.
    h.dispatch_rest_intercept(&RestInterceptEvent {
        class: RestInterceptClass::UserProfile,
        status_code: 200,
        channel_id: None,
        guild_id: None,
        body_json: json!({
            "user": {"id": "110000000000000001"},
            "user_profile": {"pronouns": "she/they"}
        })
        .to_string(),
    });
    assert_eq!(
        h.plugin().cached_pronouns("110000000000000001"),
        Some("she/they")
    );

    // Self user hidden when showSelf = false.
    let self_msg = json!({
        "id": "140000000000000099",
        "author": {"id": "110000000000000099", "pronouns": "he/him"}
    })
    .to_string();
    h.dispatch_incoming(&self_msg);
    h.set_setting("showSelf", SettingValue::Bool(false));
    assert!(h
        .dispatch_ui(&badge_node("username-badges-140000000000000099"))
        .is_empty());

    // GetUserProfile response path falls back to PronounDB if native pronouns empty.
    let mut host = phencord_sdk::testing::MockHostV2::for_plugin::<UserMessagesPronouns>();
    let mut p = UserMessagesPronouns::default();
    p.enable_v2(&mut phencord_sdk::CxV2::new(&mut host)).unwrap();
    p.request_user_profile(&mut phencord_sdk::CxV2::new(&mut host), "110000000000000055");
    let (rest_id, route) = host.rest_requests[0].clone();
    assert!(matches!(route, RestRoute::GetUserProfile(uid, None) if uid == "110000000000000055"));
    p.on_rest_response(
        &mut phencord_sdk::CxV2::new(&mut host),
        rest_id,
        Ok(&RestResponse {
            status_code: 200,
            body_json: json!({"user": {"id": "110000000000000055"}, "user_profile": {"pronouns": ""}})
                .to_string(),
        }),
    );
    assert_eq!(host.http_requests.len(), 1);

    // Bounded cache eviction and disable cleanup.
    for i in 0..=(MAX_MSG_AUTHORS + 2) {
        let mid = format!("{}", 140_000_000_000_000_000u64 + i as u64);
        let uid = format!("{}", 110_000_000_000_000_000u64 + i as u64);
        let m = json!({"id": mid, "author": {"id": uid, "pronouns": "any"}}).to_string();
        h.dispatch_incoming(&m);
    }
    assert!(h.plugin().author_for_message("140000000000000000").is_none());
    h.disable();
    assert!(h.host().ui_targets.is_empty());
    assert!(h.host().rest_intercept_subs.is_empty());
}

#[test]
fn pronoundb_parser_skips_nulls_and_drains_after_limit() {
    let body = json!({
        "110000000000000010": {"sets": {"en": [null, "he", "they", "it", "she", "any"]}},
        "110000000000000011": {"sets": {"en": null}},
        "110000000000000012": {"sets": null}
    });
    let rows = parse_pronoundb_v2(body.to_string().as_bytes());
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].1.as_deref(), Some("he/they/it"));
    assert_eq!(rows[1].1, None);
    assert_eq!(rows[2].1, None);
}

#[test]
fn parsers_stay_aligned_on_wrong_types() {
    let meta = parse_incoming_meta(
        r#"{"id":[1,2],"author":{"pronouns":{"x":1},"id":"110000000000000001"}}"#,
    )
    .unwrap();
    assert_eq!(meta.msg_id, None);
    assert_eq!(meta.author_id.as_deref(), Some("110000000000000001"));
    assert_eq!(meta.pronouns, None);

    let profile = json!({
        "id": {"bad": 1},
        "user": {"pronouns": [1], "id": "110000000000000002"},
        "user_profile": ["bad"]
    })
    .to_string();
    assert_eq!(
        parse_user_profile_pronouns(&profile),
        Some(("110000000000000002".to_owned(), None))
    );

    let pdb = json!({
        "110000000000000010": "not-an-object",
        "110000000000000011": {"sets": [1, 2]},
        "110000000000000012": {"sets": {"en": {"bad": 1}}},
        "110000000000000013": {"sets": {"en": [{"x": 1}, 42, "she"]}}
    });
    let rows = parse_pronoundb_v2(pdb.to_string().as_bytes());
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].1, None);
    assert_eq!(rows[1].1, None);
    assert_eq!(rows[2].1, None);
    assert_eq!(rows[3].1.as_deref(), Some("she/her"));
}
