//! Unit tests for `network_urls` (part A: metadata, ClearURLs, FixImagesQuality, YouTube, search, OpenInApp, Spotify).

use std::collections::HashSet;

use phencord_common::PhencordConfig;

use crate::plugins::api::{HookCaps, NativePlugin, PluginContext};

use super::{map_url_to_native_app_uri, plugins};

pub(super) fn find_plugin<'a>(
    list: &'a [Box<dyn NativePlugin>],
    id: &str,
) -> &'a dyn NativePlugin {
    list.iter()
        .find(|p| p.spec().id == id)
        .map(|p| p.as_ref())
        .unwrap_or_else(|| panic!("plugin `{id}` missing from network_urls batch"))
}

#[test]
fn batch_contains_18_unique_plugins_disabled_by_default() {
    let list = plugins();
    assert_eq!(list.len(), 18);
    let mut ids = HashSet::new();
    for p in &list {
        let spec = p.spec();
        assert!(ids.insert(spec.id), "duplicate plugin id: {}", spec.id);
        assert!(
            !spec.default_enabled,
            "plugin `{}` must have default_enabled == false",
            spec.id
        );
        assert!(!spec.name.is_empty());
        assert!(!spec.description.is_empty());
    }
}

#[test]
fn clear_urls_strips_trackers_and_respects_code_blocks() {
    let list = plugins();
    let p = find_plugin(&list, "clearURLs");
    let cfg = PhencordConfig::default();
    let ctx = PluginContext::new(p.spec(), &cfg);

    // Outgoing: global + Twitter + YouTube + Amazon + inline/fenced code preservation
    let mut out = serde_json::json!({
        "content": concat!(
            "Check https://x.com/user/status/123?s=20&t=abc&utm_source=share ",
            "and https://www.youtube.com/watch?v=dQw4w9WgXcQ&si=xyz&feature=youtu.be&t=42 ",
            "and https://www.amazon.com/dp/B08N5WRWNW/ref=sr_1_1?qid=999&fbclid=123 ",
            "`https://example.com/?utm_source=keep_code`"
        )
    });
    assert!(p.on_outgoing_message(&mut out, &ctx));
    let content = out["content"].as_str().unwrap();
    assert!(content.contains("https://x.com/user/status/123 "));
    assert!(content.contains("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42 "));
    assert!(content.contains("https://www.amazon.com/dp/B08N5WRWNW "));
    assert!(content.contains("`https://example.com/?utm_source=keep_code`"));

    // Edit message
    let mut edited =
        "Visit https://example.org/post?id=7&gclid=abc&mc_cid=99&yclid=1&msclkid=2".to_owned();
    assert!(p.on_edit_message(&mut edited, &ctx));
    assert_eq!(edited, "Visit https://example.org/post?id=7");

    // Incoming message + embed URL
    let mut incoming = serde_json::json!({
        "content": "Link: https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=track123",
        "embeds": [{
            "url": "https://example.com/item?id=5&utm_campaign=spring&igsh=abc"
        }]
    });
    assert!(p.on_incoming_message(&mut incoming, &ctx));
    assert_eq!(
        incoming["content"].as_str().unwrap(),
        "Link: https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"
    );
    assert_eq!(
        incoming["embeds"][0]["url"].as_str().unwrap(),
        "https://example.com/item?id=5"
    );
}

#[test]
fn fix_images_quality_honors_original_images_in_chat() {
    let list = plugins();
    let p = find_plugin(&list, "fixImagesQuality");

    // Default (originalImagesInChat = false): strips width/height, applies webp + lossless
    let cfg_default = PhencordConfig::default();
    let ctx_default = PluginContext::new(p.spec(), &cfg_default);
    let mut msg = serde_json::json!({
        "content": "",
        "attachments": [{
            "content_type": "image/png",
            "url": "https://cdn.discordapp.com/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&width=400&height=300",
            "proxy_url": "https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&width=400&height=300"
        }],
        "embeds": [{
            "image": {
                "url": "https://media.discordapp.net/attachments/1/2/hero.jpg?width=640&height=360"
            }
        }]
    });
    assert!(p.on_incoming_message(&mut msg, &ctx_default));
    assert_eq!(
        msg["attachments"][0]["url"].as_str().unwrap(),
        "https://cdn.discordapp.com/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&quality=lossless"
    );
    assert_eq!(
        msg["attachments"][0]["proxy_url"].as_str().unwrap(),
        "https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&format=webp&quality=lossless"
    );
    assert_eq!(
        msg["embeds"][0]["image"]["url"].as_str().unwrap(),
        "https://media.discordapp.net/attachments/1/2/hero.jpg?format=webp&quality=lossless"
    );
    // Idempotent on second pass
    assert!(!p.on_incoming_message(&mut msg, &ctx_default));

    // originalImagesInChat = true: upgrades media -> cdn and strips width/height/format/quality
    let mut cfg_orig = PhencordConfig::default();
    cfg_orig.set_plugin_setting("fixImagesQuality", "originalImagesInChat", serde_json::json!(true));
    let ctx_orig = PluginContext::new(p.spec(), &cfg_orig);
    let mut msg2 = serde_json::json!({
        "content": "https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&format=webp&quality=lossless&width=300&height=200",
        "attachments": [{
            "content_type": "image/png",
            "proxy_url": "https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&format=webp&width=300&height=200"
        }]
    });
    assert!(p.on_incoming_message(&mut msg2, &ctx_orig));
    assert_eq!(
        msg2["content"].as_str().unwrap(),
        "https://cdn.discordapp.com/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc"
    );
    assert_eq!(
        msg2["attachments"][0]["proxy_url"].as_str().unwrap(),
        "https://cdn.discordapp.com/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc"
    );
}

