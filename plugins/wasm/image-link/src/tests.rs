#![forbid(unsafe_code)]

use phencord_sdk::{
    testing::TestHarnessV2, Grant, ImplementedHooks, Verdict,
};
use serde_json::{json, Value};

use super::*;

fn make_harness() -> TestHarnessV2<ImageLink> {
    let mut h = TestHarnessV2::new();
    h.enable().expect("enable");
    h
}

#[test]
fn manifest_matches_catalog_parity() {
    let m = ImageLink::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "imageLink");
    assert_eq!(m.base.name, "ImageLink");
    assert_eq!(
        m.base.description,
        "Never hide image links in messages, even if it's the only content"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Media", "Appearance"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert!(m.base.settings.is_empty());
    assert_eq!(
        m.base.needs,
        vec![
            Grant::OutgoingMessage,
            Grant::EditMessage,
            Grant::IncomingMessage,
        ]
    );
    assert!(m.needs_v2.is_empty());
    assert!(m.gateway_events.is_empty());
    assert_eq!(
        m.hooks,
        ImplementedHooks::OUTGOING_MESSAGE
            | ImplementedHooks::EDIT_MESSAGE
            | ImplementedHooks::INCOMING_MESSAGE
    );
}

#[test]
fn transforms_bare_image_urls_across_all_three_hooks() {
    let mut h = make_harness();

    for url in [
        "https://cdn.discordapp.com/attachments/1/2/cat.png",
        "https://example.com/photo.JPG?size=large&format=auto#frag",
        "http://example.com/anim.gif",
        "https://example.com/pic.webp",
        "https://example.com/pic.avif",
    ] {
        let out_payload = json!({
            "channel_id": "10",
            "content": url,
            "flags": 0
        })
        .to_string();
        let Verdict::Modified(modified) = h.dispatch_outgoing(&out_payload) else {
            panic!("expected Modified for {url}");
        };
        let parsed: Value = serde_json::from_str(&modified).expect("json");
        assert_eq!(parsed["content"], format!("{url}{MARKER_SUFFIX}"));
        assert_eq!(parsed["channel_id"], "10");

        let Verdict::Modified(edited) = h.dispatch_edit(url) else {
            panic!("expected Modified edit for {url}");
        };
        assert_eq!(edited, format!("{url}{MARKER_SUFFIX}"));

        let in_payload = json!({
            "id": "99",
            "content": url,
            "embeds": [{ "type": "image", "url": url }]
        })
        .to_string();
        let Verdict::Modified(incoming) = h.dispatch_incoming(&in_payload) else {
            panic!("expected Modified incoming for {url}");
        };
        let parsed_in: Value = serde_json::from_str(&incoming).expect("json");
        assert_eq!(parsed_in["content"], format!("{url}{MARKER_SUFFIX}"));
        assert_eq!(parsed_in["embeds"][0]["type"], "image");
        assert_eq!(parsed_in["embeds"][0]["url"], url);
    }
}

#[test]
fn skips_fenced_code_inline_code_and_wrapped_links() {
    let mut h = make_harness();

    let cases = [
        "```\nhttps://example.com/a.png\n```",
        "```rust\nlet u = \"https://example.com/a.png\";\n```",
        "~~~\nhttps://example.com/a.png\n~~~",
        "````\n```\nhttps://example.com/a.png\n```\n````",
        "use `https://example.com/a.png` here",
        "use ``https://example.com/a.png`` here",
        "<https://example.com/a.png>",
        "[cool pic](https://example.com/a.png)",
        "[https://example.com/a.png](https://example.com/a.png)",
        "https://example.com/index.html",
        "https://example.com/doc.pdf",
        "https://example.com/",
        "javascript:https://example.com/a.png",
        "https://user@example.com/a.png",
    ];
    for text in cases {
        assert_eq!(
            h.dispatch_edit(text),
            Verdict::Pass,
            "should not modify: {text}"
        );
    }
}

#[test]
fn unmatched_backtick_does_not_swallow_following_bare_image_url_on_incoming() {
    let mut h = make_harness();
    let text = "don`t hide https://example.com/cat.png please";
    // Outgoing and edit preserve messages containing surrounding prose untouched.
    assert_eq!(h.dispatch_edit(text), Verdict::Pass);
    assert_eq!(
        h.dispatch_outgoing(&json!({ "content": text }).to_string()),
        Verdict::Pass
    );
    let Verdict::Modified(in_json) = h.dispatch_incoming(&json!({ "content": text }).to_string())
    else {
        panic!("expected Modified incoming");
    };
    let parsed: Value = serde_json::from_str(&in_json).expect("json");
    assert_eq!(
        parsed["content"],
        format!("don`t hide https://example.com/cat.png{MARKER_SUFFIX} please")
    );
}

