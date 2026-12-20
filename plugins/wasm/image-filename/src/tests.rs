#![forbid(unsafe_code)]

use phencord_sdk::{
    testing::{MockHostV2, TestHarnessV2},
    GatewayEvent, Grant, GrantV2, ImplementedHooks, RestInterceptClass, RestInterceptEvent,
    SettingKind, SettingValue, UiAncestorInfo, UiColor, UiElement, UiLeafElement, UiNodeSnapshot,
    UiOp, Verdict,
};
use serde_json::json;

use super::*;

fn gw(name: &str, payload: serde_json::Value) -> GatewayEvent {
    GatewayEvent {
        name: name.to_owned(),
        payload_json: payload.to_string(),
        current_user_id: Some("1".to_owned()),
    }
}

fn rest(class: RestInterceptClass, status_code: u16, body: serde_json::Value) -> RestInterceptEvent {
    RestInterceptEvent {
        class,
        status_code,
        channel_id: Some("123456789012345678".to_owned()),
        guild_id: None,
        body_json: body.to_string(),
    }
}

fn media_node(target_idx: u16, msg_id: u64, node_id: &str, id_num: Option<u64>) -> UiNodeSnapshot {
    UiNodeSnapshot {
        node_handle: 1,
        matched_target_idx: target_idx,
        id_name: Some(node_id.to_owned()),
        id_number: id_num,
        automation_id: Some(node_id.to_owned()),
        label: None,
        child_count: 1,
        background_rgba: None,
        view_id: Some(1),
        nearest_id: None,
        ancestors: vec![UiAncestorInfo {
            id_name: Some(format!("message-row-{msg_id}")),
            id_number: Some(msg_id),
            automation_id: Some(format!("message-row-{msg_id}")),
            label: None,
        }],
    }
}

fn make_harness(show_full_url: bool) -> TestHarnessV2<ImageFilename> {
    let mut host = MockHostV2::for_plugin::<ImageFilename>();
    host.v1
        .settings
        .insert("showFullUrl".to_owned(), SettingValue::Bool(show_full_url));
    let mut h = TestHarnessV2::with_host(host);
    h.enable().expect("enable");
    h
}

#[test]
fn manifest_matches_catalog_parity() {
    let m = ImageFilename::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "imageFilename");
    assert_eq!(m.base.name, "ImageFilename");
    assert_eq!(
        m.base.description,
        "Display the file name of images & GIFs as a tooltip when hovering over them"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Media", "Utility"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert_eq!(m.base.needs, vec![Grant::Gateway]);
    assert_eq!(
        m.needs_v2,
        vec![GrantV2::UiTapLayout, GrantV2::DiscordRestIntercept]
    );
    assert_eq!(m.gateway_events, vec!["MESSAGE_CREATE", "MESSAGE_UPDATE"]);
    assert_eq!(
        m.hooks,
        ImplementedHooks::GATEWAY_EVENT
            | ImplementedHooks::UI_LAYOUT
            | ImplementedHooks::ASYNC_CALLBACKS
    );
    assert_eq!(m.base.settings.len(), 1);
    let s = &m.base.settings[0];
    assert_eq!(s.key, "showFullUrl");
    assert_eq!(s.label, "Show Full Url");
    assert_eq!(
        s.description,
        "Show the full URL of the image instead of just the file name. Always enabled for GIFs because they usually have no meaningful file name"
    );
    assert_eq!(s.kind, SettingKind::Bool(false));
    assert!(!s.requires_restart);
}

#[test]
fn enable_and_disable_manage_targets_rest_subs_and_cache() {
    let mut h = make_harness(false);
    assert_eq!(h.host().ui_targets.len(), 3);
    assert_eq!(
        h.host().rest_intercept_subs,
        vec![RestInterceptClass::ChannelMessages]
    );
    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        json!({
            "id": "100",
            "attachments": [{
                "id": "1",
                "filename": "photo.png",
                "url": "https://cdn.discordapp.com/attachments/1/1/photo.png",
                "content_type": "image/png"
            }]
        }),
    ));
    assert_eq!(h.plugin().cached_count(), 1);

    h.disable();
    assert!(h.host().ui_targets.is_empty());
    assert!(h.host().rest_intercept_subs.is_empty());
    assert_eq!(h.plugin().cached_count(), 0);
}

