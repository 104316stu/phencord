use std::collections::HashSet;
use std::sync::PoisonError;

use phencord_common::PhencordConfig;
use serde_json::json;

use super::{GLOBAL_CACHE_TEST_LOCK, *};
use crate::plugins::api::{ALL_PLUGIN_TAGS, NativePlugin, PluginContext};

#[test]
fn registers_all_16_unique_plugins_with_valid_metadata() {
    let list = plugins();
    assert_eq!(list.len(), 16);

    let mut ids = HashSet::new();
    for p in &list {
        let spec = p.spec();
        assert!(ids.insert(spec.id), "duplicate plugin id: {}", spec.id);
        assert!(!spec.default_enabled, "{} must default to disabled", spec.id);
        for tag in spec.tags {
            assert!(
                ALL_PLUGIN_TAGS.contains(tag),
                "invalid tag {tag} on {}",
                spec.id
            );
        }
    }

    for expected in [
        "mutualGroupDMs",
        "noMosaic",
        "noOnboardingDelay",
        "overrideForumDefaults",
        "pinDms",
        "platformIndicators",
        "replyTimestamp",
        "revealAllSpoilers",
        "serverListIndicators",
        "showAllMessageButtons",
        "showConnections",
        "showMeYourName",
        "unlockedAvatarZoom",
        "userMessagesPronouns",
        "vencordToolbox",
        "viewIcons",
    ] {
        assert!(ids.contains(expected), "missing plugin {expected}");
    }
}

#[test]
fn reveal_all_spoilers_strips_delimiters_preserves_code_and_strips_attachment_prefix() {
    // `on_disable` below clears the revealed messages that the bus tests under this lock rely on.
    let _theme_guard = crate::plugins::api::THEME_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let _cache_guard = GLOBAL_CACHE_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let cfg = PhencordConfig::default();
    let plugin = RevealAllSpoilersPlugin;
    let ctx = PluginContext::new(plugin.spec(), &cfg);

    let mut msg = json!({
        "id": "spoiler_msg_1",
        "content": "Look ||secret|| and `inline ||code||` plus ```rs\nlet x = a || b || c;\n``` and ||second spoiler|| plus \\||escaped||",
        "attachments": [
            { "id": "1", "filename": "SPOILER_cat.png", "spoiler": true },
            { "id": "2", "filename": "SPOILER_SPOILER_clip.mp4" },
            { "id": "3", "filename": "normal.jpg" }
        ]
    });

    // Untriggered incoming messages must NOT have spoilers destructively stripped.
    assert!(!plugin.on_incoming_message(&mut msg, &ctx));
    assert!(msg["content"].as_str().unwrap().contains("||secret||"));
    assert_eq!(
        msg["attachments"][0]["filename"].as_str(),
        Some("SPOILER_cat.png")
    );

    // Explicit UI trigger reveals spoilers, preserves code blocks, and cleans attachment prefixes.
    mark_message_spoilers_revealed("spoiler_msg_1");
    assert!(plugin.on_incoming_message(&mut msg, &ctx));
    assert_eq!(
        msg["content"].as_str(),
        Some(
            "Look secret and `inline ||code||` plus ```rs\nlet x = a || b || c;\n``` and second spoiler plus \\||escaped||"
        )
    );
    assert_eq!(msg["attachments"][0]["filename"].as_str(), Some("cat.png"));
    assert_eq!(msg["attachments"][0]["spoiler"].as_bool(), Some(false));
    assert_eq!(msg["attachments"][1]["filename"].as_str(), Some("clip.mp4"));
    assert_eq!(
        msg["attachments"][2]["filename"].as_str(),
        Some("normal.jpg")
    );

    // Plain code-only message with spoilers inside code blocks must not be modified even when triggered.
    let mut code_only = json!({
        "id": "spoiler_msg_2",
        "content": "```js\nif (a || b || c) {}\n``` and `||stay||`",
        "attachments": [{ "id": "4", "filename": "readme.md" }]
    });
    assert!(!reveal_message_spoilers(&mut code_only));
    assert_eq!(
        code_only["content"].as_str(),
        Some("```js\nif (a || b || c) {}\n``` and `||stay||`")
    );
    plugin.on_disable(&ctx);
}

