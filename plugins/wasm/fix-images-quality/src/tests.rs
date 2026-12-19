use phencord_sdk::plugin::CachedPlugin;
use phencord_sdk::testing::{MockHost, TestHarness};
use phencord_sdk::{Grant, SettingKind, SettingValue, Verdict};
use serde_json::{json, Value};

use super::*;

#[test]
fn manifest_matches_native_spec() {
    let manifest = FixImagesQuality::manifest();
    assert_eq!(manifest.id, "fixImagesQuality");
    assert_eq!(manifest.name, "FixImagesQuality");
    assert_eq!(
        manifest.description,
        "Improves quality of images by loading them at their original resolution"
    );
    assert_eq!(manifest.authors, vec!["aerosstube"]);
    assert_eq!(manifest.tags, vec!["Media", "Appearance"]);
    assert!(!manifest.default_enabled);
    assert!(!manifest.requires_restart);
    assert_eq!(manifest.needs, vec![Grant::IncomingMessage]);
    assert_eq!(manifest.settings.len(), 1);
    let setting = &manifest.settings[0];
    assert_eq!(setting.key, "originalImagesInChat");
    assert_eq!(setting.label, "Original Images In Chat");
    assert_eq!(setting.kind, SettingKind::Bool(false));
    assert!(!setting.requires_restart);
}

#[test]
fn fix_images_quality_honors_original_images_in_chat() {
    let mut harness = TestHarness::<FixImagesQuality>::new();
    harness.enable().expect("enable");

    let file = "https://cdn.discordapp.com/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc";
    let text = "see https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&width=300&height=200";
    let msg_json = json!({
        "content": text,
        "attachments": [{
            "content_type": "image/png",
            "url": file,
            "proxy_url": "https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&width=400&height=300"
        }],
        "embeds": [{
            "url": "https://example.com/post",
            "image": {
                "url": "https://example.com/hero.jpg",
                "proxy_url": "https://media.discordapp.net/attachments/1/2/hero.jpg?width=640&height=360"
            }
        }]
    })
    .to_string();

    let Verdict::Modified(updated_json) = harness.dispatch_incoming(&msg_json) else {
        panic!("expected Modified");
    };
    let msg: Value = serde_json::from_str(&updated_json).expect("valid json");
    assert_eq!(msg["content"], text);
    assert_eq!(msg["attachments"][0]["url"], file);
    assert_eq!(msg["embeds"][0]["url"], "https://example.com/post");
    assert_eq!(
        msg["embeds"][0]["image"]["url"],
        "https://example.com/hero.jpg"
    );
    assert_eq!(
        msg["attachments"][0]["proxy_url"].as_str(),
        Some("https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&format=webp&quality=lossless")
    );
    assert_eq!(
        msg["embeds"][0]["image"]["proxy_url"].as_str(),
        Some("https://media.discordapp.net/attachments/1/2/hero.jpg?format=webp&quality=lossless")
    );
    // Idempotent on second pass.
    assert_eq!(harness.dispatch_incoming(&updated_json), Verdict::Pass);

    let preview = |name: &str| {
        format!(
            "https://media.discordapp.net/attachments/1/2/{name}?ex=aa&is=bb&hm=cc&width=400&height=300"
        )
    };
    let sized_json = json!({
        "attachments": [
            { "content_type": "image/jpeg", "width": 1600, "height": 900, "proxy_url": preview("a.jpg") },
            { "content_type": "image/jpeg", "width": 4000, "height": 3000, "proxy_url": preview("b.jpg") },
            { "content_type": "image/gif", "width": 400, "height": 300, "proxy_url": preview("c.gif") }
        ],
        "embeds": [{ "image": { "width": 2000, "height": 1200, "proxy_url": preview("d.png") } }]
    })
    .to_string();
    let Verdict::Modified(sized_out) = harness.dispatch_incoming(&sized_json) else {
        panic!("expected Modified");
    };
    let sized: Value = serde_json::from_str(&sized_out).expect("valid json");
    let cdn = |name: &str| {
        format!("https://cdn.discordapp.com/attachments/1/2/{name}?ex=aa&is=bb&hm=cc")
    };
    let kept = |rest: &str| format!("https://media.discordapp.net/attachments/1/2/{rest}");
    assert_eq!(sized["attachments"][0]["proxy_url"], cdn("a.jpg"));
    assert_eq!(
        sized["attachments"][1]["proxy_url"],
        kept("b.jpg?ex=aa&is=bb&hm=cc&format=webp&quality=lossless")
    );
    assert_eq!(
        sized["attachments"][2]["proxy_url"],
        kept("c.gif?ex=aa&is=bb&hm=cc&quality=lossless")
    );
    assert_eq!(sized["embeds"][0]["image"]["proxy_url"], cdn("d.png"));

    harness.set_setting("originalImagesInChat", SettingValue::Bool(true));
    let msg2_json = json!({
        "content": text,
        "attachments": [{
            "content_type": "image/png",
            "proxy_url": "https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&format=webp&width=300&height=200"
        }]
    })
    .to_string();
    let Verdict::Modified(msg2_out) = harness.dispatch_incoming(&msg2_json) else {
        panic!("expected Modified");
    };
    let msg2: Value = serde_json::from_str(&msg2_out).expect("valid json");
    assert_eq!(msg2["content"], text);
    assert_eq!(
        msg2["attachments"][0]["proxy_url"].as_str(),
        Some("https://cdn.discordapp.com/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc")
    );
}

