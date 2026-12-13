use std::collections::HashSet;

use phencord_common::PhencordConfig;
use serde_json::{Value, json};

use super::hide_attachments::{
    HOVER_BAR, MAX_HIDDEN, TARGETS, TOGGLE, bar_button, insert_bounded, is_hidden, is_media,
    parse_store, toggle,
};
use super::*;
use crate::plugins::api::{HookCaps, NativePlugin, PluginContext, Ui, UiAction, UiTarget};

#[test]
fn batch_contains_all_16_unique_plugins_disabled_by_default() {
    let list = plugins();
    assert_eq!(list.len(), 16, "ui_rendering_a must export exactly 16 plugins");

    let mut ids = HashSet::new();
    for p in &list {
        let spec = p.spec();
        assert!(ids.insert(spec.id), "duplicate plugin id: {}", spec.id);
        assert!(
            !spec.default_enabled,
            "plugin {} must have default_enabled == false",
            spec.id
        );
        assert!(!spec.name.is_empty());
        assert!(!spec.description.is_empty());
    }

    for expected in [
        "accountPanelServerProfile",
        "alwaysAnimate",
        "betterFolders",
        "betterGifAltText",
        "betterGifPicker",
        "betterSearch",
        "betterSettings",
        "dontRoundMyTimestamps",
        "editUsers",
        "hideAttachments",
        "imageFilename",
        "imageZoom",
        "jumpToTop",
        "loadingQuotes",
        "memberCount",
        "mentionAvatars",
    ] {
        assert!(ids.contains(expected), "missing plugin id {expected}");
    }

    // Verify key metadata invariants from Vencord JSON.
    let hide = list
        .iter()
        .find(|p| p.spec().id == "hideAttachments")
        .expect("hideAttachments present");
    assert_eq!(hide.spec().name, "HideMedia");
    assert_eq!(hide.spec().dependencies, &["_api/messageUpdater"]);

    let ts = list
        .iter()
        .find(|p| p.spec().id == "dontRoundMyTimestamps")
        .expect("dontRoundMyTimestamps present");
    assert!(!ts.spec().requires_restart);
}

#[test]
fn hide_media_toggles_and_persists_message_ids() {
    // Ids of their own: other tests share the plugin's global state.
    let msg = 1_580_000_000_000_000_101;
    assert!(!is_hidden(msg));
    let stored = toggle(msg);
    assert!(is_hidden(msg));
    let ids = stored["hidden_ids"].as_array().expect("hidden_ids array");
    assert!(ids.contains(&json!(msg.to_string())));
    let stored = toggle(msg);
    assert!(!is_hidden(msg));
    let ids = stored["hidden_ids"].as_array().expect("hidden_ids array");
    assert!(!ids.contains(&json!(msg.to_string())));
}

#[test]
fn hide_media_reads_the_store_and_keeps_the_newest_ids() {
    let ids = parse_store(&json!({
        "hidden_ids": ["2", "not a snowflake", 3, "1"],
        "revealed_ids": ["9"]
    }));
    assert_eq!(ids.into_iter().collect::<Vec<_>>(), [1, 2]);
    assert!(parse_store(&Value::Null).is_empty());

    let mut ids = std::collections::BTreeSet::new();
    for id in 1..=MAX_HIDDEN as u64 + 1 {
        insert_bounded(&mut ids, id);
    }
    assert_eq!(ids.len(), MAX_HIDDEN);
    assert!(!ids.contains(&1));
    assert!(ids.contains(&(MAX_HIDDEN as u64 + 1)));
}

#[test]
fn hide_media_offers_the_button_only_where_there_is_media() {
    assert_eq!(bar_button(7, false, false), None);
    let action = UiAction { key: TOGGLE, arg: 7 };
    assert_eq!(
        bar_button(7, false, true),
        Some(Ui::icon_button("EyeSlash", "Hide Media", action))
    );
    assert_eq!(
        bar_button(7, true, false),
        Some(Ui::icon_button("Eye", "Show Media", action))
    );

    let plugin = HideAttachmentsPlugin;
    assert!(plugin.spec().capabilities.contains(HookCaps::UI));
    assert_eq!(plugin.ui_targets(), TARGETS);
    assert!(TARGETS.contains(&HOVER_BAR));
}

#[test]
fn hide_media_takes_stickers_by_label_and_leaves_message_text_alone() {
    let sticker = UiTarget::Id("{}-{}");
    let picture = UiTarget::ParentOf(&UiTarget::Id("{}-img"));
    assert!(TARGETS.contains(&sticker) && TARGETS.contains(&picture));
    assert!(is_media(sticker, Some("Sticker, Wave, Hello"), || false));
    assert!(!is_media(sticker, None, || false));
    assert!(!is_media(sticker, Some(""), || false));
    assert!(is_media(picture, None, || false));
    // Spoilers and links in the text share ids with media.
    assert!(!is_media(picture, None, || true));
    // A spoilered picture's box holds the element with the badge, two levels above the badge.
    let badge_box = UiTarget::ParentOf(&UiTarget::ParentOf(&UiTarget::Id("mh-upper")));
    assert!(TARGETS.contains(&badge_box));
}