#[test]
fn show_me_your_name_all_modes_display_names_friend_nicks_and_replies() {
    let _cache_guard = GLOBAL_CACHE_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let plugin = ShowMeYourNamePlugin;
    let make_msg = || {
        json!({
            "guild_id": "999",
            "author": {
                "id": "u1",
                "username": "alice",
                "global_name": "Alice Display",
                "friend_nick": "Bestie"
            },
            "member": { "nick": "GuildAlice" },
            "referenced_message": {
                "author": { "id": "u2", "username": "bob", "global_name": "Bobby" },
                "member": { "nick": "ServerBob" }
            }
        })
    };

    // 1. Default: user-nick, displayNames=false, friendNicknames=dms, inReplies=false
    {
        let cfg = PhencordConfig::default();
        let ctx = PluginContext::new(plugin.spec(), &cfg);
        let mut msg = make_msg();
        assert!(plugin.on_incoming_message(&mut msg, &ctx));
        assert_eq!(msg["member"]["nick"].as_str(), Some("alice (GuildAlice)"));
        assert_eq!(
            msg["referenced_message"]["member"]["nick"].as_str(),
            Some("ServerBob")
        );
    }

    // 2. nick-user + friendNicknames=always + inReplies=true
    {
        let mut cfg = PhencordConfig::default();
        cfg.set_plugin_setting("showMeYourName", "mode", json!("nick-user"));
        cfg.set_plugin_setting("showMeYourName", "friendNicknames", json!("always"));
        cfg.set_plugin_setting("showMeYourName", "inReplies", json!(true));
        let ctx = PluginContext::new(plugin.spec(), &cfg);
        let mut msg = make_msg();
        assert!(plugin.on_incoming_message(&mut msg, &ctx));
        assert_eq!(msg["member"]["nick"].as_str(), Some("Bestie (alice)"));
        assert_eq!(
            msg["referenced_message"]["member"]["nick"].as_str(),
            Some("ServerBob (bob)")
        );
    }

    // 3. user-only + displayNames=true
    {
        let mut cfg = PhencordConfig::default();
        cfg.set_plugin_setting("showMeYourName", "mode", json!("user"));
        cfg.set_plugin_setting("showMeYourName", "displayNames", json!(true));
        let ctx = PluginContext::new(plugin.spec(), &cfg);
        let mut msg = make_msg();
        assert!(plugin.on_incoming_message(&mut msg, &ctx));
        assert_eq!(msg["member"]["nick"].as_str(), Some("Alice Display"));
    }

    // 4. nick-only + DM friend nickname
    {
        let mut cfg = PhencordConfig::default();
        cfg.set_plugin_setting("showMeYourName", "mode", json!("nick"));
        let ctx = PluginContext::new(plugin.spec(), &cfg);
        let mut dm = json!({
            "author": { "id": "u1", "username": "alice", "global_name": "Alice Display", "friend_nick": "Bestie" }
        });
        assert!(plugin.on_incoming_message(&mut dm, &ctx));
        assert_eq!(dm["author"]["global_name"].as_str(), Some("Bestie"));
    }
}