#[test]
fn better_youtube_embeds_rewrites_to_nocookie_and_cleans_urls() {
    let list = plugins();
    let p = find_plugin(&list, "betterYoutubeEmbeds.desktop");
    let cfg = PhencordConfig::default();
    let ctx = PluginContext::new(p.spec(), &cfg);

    let mut incoming = serde_json::json!({
        "content": "Watch https://youtu.be/dQw4w9WgXcQ?si=track&t=1m30s and https://www.youtube.com/shorts/abcDEF12345?feature=share",
        "embeds": [{
            "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ&si=track&t=90",
            "video": {
                "url": "https://www.youtube.com/embed/dQw4w9WgXcQ?si=track&start=90"
            }
        }]
    });
    assert!(p.on_incoming_message(&mut incoming, &ctx));
    assert_eq!(
        incoming["content"].as_str().unwrap(),
        "Watch https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=90 and https://www.youtube.com/watch?v=abcDEF12345"
    );
    assert_eq!(
        incoming["embeds"][0]["url"].as_str().unwrap(),
        "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?start=90"
    );
    assert_eq!(
        incoming["embeds"][0]["video"]["url"].as_str().unwrap(),
        "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?start=90"
    );

    // disableYoutubeEmbeds suppresses embeds and wraps links
    let mut cfg_disable = PhencordConfig::default();
    cfg_disable.set_plugin_setting(
        "betterYoutubeEmbeds.desktop",
        "disableYoutubeEmbeds",
        serde_json::json!(true),
    );
    let ctx_disable = PluginContext::new(p.spec(), &cfg_disable);
    let mut msg_disable = serde_json::json!({
        "content": "Check https://youtu.be/dQw4w9WgXcQ",
        "embeds": [{ "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ" }]
    });
    assert!(p.on_incoming_message(&mut msg_disable, &ctx_disable));
    assert_eq!(
        msg_disable["content"].as_str().unwrap(),
        "Check <https://youtu.be/dQw4w9WgXcQ>"
    );
    assert!(msg_disable["embeds"].as_array().unwrap().is_empty());
}

#[test]
fn replace_google_search_rewrites_links_when_opened_and_leaves_messages_alone() {
    let list = plugins();
    let p = find_plugin(&list, "replaceGoogleSearch");
    let link = "https://www.google.com/search?q=rust+lang&hl=en";

    let mut cfg = PhencordConfig::default();
    cfg.set_plugin_setting(
        "replaceGoogleSearch",
        "replacementEngine",
        serde_json::json!("DuckDuckGo"),
    );
    let ctx = PluginContext::new(p.spec(), &cfg);
    assert_eq!(p.spec().capabilities, HookCaps::OPEN_URL);
    p.on_enable(&ctx);
    assert_eq!(
        super::rewrite_external_url_if_active(link).as_deref(),
        Some("https://duckduckgo.com/?q=rust%20lang")
    );
    assert_eq!(
        super::rewrite_external_url_if_active("https://example.com/search?q=rust"),
        None
    );

    // The message keeps the link the author wrote.
    let mut msg = serde_json::json!({ "content": format!("Look up {link}") });
    assert!(!p.on_outgoing_message(&mut msg, &ctx));
    assert!(!p.on_incoming_message(&mut msg, &ctx));
    assert_eq!(msg["content"].as_str().unwrap(), format!("Look up {link}"));

    // Custom search engine
    let mut cfg_custom = PhencordConfig::default();
    cfg_custom.set_plugin_setting(
        "replaceGoogleSearch",
        "replacementEngine",
        serde_json::json!("custom"),
    );
    cfg_custom.set_plugin_setting(
        "replaceGoogleSearch",
        "customEngineURL",
        serde_json::json!("https://searx.example/search?q={query}&lang=en"),
    );
    p.on_settings_changed(&PluginContext::new(p.spec(), &cfg_custom));
    assert_eq!(
        super::rewrite_external_url_if_active("https://google.com/search?q=phencord").as_deref(),
        Some("https://searx.example/search?q=phencord&lang=en")
    );

    p.on_disable(&ctx);
    assert_eq!(super::rewrite_external_url_if_active(link), None);
}