#[test]
fn caches_images_and_gifs_ignores_non_images_and_preserves_on_partial_update() {
    let mut h = make_harness(false);
    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        json!({
            "id": "500",
            "attachments": [
                {
                    "id": "11",
                    "filename": "sunset.png",
                    "url": "https://cdn.discordapp.com/attachments/1/11/sunset.png",
                    "content_type": "image/png",
                    "width": 1920,
                    "height": 1080
                },
                {
                    "id": "12",
                    "filename": "report.pdf",
                    "url": "https://cdn.discordapp.com/attachments/1/12/report.pdf",
                    "content_type": "application/pdf"
                }
            ],
            "embeds": [
                {
                    "type": "gifv",
                    "url": "https://tenor.com/view/cat-gif-123",
                    "video": { "url": "https://media.tenor.com/cat.mp4", "width": 498, "height": 320 }
                }
            ]
        }),
    ));

    let cached = h.plugin().cached_media(500).expect("cached");
    assert_eq!(cached.len(), 2);
    assert_eq!(cached[0].filename, "sunset.png");
    assert!(!cached[0].is_gif);
    assert_eq!(cached[0].width, Some(1920));
    assert_eq!(cached[0].height, Some(1080));
    assert!(cached[1].is_gif);
    assert!(cached[1].is_embed);

    // Partial MESSAGE_UPDATE without attachments/embeds preserves existing cache.
    h.dispatch_gateway(&gw("MESSAGE_UPDATE", json!({ "id": "500", "flags": 4 })));
    assert_eq!(h.plugin().cached_media(500).expect("preserved").len(), 2);

    // Full MESSAGE_UPDATE replaces cached media.
    h.dispatch_gateway(&gw(
        "MESSAGE_UPDATE",
        json!({
            "id": "500",
            "attachments": [{
                "id": "99",
                "filename": "updated.webp",
                "url": "https://cdn.discordapp.com/attachments/1/99/updated.webp",
                "content_type": "image/webp"
            }]
        }),
    ));
    let updated = h.plugin().cached_media(500).expect("updated");
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0].filename, "updated.webp");

    // Explicit empty MESSAGE_UPDATE clears stale cached media.
    h.dispatch_gateway(&gw(
        "MESSAGE_UPDATE",
        json!({ "id": "500", "attachments": [], "embeds": [] }),
    ));
    assert!(h.plugin().cached_media(500).is_none());

    // Unrelated event name with malformed JSON is ignored before deserialization.
    h.dispatch_gateway(&GatewayEvent {
        name: "GUILD_CREATE".to_owned(),
        payload_json: "{invalid".to_owned(),
        current_user_id: None,
    });
}

