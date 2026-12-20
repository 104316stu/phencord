//! Unit tests for `USRBG` (`@0.2.0`).

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    Grant, GrantV2, HttpResponseEvent, ImplementedHooks, PluginV2, RestInterceptClass,
    RestInterceptEvent, SettingKind, SettingValue, UiAncestorInfo, UiElement, UiLeafElement,
    UiNodeSnapshot, UiOp,
};
use serde_json::json;

use crate::db::{
    clamp_tooltip, parse_profile_banner, parse_usrbg_database, sanitize_https_url,
    MAX_TOOLTIP_BYTES, MAX_USRBG_ENTRIES,
};
use crate::{Usrbg, UsrbgSettings};

fn profile_node(uid: &str) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: 0,
        id_name: Some("profile-body".to_owned()),
        id_number: None,
        automation_id: Some("profile-body".to_owned()),
        label: None,
        child_count: 0,
        background_rgba: None,
        view_id: None,
        nearest_id: None,
        ancestors: vec![UiAncestorInfo {
            id_name: Some(format!("user-profile-{uid}")),
            id_number: None,
            automation_id: None,
            label: None,
        }],
    }
}

#[test]
fn manifest_matches_catalog() {
    let m = <Usrbg as PluginV2>::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "usrbg");
    assert_eq!(m.base.name, "USRBG");
    assert_eq!(m.base.tags, vec!["Appearance", "Customisation"]);
    assert!(m.base.dependencies.is_empty());
    assert!(m.needs_v2.contains(&GrantV2::HttpFetch));
    assert!(!m.base.needs.contains(&Grant::Gateway));
    assert!(m.hooks.contains(ImplementedHooks::HTTP_RESPONSE));

    let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, vec!["nitroFirst", "voiceBackground"]);
    assert!(!m.base.settings[0].requires_restart);
    assert!(m.base.settings[1].requires_restart);
    match &m.base.settings[0].kind {
        SettingKind::Select(spec) => {
            assert_eq!(spec.default_val, "true");
            let vals: Vec<&str> = spec.options.iter().map(|o| o.value.as_str()).collect();
            assert_eq!(vals, vec!["true", "false"]);
        }
        other => panic!("expected select, got {other:?}"),
    }
}

#[test]
fn parses_both_usrbg_shapes_enforces_url_and_capacity_bounds() {
    assert!(sanitize_https_url("http://evil.example/a.png").is_none());
    assert!(sanitize_https_url("https://user@evil.example/a.png").is_none());
    assert!(sanitize_https_url("https://evil.example/../secret").is_none());
    assert!(sanitize_https_url("https://cdn.example.org/b.png").is_some());

    let obj = json!({
        "endpoint": "https://usrbg.is-hardly.online",
        "prefix": "/user/",
        "users": {
            "110000000000000001": "abc123",
            "bad-id": "xyz",
            "110000000000000002": "../escape"
        },
        "extra": true
    });
    let parsed_obj = parse_usrbg_database(obj.to_string().as_bytes()).unwrap();
    assert_eq!(parsed_obj.banners.len(), 1);
    assert_eq!(
        parsed_obj
            .banners
            .get("110000000000000001")
            .map(String::as_str),
        Some("https://usrbg.is-hardly.online/user/110000000000000001?abc123")
    );

    let legacy = json!([
        {"uid": "110000000000000003", "img": "https://cdn.example.org/bg.gif"},
        {"uid": "110000000000000004", "img": "http://insecure.example.org/bg.gif"}
    ]);
    let parsed_arr = parse_usrbg_database(legacy.to_string().as_bytes()).unwrap();
    assert_eq!(parsed_arr.banners.len(), 1);

    // Capacity cap check.
    let mut big = String::from(r#"{"endpoint":"https://usrbg.is-hardly.online","prefix":"/","users":{"#);
    for i in 0..(MAX_USRBG_ENTRIES + 50) {
        if i > 0 {
            big.push(',');
        }
        big.push_str(&format!("\"{}\":\"e{i}\"", 110_000_000_000_000_000u64 + i as u64));
    }
    big.push_str("}}");
    let capped = parse_usrbg_database(big.as_bytes()).unwrap();
    assert_eq!(capped.banners.len(), MAX_USRBG_ENTRIES);
    assert!(clamp_tooltip(&"b".repeat(400)).len() <= MAX_TOOLTIP_BYTES);
}

#[test]
fn honors_nitro_first_voice_background_and_cleans_up() {
    let mut h = TestHarnessV2::<Usrbg>::new();
    h.enable().unwrap();
    assert_eq!(h.host().http_requests.len(), 1);
    let (req_id, req) = h.host().http_requests[0].clone();
    assert_eq!(req.url, "https://usrbg.is-hardly.online/users");
    assert_eq!(h.host().ui_targets.len(), 1);

    h.dispatch_http_response(&HttpResponseEvent {
        req_id,
        status: 200,
        headers: Vec::new(),
        body: json!({
            "endpoint": "https://usrbg.is-hardly.online",
            "prefix": "/user/",
            "users": {"110000000000000001": "tag1"}
        })
        .to_string()
        .into_bytes(),
        error: None,
    });
    assert_eq!(h.plugin().banner_count(), 1);

    // Native Nitro banner detected -> nitroFirst="true" hides USRBG banner.
    h.dispatch_rest_intercept(&RestInterceptEvent {
        class: RestInterceptClass::UserProfile,
        status_code: 200,
        channel_id: None,
        guild_id: None,
        body_json: json!({
            "user": {"id": "110000000000000001", "banner": "nitro_hash"}
        })
        .to_string(),
    });
    assert!(h.dispatch_ui(&profile_node("110000000000000001")).is_empty());

    // Switching nitroFirst to "false" lets USRBG win.
    h.set_setting("nitroFirst", SettingValue::String("false".to_owned()));
    let ops = h.dispatch_ui(&profile_node("110000000000000001"));
    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0],
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t))) if t.text == "USRBG Banner"
    ));
    assert!(h.host().v1.badges.contains_key("usrbg-active"));

    let s = UsrbgSettings {
        nitro_first: "false".to_owned(),
        voice_background: false,
    };
    assert!(h.plugin().resolve_banner("110000000000000001", &s).is_some());
    h.set_setting("voiceBackground", SettingValue::Bool(false));
    assert!(h.host().v1.css.as_deref().unwrap().contains("background-image: none"));

    h.disable();
    assert!(h.host().ui_targets.is_empty());
    assert!(h.host().rest_intercept_subs.is_empty());
    assert_eq!(h.plugin().banner_count(), 0);
}