#[test]
fn open_in_app_maps_enabled_apps_and_respects_toggles() {
    let list = plugins();
    let p = find_plugin(&list, "openInApp");

    let mut cfg = PhencordConfig::default();
    cfg.set_plugin_setting("openInApp", "steam", serde_json::json!(false));
    let ctx = PluginContext::new(p.spec(), &cfg);

    // Incoming messages and embed URLs must NEVER be rewritten to non-HTTP schemes.
    let original_content = concat!(
        "https://open.spotify.com/intl-en/track/4cOdK2wGLETKBW3PvgPWqT?si=abc ",
        "https://store.steampowered.com/app/620/Portal_2/ ",
        "https://store.epicgames.com/en-US/p/fortnite ",
        "https://tidal.com/browse/album/12345 ",
        "https://music.apple.com/us/album/test/999"
    );
    let original_embed_url =
        "https://open.spotify.com/intl-en/track/4cOdK2wGLETKBW3PvgPWqT?si=abc";
    let mut msg = serde_json::json!({
        "content": original_content,
        "embeds": [{ "url": original_embed_url }]
    });
    assert!(!p.on_incoming_message(&mut msg, &ctx));
    assert_eq!(msg["content"].as_str(), Some(original_content));
    assert_eq!(msg["embeds"][0]["url"].as_str(), Some(original_embed_url));

    // Direct link-open helper maps enabled apps and respects disabled toggles.
    assert_eq!(
        map_url_to_native_app_uri(
            "https://open.spotify.com/intl-en/track/4cOdK2wGLETKBW3PvgPWqT?si=abc",
            &ctx
        )
        .as_deref(),
        Some("spotify:track:4cOdK2wGLETKBW3PvgPWqT")
    );
    assert_eq!(
        map_url_to_native_app_uri("https://store.steampowered.com/app/620/Portal_2/", &ctx),
        None
    );
    assert_eq!(
        map_url_to_native_app_uri("https://store.epicgames.com/en-US/p/fortnite", &ctx)
            .as_deref(),
        Some("com.epicgames.launcher://store/p/fortnite")
    );
    assert_eq!(
        map_url_to_native_app_uri("https://tidal.com/browse/album/12345", &ctx).as_deref(),
        Some("tidal://album/12345")
    );
    assert_eq!(
        map_url_to_native_app_uri("https://music.apple.com/us/album/test/999", &ctx).as_deref(),
        Some("itmss://music.apple.com/us/album/test/999")
    );
    assert_eq!(
        map_url_to_native_app_uri("HTTPS://music.apple.com/us/album/test/999", &ctx).as_deref(),
        Some("itmss://music.apple.com/us/album/test/999")
    );

    let cfg_all = PhencordConfig::default();
    let ctx_all = PluginContext::new(p.spec(), &cfg_all);
    assert_eq!(
        map_url_to_native_app_uri("https://store.steampowered.com/app/620/Portal_2/", &ctx_all)
            .as_deref(),
        Some("steam://openurl/https://store.steampowered.com/app/620/Portal_2/")
    );
}

#[test]
fn fix_spotify_embeds_normalizes_urls_and_sets_volume() {
    let list = plugins();
    let p = find_plugin(&list, "fixSpotifyEmbeds.desktop");

    let mut cfg = PhencordConfig::default();
    cfg.set_plugin_setting("fixSpotifyEmbeds.desktop", "volume", serde_json::json!(15.0));
    let ctx = PluginContext::new(p.spec(), &cfg);

    let mut msg = serde_json::json!({
        "content": "Listen: https://open.spotify.com/intl-de/playlist/37i9dQZF1DXcBWIGoYBM5M?si=abc123",
        "embeds": [{
            "url": "https://open.spotify.com/intl-de/track/4cOdK2wGLETKBW3PvgPWqT?si=abc",
            "video": {
                "url": "https://open.spotify.com/embed/track/4cOdK2wGLETKBW3PvgPWqT?utm_source=discord"
            }
        }]
    });
    assert!(p.on_incoming_message(&mut msg, &ctx));
    assert_eq!(
        msg["content"].as_str().unwrap(),
        "Listen: https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M"
    );
    assert_eq!(
        msg["embeds"][0]["url"].as_str().unwrap(),
        "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"
    );
    assert_eq!(
        msg["embeds"][0]["video"]["url"].as_str().unwrap(),
        "https://open.spotify.com/embed/track/4cOdK2wGLETKBW3PvgPWqT?phencord_volume=15"
    );
    let css = p.dynamic_css(&ctx).unwrap();
    assert!(css.contains("--phencord-spotify-embed-volume: 0.15;"));
}