#[test]
fn rest_intercept_ingests_list_and_single_and_filters_invalid() {
    let mut h = make_harness(false);

    let list_ev = rest(
        RestInterceptClass::ChannelMessages,
        200,
        json!([
            {
                "id": "201",
                "attachments": [{
                    "id": "1",
                    "filename": "one.png",
                    "url": "https://cdn.discordapp.com/attachments/1/1/one.png",
                    "content_type": "image/png"
                }]
            },
            {
                "id": "202",
                "attachments": [{
                    "id": "2",
                    "filename": "two.jpg",
                    "url": "https://cdn.discordapp.com/attachments/1/2/two.jpg",
                    "content_type": "image/jpeg"
                }]
            }
        ]),
    );
    assert_eq!(h.dispatch_rest_intercept(&list_ev), Verdict::Pass);
    assert!(h.plugin().cached_media(201).is_some());
    assert!(h.plugin().cached_media(202).is_some());

    let single_ev = rest(
        RestInterceptClass::ChannelMessages,
        200,
        json!({
            "id": "203",
            "attachments": [{
                "id": "3",
                "filename": "three.gif",
                "url": "https://cdn.discordapp.com/attachments/1/3/three.gif",
                "content_type": "image/gif"
            }]
        }),
    );
    assert_eq!(h.dispatch_rest_intercept(&single_ev), Verdict::Pass);
    assert!(h.plugin().cached_media(203).is_some());

    // Wrapped object payload `{"messages": [...]}` with extra/null fields parses in one pass.
    let wrapped_ev = rest(
        RestInterceptClass::ChannelMessages,
        200,
        json!({
            "total_results": 2,
            "messages": [
                {
                    "id": "206",
                    "attachments": [{
                        "id": "6",
                        "filename": "wrapped.png",
                        "url": "https://cdn.discordapp.com/attachments/1/6/wrapped.png",
                        "content_type": "image/png"
                    }],
                    "embeds": null
                }
            ]
        }),
    );
    assert_eq!(h.dispatch_rest_intercept(&wrapped_ev), Verdict::Pass);
    assert!(h.plugin().cached_media(206).is_some());

    // Escaped key `\u006dessages` works with the streaming Field visitor.
    let escaped_ev = RestInterceptEvent {
        class: RestInterceptClass::ChannelMessages,
        status_code: 200,
        channel_id: Some("123456789012345678".to_owned()),
        guild_id: None,
        body_json: r#"{"\u006dessages":[{"id":"207","attachments":[{"id":"7","filename":"esc.png","url":"https://cdn.discordapp.com/attachments/1/7/esc.png","content_type":"image/png"}]}]}"#.to_owned(),
    };
    assert_eq!(h.dispatch_rest_intercept(&escaped_ev), Verdict::Pass);
    assert!(h.plugin().cached_media(207).is_some());

    // Wrapped null messages leaves cache unchanged.
    let null_wrapped = rest(
        RestInterceptClass::ChannelMessages,
        200,
        json!({ "messages": null }),
    );
    assert_eq!(h.dispatch_rest_intercept(&null_wrapped), Verdict::Pass);

    // Wrong class or non-2xx status are ignored.
    let bad_class = rest(
        RestInterceptClass::UserProfile,
        200,
        json!({ "id": "204", "attachments": [{ "filename": "x.png", "content_type": "image/png" }] }),
    );
    let bad_status = rest(
        RestInterceptClass::ChannelMessages,
        403,
        json!({ "id": "205", "attachments": [{ "filename": "y.png", "content_type": "image/png" }] }),
    );
    assert_eq!(h.dispatch_rest_intercept(&bad_class), Verdict::Pass);
    assert_eq!(h.dispatch_rest_intercept(&bad_status), Verdict::Pass);
    assert!(h.plugin().cached_media(204).is_none());
    assert!(h.plugin().cached_media(205).is_none());

    // Oversized body ignored cleanly.
    let huge = RestInterceptEvent {
        class: RestInterceptClass::ChannelMessages,
        status_code: 200,
        channel_id: Some("1".to_owned()),
        guild_id: None,
        body_json: " ".repeat(MAX_REST_BODY_BYTES + 1),
    };
    assert_eq!(h.dispatch_rest_intercept(&huge), Verdict::Pass);
}

#[test]
fn ui_renders_filename_or_full_url_and_always_full_url_for_gifs() {
    let mut h = make_harness(false);
    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        json!({
            "id": "700",
            "attachments": [
                {
                    "id": "10",
                    "filename": "cat.png",
                    "url": "https://cdn.discordapp.com/attachments/1/10/cat.png",
                    "content_type": "image/png",
                    "width": 800,
                    "height": 600
                },
                {
                    "id": "20",
                    "filename": "loop.gif",
                    "url": "https://cdn.discordapp.com/attachments/1/20/loop.gif",
                    "content_type": "image/gif"
                }
            ]
        }),
    ));

    // Live GPUI `NamedInteger` targets match `id_name` literally (`"{}-img"` / `"{}-tile"`)
    // with the numeric attachment snowflake in `id_number`.
    let targets = image_filename_targets();
    assert_eq!(targets[0], phencord_sdk::UiTarget::Leaf(phencord_sdk::UiLeafTarget::Id("{}-img".to_owned())));
    assert_eq!(targets[1], phencord_sdk::UiTarget::Leaf(phencord_sdk::UiLeafTarget::Id("{}-tile".to_owned())));

    let ops_img = h.dispatch_ui(&media_node(0, 700, "{}-img", Some(10)));
    assert_eq!(ops_img.len(), 1);
    match &ops_img[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t))) => {
            assert_eq!(t.text, "cat.png (800x600)");
            assert_eq!(t.tooltip.as_deref(), Some("cat.png (800x600)"));
            assert_eq!(t.color, Some(UiColor::SemanticToken("muted".to_owned())));
        }
        other => panic!("expected text label, got {other:?}"),
    }

    // GIF always shows full URL even when showFullUrl = false.
    let ops_gif = h.dispatch_ui(&media_node(1, 700, "{}-tile", Some(20)));
    assert_eq!(ops_gif.len(), 1);
    match &ops_gif[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t))) => {
            assert_eq!(t.text, "https://cdn.discordapp.com/attachments/1/20/loop.gif");
        }
        other => panic!("expected gif full url label, got {other:?}"),
    }

    // showFullUrl = true shows full URL for regular images too.
    h.set_setting("showFullUrl", SettingValue::Bool(true));
    let ops_full = h.dispatch_ui(&media_node(0, 700, "{}-img", Some(10)));
    match &ops_full[0] {
        UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t))) => {
            assert_eq!(
                t.text,
                "https://cdn.discordapp.com/attachments/1/10/cat.png (800x600)"
            );
        }
        other => panic!("expected full url label, got {other:?}"),
    }

    // Uncached message returns empty ops.
    assert!(h.dispatch_ui(&media_node(0, 9999, "{}-img", None)).is_empty());
}