#[test]
fn outgoing_and_edit_leave_prose_untouched_and_mark_sole_url_lists() {
    let mut h = make_harness();
    for prose in [
        "Смотри https://example.com/a.png.\nИ ещё https://example.com/b.webp!",
        "https://example.com/a.png check this out",
        "before https://example.com/a.png",
        "https://example.com/a.png.",
        "https://example.com/a.png!",
    ] {
        assert_eq!(h.dispatch_edit(prose), Verdict::Pass, "edit: {prose}");
        assert_eq!(
            h.dispatch_outgoing(&json!({ "content": prose }).to_string()),
            Verdict::Pass,
            "outgoing: {prose}"
        );
    }

    // List of pure image URLs gets a single trailing marker with no double spaces.
    let list = "https://example.com/a.png https://example.com/b.webp";
    let Verdict::Modified(once) = h.dispatch_edit(list) else {
        panic!("expected Modified for sole URL list");
    };
    assert_eq!(once, format!("{list}{MARKER_SUFFIX}"));
    assert!(!once.contains(" \u{200B} "));

    // Idempotent across all hooks.
    assert_eq!(h.dispatch_edit(&once), Verdict::Pass);
    let payload = json!({ "content": once }).to_string();
    assert_eq!(h.dispatch_outgoing(&payload), Verdict::Pass);
    assert_eq!(h.dispatch_incoming(&payload), Verdict::Pass);

    // Incoming still preserves bare image URLs inside prose and is idempotent.
    let prose = "Смотри https://example.com/a.png.\nИ ещё https://example.com/b.webp!";
    let Verdict::Modified(in_once) = h.dispatch_incoming(&json!({ "content": prose }).to_string())
    else {
        panic!("expected Modified incoming");
    };
    let parsed: Value = serde_json::from_str(&in_once).expect("json");
    assert_eq!(
        parsed["content"],
        format!(
            "Смотри https://example.com/a.png{MARKER_SUFFIX}.\nИ ещё https://example.com/b.webp{MARKER_SUFFIX}!"
        )
    );
    assert_eq!(h.dispatch_incoming(&in_once), Verdict::Pass);
}

#[test]
fn respects_full_message_char_and_byte_limits_at_start_middle_and_end() {
    let mut h = make_harness();
    let url = "https://example.com/a.png";
    let tail_len = DISCORD_MAX_CHARS - url.len() - 1;
    let at_start = format!("{url} {}", "a".repeat(tail_len));
    let half = (DISCORD_MAX_CHARS - url.len() - 2) / 2;
    let in_middle = format!(
        "{} {url} {}",
        "a".repeat(half),
        "a".repeat(DISCORD_MAX_CHARS - url.len() - 2 - half)
    );
    let at_end = format!("{}{url}", "a".repeat(DISCORD_MAX_CHARS - url.len()));

    for msg in [&at_start, &in_middle, &at_end] {
        assert_eq!(msg.chars().count(), DISCORD_MAX_CHARS);
        assert_eq!(preserve_image_links(msg, Some(DISCORD_MAX_CHARS), None), None);
        assert_eq!(
            preserve_image_links_if_sole(msg, Some(DISCORD_MAX_CHARS), None),
            None
        );
        assert_eq!(h.dispatch_edit(msg), Verdict::Pass);
        assert_eq!(
            h.dispatch_outgoing(&json!({ "content": msg }).to_string()),
            Verdict::Pass
        );
    }

    // Sole URL at exact 1998 chars grows to exactly 2000; 1999 and 2000 stay unchanged.
    let prefix = "https://example.com/";
    let ext = ".png";
    let url_1998 = format!("{prefix}{}{ext}", "a".repeat(1998 - prefix.len() - ext.len()));
    let url_1999 = format!("{prefix}{}{ext}", "a".repeat(1999 - prefix.len() - ext.len()));
    let url_2000 = format!("{prefix}{}{ext}", "a".repeat(2000 - prefix.len() - ext.len()));
    assert_eq!(url_1998.chars().count(), 1998);
    assert_eq!(url_1999.chars().count(), 1999);
    assert_eq!(url_2000.chars().count(), 2000);
    let Verdict::Modified(out_1998) = h.dispatch_edit(&url_1998) else {
        panic!("expected Modified at 1998 chars");
    };
    assert_eq!(out_1998.chars().count(), DISCORD_MAX_CHARS);
    assert_eq!(h.dispatch_edit(&url_1999), Verdict::Pass);
    assert_eq!(h.dispatch_edit(&url_2000), Verdict::Pass);

    // Byte budget on incoming accounts for remaining tail bytes and caps per-URL insertions.
    let two_urls = format!(
        "{url} https://example.com/b.png {}",
        "a".repeat(MAX_INCOMING_CONTENT_BYTES - 54)
    );
    assert_eq!(two_urls.len(), MAX_INCOMING_CONTENT_BYTES - 2);
    assert_eq!(
        preserve_image_links(&two_urls, None, Some(MAX_INCOMING_CONTENT_BYTES)),
        None
    );
    let two_urls_fit_one = format!(
        "{url} https://example.com/b.png {}",
        "a".repeat(MAX_INCOMING_CONTENT_BYTES - 56)
    );
    assert_eq!(two_urls_fit_one.len(), MAX_INCOMING_CONTENT_BYTES - 4);
    let bounded = preserve_image_links(&two_urls_fit_one, None, Some(MAX_INCOMING_CONTENT_BYTES))
        .expect("fits exactly one marker");
    assert_eq!(bounded.len(), MAX_INCOMING_CONTENT_BYTES);
    assert_eq!(bounded.matches(MARKER_SUFFIX).count(), 1);

    // Disabled plugin passes everything through.
    h.disable();
    assert_eq!(h.dispatch_edit(url), Verdict::Pass);
    assert_eq!(
        h.dispatch_outgoing(&json!({ "content": url }).to_string()),
        Verdict::Pass
    );
    assert_eq!(
        h.dispatch_incoming(&json!({ "content": url }).to_string()),
        Verdict::Pass
    );
}
