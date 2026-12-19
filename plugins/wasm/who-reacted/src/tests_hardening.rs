//! Hardening regression tests for `WhoReacted` (429 backoff, error-TTL, emoji caps, reaction cap).

#![forbid(unsafe_code)]

use phencord_sdk::{Cx, CxV2, HostError, Plugin, PluginV2, ReactionKind, RestResponse, Verdict};
use serde_json::json;

use crate::cache::{
    is_snowflake, is_valid_emoji_segment, MAX_EMOJI_SEGMENT_BYTES, MAX_REACTIONS_PER_MSG,
    WHO_REACTED_ERROR_TTL_MS, WHO_REACTED_RATE_LIMIT_BACKOFF_MS,
};
use crate::tests::TestHostV2;
use crate::WhoReacted;

#[test]
fn handles_http_429_backoff_and_rest_send_error_ttl() {
    let mut host = TestHostV2::new();
    host.inner.now_ms = 1_000;
    let mut plugin = WhoReacted::default();
    plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

    let incoming = json!({
        "id": "140000000000000501",
        "channel_id": "130000000000000501",
        "reactions": [
            { "emoji": { "id": null, "name": "👍" } },
            { "emoji": { "id": null, "name": "🔥" } },
            { "emoji": { "id": null, "name": "🎉" } }
        ]
    })
    .to_string();
    assert_eq!(
        plugin.on_incoming_message(&mut Cx::new(&mut host), &incoming),
        Verdict::Pass
    );

    // HTTP 429 activates global `backoff_until_ms` so other pills pause too.
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000501",
        "👍",
        ReactionKind::Normal,
        None,
        1_000,
    );
    let (r1, _) = host.rest_calls.remove(0);
    plugin.on_rest_response(
        &mut CxV2::new(&mut host),
        r1,
        Ok(&RestResponse {
            status_code: 429,
            body_json: r#"{"retry_after": 10}"#.to_owned(),
        }),
    );
    assert_eq!(
        plugin.cache().backoff_until_ms,
        Some(1_000 + WHO_REACTED_RATE_LIMIT_BACKOFF_MS)
    );
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000501",
        "🔥",
        ReactionKind::Normal,
        None,
        5_000,
    );
    assert!(host.rest_calls.is_empty());

    // After global backoff expires, `Err(InvalidArgument)` records error-TTL so next frame skips retry.
    let after_backoff = 1_000 + WHO_REACTED_RATE_LIMIT_BACKOFF_MS + 1;
    host.inner.now_ms = after_backoff;
    host.rest_error = Some(HostError::InvalidArgument);
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000501",
        "🎉",
        ReactionKind::Normal,
        None,
        after_backoff,
    );
    host.rest_error = None;
    // Must stay suppressed on subsequent frames within WHO_REACTED_ERROR_TTL_MS.
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000501",
        "🎉",
        ReactionKind::Normal,
        None,
        after_backoff + 16,
    );
    assert!(host.rest_calls.is_empty());
    // Retries once error-TTL elapses.
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000501",
        "🎉",
        ReactionKind::Normal,
        None,
        after_backoff + WHO_REACTED_ERROR_TTL_MS,
    );
    assert_eq!(host.rest_calls.len(), 1);
}

#[test]
fn rejects_invalid_snowflakes_oversized_emojis_and_caps_reactions_per_msg() {
    assert!(is_snowflake("140000000000000501"));
    assert!(!is_snowflake("123456789012345"));
    assert!(!is_snowflake("1234567890123456"));
    assert!(!is_snowflake("00000000000000000"));
    assert!(!is_valid_emoji_segment(""));
    assert!(!is_valid_emoji_segment("a/../b"));
    assert!(!is_valid_emoji_segment("foo/bar"));
    assert!(!is_valid_emoji_segment(&"a".repeat(MAX_EMOJI_SEGMENT_BYTES + 1)));

    let mut host = TestHostV2::new();
    let mut plugin = WhoReacted::default();
    plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

    // 50-char name + ":" + 18-digit id = 69 B (> 64 B cap).
    let long_custom_name = "e".repeat(50);
    let mut reactions = vec![json!({
        "emoji": { "id": "160000000000000501", "name": long_custom_name }
    })];
    for i in 0..(MAX_REACTIONS_PER_MSG + 10) {
        reactions.push(json!({
            "emoji": { "id": null, "name": format!("e{i}") }
        }));
    }
    let incoming = json!({
        "id": "140000000000000502",
        "channel_id": "130000000000000502",
        "reactions": reactions
    })
    .to_string();
    plugin.on_incoming_message(&mut Cx::new(&mut host), &incoming);

    assert_eq!(
        plugin
            .cache()
            .msg_emojis
            .get("140000000000000502")
            .unwrap()
            .len(),
        MAX_REACTIONS_PER_MSG
    );

    // Oversized custom emoji wire key (> 64 B) is skipped before calling rest_send.
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000502",
        "160000000000000501",
        ReactionKind::Normal,
        None,
        2_000,
    );
    assert!(host.rest_calls.is_empty());

    // Direct oversized raw_emoji is ignored cleanly with no REST call or cache entry.
    let huge_raw = "x".repeat(MAX_EMOJI_SEGMENT_BYTES + 1);
    plugin.observe_reaction_pill_with_label(
        &mut CxV2::new(&mut host),
        "140000000000000502",
        &huge_raw,
        ReactionKind::Normal,
        None,
        2_000,
    );
    assert!(host.rest_calls.is_empty());
    assert!(plugin
        .cache()
        .get("140000000000000502", &huge_raw)
        .is_none());
}
