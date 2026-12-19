use phencord_sdk::testing::TestHarness;
use phencord_sdk::{Grant, SettingValue, Verdict};
use serde_json::{json, Value};

use super::*;

#[test]
fn manifest_matches_native_spec() {
    let manifest = ClearUrls::manifest();
    assert_eq!(manifest.id, "clearURLs");
    assert_eq!(manifest.name, "ClearURLs");
    assert_eq!(
        manifest.description,
        "Automatically removes tracking elements from URLs you send"
    );
    assert_eq!(manifest.authors, vec!["aerosstube"]);
    assert_eq!(manifest.tags, vec!["Privacy", "Utility"]);
    assert!(!manifest.default_enabled);
    assert!(!manifest.requires_restart);
    assert_eq!(
        manifest.needs,
        vec![Grant::OutgoingMessage, Grant::EditMessage]
    );
    assert!(manifest.settings.is_empty());
}

#[test]
fn clear_urls_strips_trackers_and_respects_code_blocks() {
    let mut harness = TestHarness::<ClearUrls>::new();
    harness.enable().expect("enable");

    let out = json!({
        "content": concat!(
            "Check https://x.com/user/status/123?s=20&t=abc&utm_source=share ",
            "and https://www.youtube.com/watch?v=dQw4w9WgXcQ&si=xyz&feature=youtu.be&t=42 ",
            "and https://www.amazon.com/dp/B08N5WRWNW/ref=sr_1_1?qid=999&fbclid=123 ",
            "`https://example.com/?utm_source=keep_code`"
        )
    })
    .to_string();

    let Verdict::Modified(modified_json) = harness.dispatch_outgoing(&out) else {
        panic!("expected Modified verdict");
    };
    let parsed: Value = serde_json::from_str(&modified_json).expect("valid json");
    let content = parsed["content"].as_str().expect("content string");
    assert!(content.contains("https://x.com/user/status/123 "));
    assert!(content.contains("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42 "));
    assert!(content.contains("https://www.amazon.com/dp/B08N5WRWNW "));
    assert!(content.contains("`https://example.com/?utm_source=keep_code`"));

    let edited = "Visit https://example.org/post?id=7&gclid=abc&mc_cid=99&yclid=1&msclkid=2";
    assert_eq!(
        harness.dispatch_edit(edited),
        Verdict::Modified("Visit https://example.org/post?id=7".to_owned())
    );

    // Incoming messages stay untouched as their authors sent them.
    let incoming = json!({
        "content": "Link: https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=track123",
        "embeds": [{ "url": "https://example.com/item?id=5&utm_campaign=spring&igsh=abc" }]
    })
    .to_string();
    assert_eq!(harness.dispatch_incoming(&incoming), Verdict::Pass);
}

#[test]
fn clear_urls_keeps_parameters_that_carry_meaning() {
    let mut harness = TestHarness::<ClearUrls>::new();
    harness.enable().expect("enable");

    let cases = [
        (
            "https://open.spotify.com/playlist/37i9dQ?si=AAAA&pt=invite",
            "https://open.spotify.com/playlist/37i9dQ?pt=invite",
        ),
        (
            "https://youtu.be/dQw4w9WgXcQ?si=AAAA&t=42",
            "https://youtu.be/dQw4w9WgXcQ?t=42",
        ),
        (
            "https://acme.blob.core.windows.net/c/a.pdf?sv=2022&si=policy&sig=abc",
            "https://acme.blob.core.windows.net/c/a.pdf?sv=2022&si=policy&sig=abc",
        ),
        (
            "https://www.amazon.com/dp/B0X?psc=1&smid=A1B2&tag=aff-20",
            "https://www.amazon.com/dp/B0X?psc=1&smid=A1B2",
        ),
        (
            "https://www.ozon.ru/product/x-1/?asb=A&asb2=B&avtc=1&avte=2&avts=3",
            "https://www.ozon.ru/product/x-1/",
        ),
        (
            "https://market.yandex.ru/product/1?clid=55&sku=2",
            "https://market.yandex.ru/product/1?sku=2",
        ),
        (
            "https://www.twitch.tv/lab?tt_content=x&tt_medium=y",
            "https://www.twitch.tv/lab",
        ),
        (
            "https://www.tiktok.com/@lab/video/1?web_id=9&lang=en",
            "https://www.tiktok.com/@lab/video/1?lang=en",
        ),
        (
            "https://www.google.com/search?q=lab&gs_lp=x&sca_upv=1",
            "https://www.google.com/search?q=lab",
        ),
    ];

    for (sent, want) in cases {
        let payload = json!({ "content": format!("see {sent} ok") }).to_string();
        let expected = format!("see {want} ok");
        match harness.dispatch_outgoing(&payload) {
            Verdict::Modified(updated) => {
                let parsed: Value = serde_json::from_str(&updated).expect("valid json");
                assert_eq!(parsed["content"], expected, "{sent}");
            }
            Verdict::Pass => assert_eq!(format!("see {sent} ok"), expected, "{sent}"),
            Verdict::Block => panic!("unexpected Block for {sent}"),
        }
    }
}