#[test]
fn no_mosaic_updates_multi_image_and_inline_video_metadata_and_css() {
    let plugin = NoMosaicPlugin;

    // Default inlineVideo = true
    let cfg_inline = PhencordConfig::default();
    let ctx_inline = PluginContext::new(plugin.spec(), &cfg_inline);
    let css_inline = plugin.dynamic_css(&ctx_inline).unwrap();
    assert!(css_inline.contains("flex-direction: column"));
    assert!(css_inline.contains("--phencord-no-mosaic-inline-video: 1"));

    // Must NOT inject unread synthetic JSON fields (`mosaic_disabled`, etc.) on incoming messages.
    let mut msg = json!({
        "attachments": [
            { "id": "1", "filename": "a.png", "content_type": "image/png" },
            { "id": "2", "filename": "b.jpg", "content_type": "image/jpeg" },
            { "id": "3", "filename": "c.mp4", "content_type": "video/mp4" }
        ]
    });
    assert!(!plugin.on_incoming_message(&mut msg, &ctx_inline));
    assert!(msg["attachments"][0].get("mosaic_disabled").is_none());

    // inlineVideo = false: CSS flag is 0
    let mut cfg_carousel = PhencordConfig::default();
    cfg_carousel.set_plugin_setting("noMosaic", "inlineVideo", json!(false));
    let ctx_carousel = PluginContext::new(plugin.spec(), &cfg_carousel);
    let css_carousel = plugin.dynamic_css(&ctx_carousel).unwrap();
    assert!(css_carousel.contains("--phencord-no-mosaic-inline-video: 0"));
}

#[test]
fn pin_dms_manages_categories_ordering_collapse_and_serialization() {
    let plugin = PinDmsPlugin;
    let mut cfg = PhencordConfig::default();
    cfg.set_plugin_setting("pinDms", "pinOrder", json!("0"));
    cfg.set_plugin_setting("pinDms", "canCollapseDmSection", json!(true));
    cfg.set_plugin_setting("pinDms", "dmSectionCollapsed", json!(true));
    cfg.set_plugin_setting(
        "pinDms",
        "userBasedCategoryList",
        json!(r#"{"u_self":[{"id":"fav","name":"Favorites","color":16711680,"collapsed":false,"channels":["ch_1","ch_2","ch_3"]}]}"#),
    );

    let ctx = PluginContext::new(plugin.spec(), &cfg);
    let mut store = PinDmsStore::default();
    store.sync_from_context(&ctx);

    assert_eq!(store.pin_order, 0);
    assert!(store.can_collapse_dm_section);
    assert!(store.dm_section_collapsed);
    assert!(store.pin_channel("u_self", "fav", "ch_4"));
    assert!(!store.pin_channel("u_self", "fav", "ch_4"));

    // Activity timestamps control ordering when pin_order == 0 (most recent message).
    assert!(store.record_channel_activity("ch_2", 5_000));
    assert!(store.record_channel_activity("ch_4", 9_000));
    assert!(store.record_channel_activity("ch_1", 1_000));
    assert_eq!(
        store.ordered_channels("u_self", "fav"),
        vec!["ch_4", "ch_2", "ch_1", "ch_3"]
    );

    // Switching to custom order (pinOrder == "1") honors manual reorder + unpin.
    cfg.set_plugin_setting("pinDms", "pinOrder", json!("1"));
    let ctx_custom = PluginContext::new(plugin.spec(), &cfg);
    store.sync_from_context(&ctx_custom);
    assert_eq!(store.pin_order, 1);
    assert!(store.reorder_channel("u_self", "fav", "ch_3", 0));
    assert!(store.unpin_channel("u_self", "ch_2"));
    assert_eq!(
        store.ordered_channels("u_self", "fav"),
        vec!["ch_3", "ch_1"]
    );

    // Round-trip persistence value.
    let encoded = store.to_value();
    let decoded = PinDmsStore::from_value(&encoded);
    assert_eq!(decoded, store);

    // CSS honors canCollapseDmSection & dmSectionCollapsed.
    let css = plugin.dynamic_css(&ctx_custom).unwrap();
    assert!(css.contains("--phencord-pindms-can-collapse: 1"));
    assert!(css.contains("--phencord-pindms-collapsed: 1"));
    assert!(css.contains(".vc-pindms-uncategorised-list { display: none !important; }"));
}