#[test]
fn sanitizes_traversal_bidi_controls_and_utf8_boundaries() {
    assert_eq!(
        sanitize_filename("../../etc/\u{202E}photo\n\x00.png"),
        "photo.png"
    );
    assert_eq!(
        sanitize_filename("C:\\Users\\test\\\u{2066}cat.jpg\r"),
        "cat.jpg"
    );
    assert_eq!(sanitize_url("javascript:alert(1)"), "");
    assert_eq!(
        sanitize_url("https://cdn.discordapp.com/\u{202E}a.png\n"),
        "https://cdn.discordapp.com/a.png"
    );

    let long_utf8 = format!("{}.png", "猫".repeat(80));
    let cleaned = sanitize_filename(&long_utf8);
    assert!(cleaned.len() <= 128);
    assert!(std::str::from_utf8(cleaned.as_bytes()).is_ok());

    let entry = MediaEntry {
        id: Some(1),
        filename: "a".repeat(250),
        url: format!("https://example.com/{}.png", "x".repeat(300)),
        is_gif: false,
        is_embed: false,
        width: Some(100),
        height: Some(200),
    };
    let (label, tooltip) = format_media_label(&entry, true);
    assert!(label.len() <= MAX_LABEL_BYTES);
    assert!(tooltip.len() <= MAX_TOOLTIP_BYTES);
}

#[test]
fn cache_evicts_oldest_messages_and_caps_batch_and_media_per_message() {
    let mut h = make_harness(false);

    // Insert > MAX_CACHED_MESSAGES messages and verify FIFO eviction.
    for i in 1..=(MAX_CACHED_MESSAGES as u64 + 8) {
        h.dispatch_gateway(&gw(
            "MESSAGE_CREATE",
            json!({
                "id": i.to_string(),
                "attachments": [{
                    "id": "1",
                    "filename": "img.png",
                    "url": "https://cdn.discordapp.com/attachments/1/1/img.png",
                    "content_type": "image/png"
                }]
            }),
        ));
    }
    assert_eq!(h.plugin().cached_count(), MAX_CACHED_MESSAGES);
    assert!(h.plugin().cached_media(1).is_none());
    assert!(h
        .plugin()
        .cached_media(MAX_CACHED_MESSAGES as u64 + 8)
        .is_some());

    // Cap media entries per message.
    let atts: Vec<_> = (0..(MAX_MEDIA_PER_MSG + 10))
        .map(|i| {
            json!({
                "id": (i + 1).to_string(),
                "filename": format!("p{i}.png"),
                "url": format!("https://cdn.discordapp.com/attachments/1/{i}/p{i}.png"),
                "content_type": "image/png"
            })
        })
        .collect();
    h.dispatch_gateway(&gw(
        "MESSAGE_CREATE",
        json!({ "id": "90000", "attachments": atts }),
    ));
    assert_eq!(
        h.plugin().cached_media(90000).expect("capped").len(),
        MAX_MEDIA_PER_MSG
    );

    // Cap REST batch size.
    h.disable();
    h.enable().expect("re-enable");
    let batch: Vec<_> = (1..=(MAX_MESSAGES_PER_BATCH + 25))
        .map(|i| {
            json!({
                "id": i.to_string(),
                "attachments": [{
                    "id": "1",
                    "filename": "b.png",
                    "url": "https://cdn.discordapp.com/attachments/1/1/b.png",
                    "content_type": "image/png"
                }]
            })
        })
        .collect();
    let _ = h.dispatch_rest_intercept(&rest(
        RestInterceptClass::ChannelMessages,
        200,
        serde_json::Value::Array(batch.clone()),
    ));
    assert_eq!(h.plugin().cached_count(), MAX_MESSAGES_PER_BATCH);

    // Wrapped oversized payload `{"messages": [...]}` is equally bounded.
    h.disable();
    h.enable().expect("re-enable");
    let _ = h.dispatch_rest_intercept(&rest(
        RestInterceptClass::ChannelMessages,
        200,
        json!({ "messages": batch }),
    ));
    assert_eq!(h.plugin().cached_count(), MAX_MESSAGES_PER_BATCH);
}
