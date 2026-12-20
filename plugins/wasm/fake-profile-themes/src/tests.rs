#![forbid(unsafe_code)]

use phencord_sdk::testing::{MockHostV2, TestHarnessV2};
use phencord_sdk::{
    Grant, GrantV2, RestInterceptClass, RestInterceptEvent, SelectChoice, SettingKind,
    SettingValue, ToastKind, UiActionEvent, UiElement, UiLeafElement, UiNodeSnapshot, UiOp,
    Verdict,
};

use super::{
    build_profile_css, decode_3y3, encode_3y3, encode_3y3_hex, parse_hex_rgb,
    parse_user_profile_theme, profile_targets, CachedProfileTheme, FakeProfileThemes,
    ProfileThemeCache, MAX_EMITTED_CSS_BYTES, MAX_PROFILE_BODY_BYTES, MAX_PROFILE_CACHE,
};

fn node_with_id(id_name: &str) -> UiNodeSnapshot {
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

fn profile_event(body_json: String, status_code: u16, class: RestInterceptClass) -> RestInterceptEvent {
    RestInterceptEvent {
        class,
        status_code,
        channel_id: None,
        guild_id: None,
        body_json,
    }
}

#[test]
fn manifest_matches_catalog_exactly() {
    let m2 = FakeProfileThemes::manifest_v2();
    let m = &m2.base;
    assert_eq!(m.abi_version, 2);
    assert_eq!(m.id, "fakeProfileThemes");
    assert_eq!(m.name, "FakeProfileThemes");
    assert_eq!(
        m.description,
        "Allows profile theming by hiding the colors in your bio thanks to invisible 3y3 encoding"
    );
    assert_eq!(m.authors, vec!["aerosstube"]);
    assert_eq!(m.tags, vec!["Appearance", "Customisation"]);
    assert!(!m.default_enabled);
    assert!(!m.requires_restart);
    assert!(m.dependencies.is_empty());

    assert!(m.needs.contains(&Grant::OutgoingMessage));
    assert!(m.needs.contains(&Grant::DynamicTheme));
    assert!(m.needs.contains(&Grant::Notifications));
    assert!(m.needs.contains(&Grant::UiSurface));
    assert!(m2.needs_v2.contains(&GrantV2::DiscordRestIntercept));
    assert!(m2.needs_v2.contains(&GrantV2::UiTapLayout));
    assert!(m2.needs_v2.contains(&GrantV2::ClipboardWrite));

    assert_eq!(m.settings.len(), 1);
    let def = &m.settings[0];
    assert_eq!(def.key, "nitroFirst");
    assert_eq!(def.label, "Nitro First");
    assert_eq!(def.description, "Default color source if both are present");
    assert!(!def.requires_restart);
    match &def.kind {
        SettingKind::Select(spec) => {
            assert_eq!(spec.default_val, "true");
            assert_eq!(
                spec.options,
                vec![
                    SelectChoice {
                        label: "Nitro colors".to_owned(),
                        value: "true".to_owned(),
                    },
                    SelectChoice {
                        label: "Fake colors".to_owned(),
                        value: "false".to_owned(),
                    },
                ]
            );
        }
        other => panic!("expected Select setting, got {other:?}"),
    }
}

#[test]
fn codec_roundtrips_3y3_including_bio_text() {
    for (p, a) in [
        (0x00_0000, 0x00_0000),
        (0xFF_FFFF, 0xFF_FFFF),
        (0x11_2233, 0xAA_BBCC),
        (0x58_65F2, 0xEB_459E),
    ] {
        let encoded = encode_3y3(p, a);
        assert!(encoded.chars().all(|c| (0xE0020..=0xE007E).contains(&(c as u32))));
        assert_eq!(decode_3y3(&encoded), Some((p, a)));

        let bio = format!("hello world ✨ {encoded} bye!");
        assert_eq!(decode_3y3(&bio), Some((p, a)));
    }

    let from_hex = encode_3y3_hex("#ABCDEF", "123456").unwrap();
    assert_eq!(decode_3y3(&from_hex), Some((0xAB_CDEF, 0x12_3456)));

    // Accepts optional space after comma inside encoded tag pair.
    let spaced: String = "[#1a2b3c, #4d5e6f]"
        .bytes()
        .filter_map(|b| char::from_u32(0xE0000 + u32::from(b)))
        .collect();
    assert_eq!(decode_3y3(&spaced), Some((0x1A_2B3C, 0x4D_5E6F)));
}

#[test]
fn codec_rejects_invalid_hex_and_corrupt_tags() {
    for bad in [
        "",
        "#",
        "#12",
        "#123",
        "#12345",
        "#1234567",
        "#gggggg",
        "12345z",
        "##112233",
        "red",
    ] {
        assert_eq!(parse_hex_rgb(bad), None, "should reject {bad:?}");
    }
    assert!(encode_3y3_hex("#123", "#445566").is_err());
    assert!(encode_3y3_hex("#112233", "#ZZZZZZ").is_err());

    let to_tags = |s: &str| -> String {
        s.bytes()
            .filter_map(|b| char::from_u32(0xE0000 + u32::from(b)))
            .collect()
    };

    // Missing brackets, missing `#`, missing comma, wrong hex lengths, invalid hex.
    for malformed in [
        "#112233,#445566",
        "[112233,#445566]",
        "[#112233,445566]",
        "[#112233]",
        "[#11223,#445566]",
        "[#112233,#4455667]",
        "[#gggggg,#445566]",
        "[#112233;#445566]",
    ] {
        assert_eq!(decode_3y3(&to_tags(malformed)), None, "should reject {malformed:?}");
    }

    // Corrupt tag codepoints (U+E0000 NUL, U+E0001 control, U+E007F cancel tag).
    let mut with_nul = to_tags("[#112233");
    with_nul.push(char::from_u32(0xE0000).unwrap());
    with_nul.push_str(&to_tags(",#445566]"));
    assert_eq!(decode_3y3(&with_nul), None);

    let mut with_cancel = to_tags("[#112233,#445566]");
    with_cancel.push(char::from_u32(0xE007F).unwrap());
    assert_eq!(decode_3y3(&with_cancel), None);

    // Interleaved non-tag character breaks the run.
    let mut interleaved = to_tags("[#112233,");
    interleaved.push('X');
    interleaved.push_str(&to_tags("#445566]"));
    assert_eq!(decode_3y3(&interleaved), None);

    // Overlong tag run is rejected safely.
    let overlong = to_tags(&format!("[#112233,#445566]{}", "a".repeat(80)));
    assert_eq!(decode_3y3(&overlong), None);

    // Valid run after a corrupt run still decodes cleanly.
    let mut mixed = to_tags("[#bad]");
    mixed.push(' ');
    mixed.push_str(&encode_3y3(0x01_0203, 0x04_0506));
    assert_eq!(decode_3y3(&mixed), Some((0x01_0203, 0x04_0506)));
}

#[test]
fn nitro_first_precedence_and_profile_parsing() {
    let fake_only = CachedProfileTheme {
        nitro_colors: None,
        fake_colors: Some((0x11_2233, 0x44_5566)),
    };
    let nitro_only = CachedProfileTheme {
        nitro_colors: Some((0xAA_BBCC, 0xDD_EEFF)),
        fake_colors: None,
    };
    let both = CachedProfileTheme {
        nitro_colors: Some((0xAA_BBCC, 0xDD_EEFF)),
        fake_colors: Some((0x11_2233, 0x44_5566)),
    };

    assert_eq!(fake_only.resolve(true), Some((0x11_2233, 0x44_5566)));
    assert_eq!(fake_only.resolve(false), Some((0x11_2233, 0x44_5566)));
    assert_eq!(nitro_only.resolve(true), Some((0xAA_BBCC, 0xDD_EEFF)));
    assert_eq!(nitro_only.resolve(false), Some((0xAA_BBCC, 0xDD_EEFF)));
    assert_eq!(both.resolve(true), Some((0xAA_BBCC, 0xDD_EEFF)));
    assert_eq!(both.resolve(false), Some((0x11_2233, 0x44_5566)));

    let encoded = encode_3y3(0x11_2233, 0x44_5566);
    let body = serde_json::json!({
        "user": { "id": "123456789012345678" },
        "user_profile": {
            "bio": format!("hi {encoded}"),
            "theme_colors": [0xAA_BBCC, 0xDD_EEFF]
        }
    })
    .to_string();
    let (uid, theme) = parse_user_profile_theme(&body).unwrap();
    assert_eq!(uid, "123456789012345678");
    assert_eq!(theme, both);

    // Out-of-range Nitro color integer (> 0xFFFFFF) is ignored while fake colors survive.
    let bad_nitro = serde_json::json!({
        "user": { "id": "123456789012345678" },
        "user_profile": {
            "bio": encoded,
            "theme_colors": [0x01_000000, 0x00_0000]
        }
    })
    .to_string();
    let (_, theme2) = parse_user_profile_theme(&bad_nitro).unwrap();
    assert_eq!(theme2.nitro_colors, None);
    assert_eq!(theme2.fake_colors, Some((0x11_2233, 0x44_5566)));

    // Guild member profile overrides user_profile when present.
    let g_enc = encode_3y3(0xFE_DCBA, 0x98_7654);
    let guild_body = serde_json::json!({
        "user": { "id": "123456789012345678" },
        "user_profile": { "bio": encode_3y3(0x11_2233, 0x44_5566) },
        "guild_member_profile": { "bio": g_enc }
    })
    .to_string();
    let (_, g_theme) = parse_user_profile_theme(&guild_body).unwrap();
    assert_eq!(g_theme.fake_colors, Some((0xFE_DCBA, 0x98_7654)));

    // Oversized or invalid snowflake payloads are ignored.
    let huge = " ".repeat(MAX_PROFILE_BODY_BYTES + 1);
    assert_eq!(parse_user_profile_theme(&huge), None);
    let bad_uid = serde_json::json!({
        "user": { "id": "not-a-snowflake" },
        "user_profile": { "bio": encode_3y3(0x11_2233, 0x44_5566) }
    })
    .to_string();
    assert_eq!(parse_user_profile_theme(&bad_uid), None);
}

#[test]
fn cache_bounds_at_1024_and_css_stays_bounded() {
    let mut cache = ProfileThemeCache::default();
    for i in 1..=(MAX_PROFILE_CACHE + 25) {
        cache.insert(
            i.to_string(),
            CachedProfileTheme {
                nitro_colors: None,
                fake_colors: Some((0x11_2233, 0x44_5566)),
            },
        );
    }
    assert_eq!(cache.len(), MAX_PROFILE_CACHE);
    assert!(cache.get("1").is_none());
    assert!(cache.get("25").is_none());
    assert!(cache.get("26").is_some());
    assert!(cache.get(&(MAX_PROFILE_CACHE + 25).to_string()).is_some());

    let css = build_profile_css(&cache, true);
    assert!(css.len() <= MAX_EMITTED_CSS_BYTES);
    assert!(css.contains(&format!("[data-user-id=\"{}\"]", MAX_PROFILE_CACHE + 25)));
    assert!(css.contains("#112233"));
    assert!(css.contains("#445566"));
}

#[test]
fn plugin_lifecycle_rest_intercept_command_and_ui_copy() {
    let mut h: TestHarnessV2<FakeProfileThemes> = TestHarnessV2::new();
    h.enable().unwrap();
    assert_eq!(h.host().rest_intercept_subs, vec![RestInterceptClass::UserProfile]);
    assert_eq!(h.host().ui_targets, profile_targets());

    // Wrong class and non-2xx responses are ignored.
    let encoded = encode_3y3(0x11_2233, 0x44_5566);
    let body = serde_json::json!({
        "user": { "id": "420000000000000042" },
        "user_profile": {
            "bio": format!("bio {encoded}"),
            "theme_colors": [0xAA_BBCC, 0xDD_EEFF]
        }
    })
    .to_string();
    assert_eq!(
        h.dispatch_rest_intercept(&profile_event(body.clone(), 200, RestInterceptClass::GuildProfile)),
        Verdict::Pass
    );
    assert_eq!(
        h.dispatch_rest_intercept(&profile_event(body.clone(), 404, RestInterceptClass::UserProfile)),
        Verdict::Pass
    );
    assert_eq!(h.plugin().cache_len(), 0);

    // Valid UserProfile intercept decodes both sources and defaults to nitroFirst = true.
    assert_eq!(
        h.dispatch_rest_intercept(&profile_event(body, 200, RestInterceptClass::UserProfile)),
        Verdict::Pass
    );
    assert_eq!(h.plugin().cache_len(), 1);
    let css_nitro = h.host().v1.css.as_deref().unwrap_or("");
    assert!(css_nitro.contains("#aabbcc"));
    assert!(css_nitro.contains("#ddeeff"));

    // Flipping nitroFirst to "false" re-emits CSS with fake 3y3 colors.
    h.set_setting("nitroFirst", SettingValue::String("false".to_owned()));
    let css_fake = h.host().v1.css.as_deref().unwrap_or("");
    assert!(css_fake.contains("#112233"));
    assert!(css_fake.contains("#445566"));

    // UI tap attaches Copy 3y3 Theme button; clicking it copies invisible fake tags.
    let ops = h.dispatch_ui(&node_with_id("user-profile-420000000000000042"));
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Button(btn))) => {
            assert_eq!(btn.label, "Copy 3y3 Theme");
            assert_eq!(btn.target_id.as_deref(), Some("420000000000000042"));
            assert_eq!(btn.tooltip.as_deref(), Some("Copy 3y3 Theme (#112233, #445566)"));
        }
        other => panic!("expected Copy 3y3 Theme button, got {other:?}"),
    }
    h.dispatch_ui_action(&UiActionEvent {
        action_id: "copy-3y3-theme".to_owned(),
        target_id: Some("420000000000000042".to_owned()),
        payload_json: None,
    });
    assert_eq!(h.host().clipboard_writes.last().map(String::as_str), Some(encoded.as_str()));
    assert_eq!(h.host().typed_toasts.last().map(|t| t.1), Some(ToastKind::Success));

    // Ordinary chat passes through untouched.
    assert_eq!(
        h.dispatch_outgoing(r#"{"channel_id":"100","content":"hello /fakeprofilethemes"}"#),
        Verdict::Pass
    );

    // /fakeprofiletheme encodes, copies to clipboard, notifies, and blocks raw send.
    let v = h.dispatch_outgoing(
        r#"{"channel_id":"100","content":"/fakeprofiletheme #ff00aa #00ccff"}"#,
    );
    assert_eq!(v, Verdict::Block);
    let expected = encode_3y3(0xFF_00AA, 0x00_CCFF);
    assert_eq!(h.host().clipboard_writes.last().map(String::as_str), Some(expected.as_str()));
    assert_eq!(h.host().v1.local_notices.len(), 1);

    // Invalid args emit Failure toast and block.
    let bad = h.dispatch_outgoing(r#"{"channel_id":"100","content":"/fakeprofiletheme #123 #zzz"}"#);
    assert_eq!(bad, Verdict::Block);
    assert_eq!(h.host().typed_toasts.last().map(|t| t.1), Some(ToastKind::Failure));

    // Removing both Nitro and 3y3 colors evicts the stale cached entry and CSS rule.
    let cleared_body = serde_json::json!({
        "user": { "id": "420000000000000042" },
        "user_profile": {
            "bio": "plain bio now",
            "theme_colors": null
        }
    })
    .to_string();
    assert_eq!(
        h.dispatch_rest_intercept(&profile_event(
            cleared_body,
            200,
            RestInterceptClass::UserProfile
        )),
        Verdict::Pass
    );
    assert_eq!(h.plugin().cache_len(), 0);
    let css_cleared = h.host().v1.css.as_deref().unwrap_or("");
    assert!(!css_cleared.contains("420000000000000042"));

    // Oversized theme_colors arrays (> 2000 elements) drain cleanly while bio still decodes.
    let extra_colors = vec![1u32; 2100];
    let oversized_colors_body = serde_json::json!({
        "user": { "id": "420000000000000042" },
        "user_profile": {
            "bio": format!("bio {encoded}"),
            "theme_colors": extra_colors
        }
    })
    .to_string();
    assert_eq!(
        h.dispatch_rest_intercept(&profile_event(
            oversized_colors_body,
            200,
            RestInterceptClass::UserProfile
        )),
        Verdict::Pass
    );
    assert_eq!(h.plugin().cache_len(), 1);
    assert_eq!(
        h.plugin().resolved_colors("420000000000000042", true),
        Some((0x11_2233, 0x44_5566))
    );

    // Disable cleans up subscriptions, targets, CSS, and cache.
    h.disable();
    assert!(h.host().rest_intercept_subs.is_empty());
    assert!(h.host().ui_targets.is_empty());
    assert!(h.host().v1.css.is_none());
    assert_eq!(h.plugin().cache_len(), 0);
}

#[test]
fn plugin_rejects_enable_without_rest_intercept_grant() {
    let host = MockHostV2::new(
        [
            Grant::OutgoingMessage,
            Grant::DynamicTheme,
            Grant::Notifications,
            Grant::UiSurface,
        ],
        [GrantV2::UiTapLayout, GrantV2::ClipboardWrite],
    );
    let mut h: TestHarnessV2<FakeProfileThemes> = TestHarnessV2::with_host(host);
    assert!(h.enable().is_err());
}