#[test]
fn handles_amazon_ref_segments_markdown_and_userinfo_confusion() {
    assert_eq!(
        clean_url("https://www.amazon.com/gp/product/B0X/ref=ppx_yo_dt_b_asin_title/extra#top")
            .as_deref(),
        Some("https://www.amazon.com/gp/product/B0X/extra#top")
    );
    assert_eq!(
        clean_url("https://user@x.com/post?utm_source=abc"),
        None
    );

    let mut harness = TestHarness::<ClearUrls>::new();
    harness.enable().expect("enable");
    assert_eq!(
        harness.dispatch_edit("**https://example.com/a?utm_source=x** ||https://example.com/b?fbclid=1||."),
        Verdict::Modified("**https://example.com/a** ||https://example.com/b||.".to_owned())
    );
}

#[test]
fn enable_disable_and_setting_changed_lifecycle() {
    let mut harness = TestHarness::<ClearUrls>::new();
    let msg = json!({ "content": "https://example.com/?utm_source=x" }).to_string();

    assert_eq!(harness.dispatch_outgoing(&msg), Verdict::Pass);
    assert_eq!(
        harness.dispatch_edit("https://example.com/?utm_source=x"),
        Verdict::Pass
    );

    harness.enable().expect("enable");
    harness.set_setting("ignored", SettingValue::Bool(true));
    assert_eq!(
        harness.dispatch_edit("https://example.com/?utm_source=x"),
        Verdict::Modified("https://example.com/".to_owned())
    );
    assert_eq!(harness.dispatch_outgoing("{bad-json"), Verdict::Pass);

    harness.disable();
    assert_eq!(harness.dispatch_outgoing(&msg), Verdict::Pass);
    assert_eq!(
        harness.dispatch_edit("https://example.com/?utm_source=x"),
        Verdict::Pass
    );
}

#[test]
fn cleans_100_consecutive_tracking_urls_and_tracks_spans_incrementally() {
    let mut harness = TestHarness::<ClearUrls>::new();
    harness.enable().expect("enable");

    let mut input = String::with_capacity(6000);
    let mut expected = String::with_capacity(3000);
    for i in 0..100 {
        if i > 0 {
            input.push(' ');
            expected.push(' ');
        }
        input.push_str(&format!(
            "https://example.com/p/{i}?id={i}&utm_source=share&fbclid=fb{i}&gclid=gc{i}"
        ));
        expected.push_str(&format!("https://example.com/p/{i}?id={i}"));
    }
    assert!(input.len() > 4000);
    assert_eq!(harness.dispatch_edit(&input), Verdict::Modified(expected));

    // False-positive "httpd" prefix and pending delimiters spanning a code block.
    let mixed = concat!(
        "httpd://skip a_`code`_https://example.com/1?utm_source=x__ ",
        "||https://example.com/2?fbclid=y|| ",
        "*https://example.com/3?gclid=z* ",
        "~~https://example.com/4?utm_medium=w~~."
    );
    let want_mixed = concat!(
        "httpd://skip a_`code`_https://example.com/1__ ",
        "||https://example.com/2|| ",
        "*https://example.com/3* ",
        "~~https://example.com/4~~."
    );
    assert_eq!(
        harness.dispatch_edit(mixed),
        Verdict::Modified(want_mixed.to_owned())
    );

    // Pre-filter skips non-URL outgoing messages without failing on non-JSON text.
    assert_eq!(harness.dispatch_outgoing("plain text no url"), Verdict::Pass);
}