#[test]
fn better_gif_alt_text_populates_readable_descriptions() {
    let cfg = PhencordConfig::default();
    let plugin = BetterGifAltTextPlugin;
    let ctx = PluginContext::new(plugin.spec(), &cfg);

    let mut msg = json!({
        "id": "1001",
        "attachments": [
            {
                "id": "a1",
                "filename": "happy_cat_dancing.gif",
                "content_type": "image/gif",
                "url": "https://cdn.discordapp.com/attachments/1/2/happy_cat_dancing.gif"
            },
            {
                "id": "a2",
                "filename": "existing.gif",
                "content_type": "image/gif",
                "description": "Custom alt text already provided"
            },
            {
                "id": "a3",
                "filename": "normal_photo.png",
                "content_type": "image/png"
            }
        ],
        "embeds": [
            {
                "type": "gifv",
                "url": "https://tenor.com/view/rickroll-roll-rick-never-gonna-give-you-up-gif-22954713",
                "description": "GIF"
            }
        ]
    });

    assert!(plugin.on_incoming_message(&mut msg, &ctx));
    assert_eq!(
        msg["attachments"][0]["description"].as_str(),
        Some("GIF - happy cat dancing")
    );
    assert_eq!(
        msg["attachments"][1]["description"].as_str(),
        Some("Custom alt text already provided")
    );
    assert!(msg["attachments"][2].get("description").is_none());
    assert_eq!(
        msg["embeds"][0]["description"].as_str(),
        Some("GIF - rickroll roll rick never gonna give you up")
    );
}

#[test]
fn better_gif_alt_text_handles_multibyte_utf8_filenames_without_panicking() {
    // Multi-byte emoji filenames where `len - ext.len()` lands inside a UTF-8 codepoint.
    assert_eq!(derive_gif_alt_text("🎉🎉"), Some("GIF - 🎉🎉".to_owned()));
    assert_eq!(derive_gif_alt_text("🦀"), Some("GIF - 🦀".to_owned()));
    assert_eq!(
        derive_gif_alt_text("https://cdn.discordapp.com/attachments/1/2/🎉🎉.GIF"),
        Some("GIF - 🎉🎉".to_owned())
    );
    assert_eq!(
        derive_gif_alt_text("https://cdn.discordapp.com/attachments/1/2/🎉_party.gifv"),
        Some("GIF - 🎉 party".to_owned())
    );

    let cfg = PhencordConfig::default();
    let plugin = BetterGifAltTextPlugin;
    let ctx = PluginContext::new(plugin.spec(), &cfg);
    let mut msg = json!({
        "id": "1002",
        "attachments": [
            {
                "id": "a_utf8",
                "filename": "🎉🎉",
                "content_type": "image/gif",
                "url": "https://cdn.discordapp.com/attachments/1/2/🎉🎉"
            }
        ]
    });
    assert!(plugin.on_incoming_message(&mut msg, &ctx));
    assert_eq!(
        msg["attachments"][0]["description"].as_str(),
        Some("GIF - 🎉🎉")
    );
}

#[test]
fn image_filename_honors_show_full_url_and_always_full_for_gifs() {
    let mut cfg = PhencordConfig::default();
    let plugin = ImageFilenamePlugin;

    let make_msg = || {
        json!({
            "id": "2001",
            "attachments": [
                {
                    "id": "1",
                    "filename": "vacation%20photo.png",
                    "content_type": "image/png",
                    "url": "https://cdn.discordapp.com/attachments/1/2/vacation%20photo.png"
                },
                {
                    "id": "2",
                    "filename": "tenor.gif",
                    "content_type": "image/gif",
                    "url": "https://media.tenor.com/abc/party-parrot.gif"
                }
            ]
        })
    };

    // Default showFullUrl == false: filename for PNG, full URL for GIF.
    let ctx_default = PluginContext::new(plugin.spec(), &cfg);
    let mut msg1 = make_msg();
    assert!(plugin.on_incoming_message(&mut msg1, &ctx_default));
    assert_eq!(msg1["attachments"][0]["title"].as_str(), Some("vacation photo.png"));
    assert_eq!(
        msg1["attachments"][1]["title"].as_str(),
        Some("https://media.tenor.com/abc/party-parrot.gif")
    );
    assert!(plugin
        .dynamic_css(&ctx_default)
        .expect("ImageFilename CSS")
        .contains("--phencord-image-filename-full-url: 0;"));

    // showFullUrl == true: full URL for both PNG and GIF.
    cfg.set_plugin_setting("imageFilename", "showFullUrl", Value::Bool(true));
    let ctx_full = PluginContext::new(plugin.spec(), &cfg);
    let mut msg2 = make_msg();
    assert!(plugin.on_incoming_message(&mut msg2, &ctx_full));
    assert_eq!(
        msg2["attachments"][0]["title"].as_str(),
        Some("https://cdn.discordapp.com/attachments/1/2/vacation%20photo.png")
    );
    assert!(plugin
        .dynamic_css(&ctx_full)
        .expect("ImageFilename CSS")
        .contains("--phencord-image-filename-full-url: 1;"));
}

