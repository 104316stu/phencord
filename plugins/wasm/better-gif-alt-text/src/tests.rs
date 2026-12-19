//! Unit tests for `BetterGifAltText` (`betterGifAltText`).

use phencord_sdk::testing::TestHarness;
use phencord_sdk::{Grant, Verdict};
use serde_json::{json, Value};

use super::*;

#[test]
fn manifest_matches_native_spec() {
    let manifest = BetterGifAltText::manifest();
    assert_eq!(manifest.id, "betterGifAltText");
    assert_eq!(manifest.name, "BetterGifAltText");
    assert_eq!(
        manifest.description,
        "Change GIF alt text from simply being 'GIF' to containing the gif tags / filename"
    );
    assert_eq!(manifest.authors, vec!["aerosstube"]);
    assert_eq!(manifest.tags, vec!["Media", "Accessibility", "Customisation"]);
    assert!(!manifest.default_enabled);
    assert!(!manifest.requires_restart);
    assert_eq!(manifest.needs, vec![Grant::IncomingMessage]);
    assert!(manifest.settings.is_empty());
}

#[test]
fn better_gif_alt_text_populates_readable_descriptions() {
    let mut harness = TestHarness::<BetterGifAltText>::new();
    harness.enable().expect("enable");

    let payload = json!({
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
                "video": { "url": "https://media.tenor.com/x/rickroll.mp4" },
                "thumbnail": { "url": "https://media.tenor.com/x/rickroll.png", "description": "GIF" }
            },
            {
                "type": "rich",
                "description": null,
                "image": { "url": "https://cdn.example.com/welcome_banner.gif" }
            }
        ]
    })
    .to_string();

    let Verdict::Modified(out) = harness.dispatch_incoming(&payload) else {
        panic!("expected modified message");
    };
    let msg: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        msg["attachments"][0]["description"].as_str(),
        Some("GIF - happy cat dancing")
    );
    assert_eq!(
        msg["attachments"][1]["description"].as_str(),
        Some("Custom alt text already provided")
    );
    assert!(msg["attachments"][2].get("description").is_none());
    let alt = Some("GIF - rickroll roll rick never gonna give you up");
    assert_eq!(msg["embeds"][0]["video"]["description"].as_str(), alt);
    assert_eq!(msg["embeds"][0]["thumbnail"]["description"].as_str(), alt);
    assert!(msg["embeds"][0].get("description").is_none());
    assert!(msg["embeds"][1]["description"].is_null());
    assert!(msg["embeds"][1]["image"].get("description").is_none());

    // Messages without attachments or embeds pass untouched.
    assert_eq!(
        harness.dispatch_incoming(r#"{"id":"1003","content":"hello"}"#),
        Verdict::Pass
    );
    // Disabled plugin passes untouched.
    harness.disable();
    assert_eq!(harness.dispatch_incoming(&payload), Verdict::Pass);
}

#[test]
fn better_gif_alt_text_handles_multibyte_utf8_filenames_without_panicking() {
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

    let mut harness = TestHarness::<BetterGifAltText>::new();
    harness.enable().expect("enable");
    let payload = json!({
        "id": "1002",
        "attachments": [
            {
                "id": "a_utf8",
                "filename": "🎉🎉",
                "content_type": "image/gif",
                "url": "https://cdn.discordapp.com/attachments/1/2/🎉🎉"
            }
        ]
    })
    .to_string();
    let Verdict::Modified(out) = harness.dispatch_incoming(&payload) else {
        panic!("expected modified message");
    };
    let msg: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        msg["attachments"][0]["description"].as_str(),
        Some("GIF - 🎉🎉")
    );
}

#[test]
fn prefilter_skips_plain_messages_with_empty_arrays_and_keeps_escaped_urls() {
    assert!(!may_contain_gif(
        r#"{"id":"1","content":"hello world","attachments":[],"embeds":[]}"#
    ));
    assert!(may_contain_gif(
        r#"{"id":"2","attachments":[],"embeds":[{"type":"GIFV","url":"https://tenor.com\/view\/happy-cat-123"}]}"#
    ));
    assert!(may_contain_gif(
        r#"{"id":"3","attachments":[{"url":"https://giphy.com\/media\/wave.mp4"}]}"#
    ));
    assert!(may_contain_gif(
        r#"{"id":"4","attachments":[{"url":"https://klipy.com\/clip\/cheer"}]}"#
    ));
}