#[test]
fn handles_thumbnails_external_discord_com_and_lifecycle_with_cached_plugin() {
    let mut host = MockHost::for_plugin::<FixImagesQuality>();
    let mut cached = CachedPlugin::enable(FixImagesQuality::default(), &mut host).expect("enable");

    let thumb_msg = json!({
        "attachments": [{
            "content_type": "application/pdf",
            "url": "https://cdn.discordapp.com/attachments/1/2/doc.pdf",
            "proxy_url": "https://media.discordapp.net/attachments/1/2/doc.pdf?width=100"
        }],
        "embeds": [{
            "thumbnail": {
                "proxy_url": "https://media.discord.com/attachments/1/2/thumb.png?size=64"
            }
        }]
    })
    .to_string();

    let Verdict::Modified(out) = cached.with_cx(&mut host, |plugin, cx| {
        plugin.on_incoming_message(cx, &thumb_msg)
    }) else {
        panic!("expected Modified");
    };
    let parsed: Value = serde_json::from_str(&out).expect("valid json");
    // Non-image attachment left unchanged.
    assert_eq!(
        parsed["attachments"][0]["proxy_url"],
        "https://media.discordapp.net/attachments/1/2/doc.pdf?width=100"
    );
    assert_eq!(
        parsed["embeds"][0]["thumbnail"]["proxy_url"],
        "https://media.discord.com/attachments/1/2/thumb.png?format=webp&quality=lossless"
    );

    // Switching originalImagesInChat via on_setting_changed updates cached snapshot.
    host.settings
        .insert("originalImagesInChat".to_owned(), SettingValue::Bool(true));
    cached.with_reloaded_cx(&mut host, |plugin, cx| {
        plugin.on_setting_changed(cx, "originalImagesInChat", &SettingValue::Bool(true));
    });
    let Verdict::Modified(orig_out) = cached.with_cx(&mut host, |plugin, cx| {
        plugin.on_incoming_message(cx, &thumb_msg)
    }) else {
        panic!("expected Modified");
    };
    let orig: Value = serde_json::from_str(&orig_out).expect("valid json");
    assert_eq!(
        orig["embeds"][0]["thumbnail"]["proxy_url"],
        "https://cdn.discord.com/attachments/1/2/thumb.png"
    );

    // External paths stay on media.* host even when originalImagesInChat is true.
    assert_eq!(
        rewrite_image_url(
            "https://media.discordapp.net/external/abc/https/example.com/img.png?width=300",
            true
        )
        .as_deref(),
        Some("https://media.discordapp.net/external/abc/https/example.com/img.png")
    );

    cached.disable(&mut host);

    let mut harness = TestHarness::<FixImagesQuality>::new();
    assert_eq!(harness.dispatch_incoming(&thumb_msg), Verdict::Pass);
    harness.enable().expect("enable");
    assert_eq!(harness.dispatch_incoming("{bad-json"), Verdict::Pass);
    harness.disable();
    assert_eq!(harness.dispatch_incoming(&thumb_msg), Verdict::Pass);
}