#[test]
fn loading_quotes_honors_all_five_settings() {
    let mut cfg = PhencordConfig::default();
    let plugin = LoadingQuotesPlugin;

    // Default: plugin presets enabled, Discord presets disabled, replaceEvents true.
    let ctx = PluginContext::new(plugin.spec(), &cfg);
    let default_pool = collect_loading_quotes(&ctx, true);
    assert_eq!(default_pool.len(), PLUGIN_PRESET_QUOTES.len());

    // Event preservation when replaceEvents == false.
    cfg.set_plugin_setting("loadingQuotes", "replaceEvents", Value::Bool(false));
    let ctx_evt = PluginContext::new(plugin.spec(), &cfg);
    assert!(collect_loading_quotes(&ctx_evt, true).is_empty());
    assert_eq!(select_loading_quote(&ctx_evt, true, 0), None);

    // Custom quotes only with custom delimiter.
    cfg.set_plugin_setting("loadingQuotes", "replaceEvents", Value::Bool(true));
    cfg.set_plugin_setting("loadingQuotes", "enablePluginPresetQuotes", Value::Bool(false));
    cfg.set_plugin_setting("loadingQuotes", "enableDiscordPresetQuotes", Value::Bool(false));
    cfg.set_plugin_setting(
        "loadingQuotes",
        "additionalQuotes",
        Value::String("Alpha ;; Beta ;; Gamma".to_owned()),
    );
    cfg.set_plugin_setting(
        "loadingQuotes",
        "additionalQuotesDelimiter",
        Value::String(";;".to_owned()),
    );
    let ctx_custom = PluginContext::new(plugin.spec(), &cfg);
    assert_eq!(
        collect_loading_quotes(&ctx_custom, false),
        vec!["Alpha".to_owned(), "Beta".to_owned(), "Gamma".to_owned()]
    );
    assert_eq!(
        select_loading_quote(&ctx_custom, false, 1).as_deref(),
        Some("Beta")
    );

    // Enabling Discord preset quotes adds them to the pool.
    cfg.set_plugin_setting("loadingQuotes", "enableDiscordPresetQuotes", Value::Bool(true));
    let ctx_both = PluginContext::new(plugin.spec(), &cfg);
    assert_eq!(
        collect_loading_quotes(&ctx_both, false).len(),
        DISCORD_PRESET_QUOTES.len() + 3
    );
}

#[test]
fn loading_quotes_interns_lazily_and_honors_replace_events() {
    let _theme_guard = crate::plugins::api::THEME_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let mut cfg = PhencordConfig::default();
    cfg.set_plugin_setting("loadingQuotes", "enablePluginPresetQuotes", Value::Bool(false));
    cfg.set_plugin_setting("loadingQuotes", "enableDiscordPresetQuotes", Value::Bool(false));
    cfg.set_plugin_setting("loadingQuotes", "replaceEvents", Value::Bool(true));

    let plugin = LoadingQuotesPlugin;
    let init_ctx = PluginContext::new(plugin.spec(), &cfg);
    plugin.on_enable(&init_ctx);

    let interned_before = super::jump_and_quotes::interned_loading_quote_count_for_test();
    for i in 0..100 {
        cfg.set_plugin_setting(
            "loadingQuotes",
            "additionalQuotes",
            Value::String(format!("Custom typing draft #{i}")),
        );
        let ctx = PluginContext::new(plugin.spec(), &cfg);
        plugin.on_settings_changed(&ctx);
    }
    assert_eq!(
        super::jump_and_quotes::interned_loading_quote_count_for_test(),
        interned_before,
        "typing 100 settings edits must not leak into INTERNED_LOADING_QUOTES"
    );

    // First actual loading-screen read interns only the final quote once.
    assert_eq!(active_loading_quote(), Some("Custom typing draft #99"));
    assert_eq!(
        super::jump_and_quotes::interned_loading_quote_count_for_test(),
        interned_before + 1
    );
    assert_eq!(active_loading_quote(), Some("Custom typing draft #99"));
    assert_eq!(
        super::jump_and_quotes::interned_loading_quote_count_for_test(),
        interned_before + 1
    );

    // replaceEvents = false stops matching event loading keys while keeping normal loading tips.
    assert!(is_loading_quote_i18n_key(
        "POLLS_MARKETING_EASTER_EGG_LOADING_LINE"
    ));
    cfg.set_plugin_setting("loadingQuotes", "replaceEvents", Value::Bool(false));
    let ctx_no_evt = PluginContext::new(plugin.spec(), &cfg);
    plugin.on_settings_changed(&ctx_no_evt);
    assert!(!is_loading_quote_i18n_key(
        "POLLS_MARKETING_EASTER_EGG_LOADING_LINE"
    ));
    assert!(is_loading_quote_i18n_key("LOADING_TIP_12"));

    plugin.on_disable(&ctx_no_evt);
    assert!(active_loading_quote().is_none());
    assert!(is_loading_quote_i18n_key(
        "POLLS_MARKETING_EASTER_EGG_LOADING_LINE"
    ));
}