#[test]
fn rejects_unsafe_prefix_and_endpoint_values() {
    for bad_prefix in [
        "user/",
        "//evil.example/",
        "/user/?next=1",
        "/user/#frag",
        "/user\\path/",
        "/user\"bad/",
        "/user'bad/",
        "/user/\n/",
        "/user/../admin/",
        "",
    ] {
        let payload = json!({
            "endpoint": "https://usrbg.is-hardly.online",
            "prefix": bad_prefix,
            "users": {"110000000000000001": "abc123"}
        });
        assert!(
            parse_usrbg_database(payload.to_string().as_bytes()).is_none(),
            "must reject prefix {bad_prefix:?}"
        );
    }

    for bad_endpoint in [
        "http://usrbg.is-hardly.online",
        "https://usrbg.is-hardly.online/a?x=1",
        "https://usrbg.is-hardly.online/a#frag",
        "https://usrbg.is-hardly.online/\"bad",
    ] {
        let payload = json!({
            "endpoint": bad_endpoint,
            "prefix": "/user/",
            "users": {"110000000000000001": "abc123"}
        });
        assert!(
            parse_usrbg_database(payload.to_string().as_bytes()).is_none(),
            "must reject endpoint {bad_endpoint:?}"
        );
    }

    let null_prefix = json!({
        "endpoint": "https://usrbg.is-hardly.online",
        "prefix": null,
        "users": {"110000000000000001": "abc123"}
    });
    let parsed = parse_usrbg_database(null_prefix.to_string().as_bytes()).unwrap();
    assert_eq!(
        parsed.banners.get("110000000000000001").map(String::as_str),
        Some("https://usrbg.is-hardly.online/110000000000000001?abc123")
    );
}

#[test]
fn parsers_drain_non_map_elements_and_wrong_typed_fields() {
    let legacy = json!([
        null,
        42,
        ["bad"],
        {"uid": [1, 2], "img": {"bad": 1}},
        {"uid": "110000000000000003", "img": "https://cdn.example.org/bg.gif"}
    ]);
    let parsed_legacy = parse_usrbg_database(legacy.to_string().as_bytes()).unwrap();
    assert_eq!(parsed_legacy.banners.len(), 1);
    assert!(parsed_legacy.banners.contains_key("110000000000000003"));

    let obj = json!({
        "endpoint": "https://usrbg.is-hardly.online",
        "prefix": "/user/",
        "users": {
            "110000000000000001": {"nested": [1]},
            "110000000000000002": "etag_ok"
        }
    });
    let parsed_obj = parse_usrbg_database(obj.to_string().as_bytes()).unwrap();
    assert_eq!(parsed_obj.banners.len(), 1);
    assert!(parsed_obj.banners.contains_key("110000000000000002"));

    let non_map_users = json!({
        "endpoint": "https://usrbg.is-hardly.online",
        "prefix": "/user/",
        "users": [1, 2]
    });
    let parsed_empty = parse_usrbg_database(non_map_users.to_string().as_bytes()).unwrap();
    assert!(parsed_empty.banners.is_empty());

    let profile = json!({
        "id": [1, 2],
        "banner": {"bad": 1},
        "user": {"id": "110000000000000009", "banner": "hash99"},
        "user_profile": ["bad"]
    })
    .to_string();
    assert_eq!(
        parse_profile_banner(&profile),
        Some(("110000000000000009".to_owned(), true))
    );
}
