//! Unit tests for `MessageLatency` (`messageLatency`).

use phencord_sdk::testing::TestHarness;
use phencord_sdk::{Grant, Plugin, SettingValue, Verdict};
use serde_json::{json, Value};

use super::{format_latency_duration, MessageLatency, DISCORD_EPOCH_MS};

fn make_snowflake_for_ms(ts_ms: u64) -> String {
    let shifted = ts_ms.saturating_sub(DISCORD_EPOCH_MS) << 22;
    shifted.to_string()
}

fn dispatch_json(harness: &mut TestHarness<MessageLatency>, msg: Value) -> Option<Value> {
    match harness.dispatch_incoming(&msg.to_string()) {
        Verdict::Modified(out) => Some(serde_json::from_str(&out).expect("valid json")),
        Verdict::Pass | Verdict::Block => None,
    }
}

#[test]
fn manifest_matches_native_spec_and_grants() {
    let manifest = <MessageLatency as Plugin>::manifest();
    assert_eq!(manifest.id, "messageLatency");
    assert_eq!(manifest.name, "MessageLatency");
    assert_eq!(
        manifest.description,
        "Displays an indicator for messages that took ≥n seconds to send"
    );
    assert_eq!(manifest.authors, vec!["aerosstube"]);
    assert_eq!(manifest.tags, vec!["Chat", "Utility"]);
    assert!(!manifest.default_enabled);
    assert!(!manifest.requires_restart);
    assert!(manifest.dependencies.is_empty());
    assert_eq!(
        manifest.needs,
        vec![Grant::Gateway, Grant::IncomingMessage, Grant::DynamicTheme]
    );
    let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, ["latency", "detectDiscordKotlin", "showMillis"]);
}

#[test]
fn message_latency_annotates_slow_messages_and_skips_own_ones() {
    let mut harness = TestHarness::<MessageLatency>::new();
    harness.set_setting("latency", SettingValue::Number(2.0));
    harness.set_setting("showMillis", SettingValue::Bool(true));
    harness.enable().expect("enable messageLatency");

    let sent_ms = 1_750_000_000_000u64;
    let nonce = make_snowflake_for_ms(sent_ms);
    let id = make_snowflake_for_ms(sent_ms + 3_450);

    // Own message is never annotated.
    let self_msg = json!({
        "id": id,
        "nonce": nonce,
        "is_self": true,
        "content": "my slow msg"
    });
    assert!(dispatch_json(&mut harness, self_msg).is_none());

    // Other user's slow message annotated with milliseconds.
    let slow_msg = json!({
        "id": id,
        "nonce": nonce,
        "content": "laggy"
    });
    let out = dispatch_json(&mut harness, slow_msg).expect("slow message annotated");
    assert_eq!(out["content"], "laggy [⏱ 3.450s]");
    assert!(out.get("_phencord_latency").is_none());
    // Re-running is idempotent.
    assert!(dispatch_json(&mut harness, out).is_none());

    // Message without `nonce` must NEVER be mutated with a wall-clock fallback badge.
    let no_nonce_msg = json!({
        "id": id,
        "content": "historical message"
    });
    assert!(dispatch_json(&mut harness, no_nonce_msg).is_none());

    // Fast message under threshold is untouched.
    let fast_id = make_snowflake_for_ms(sent_ms + 500);
    let fast_msg = json!({
        "id": fast_id,
        "nonce": nonce,
        "content": "fast"
    });
    assert!(dispatch_json(&mut harness, fast_msg).is_none());
}

#[test]
fn latency_leaves_every_signed_in_account_alone() {
    let mut harness = TestHarness::<MessageLatency>::new();
    harness.host_mut().own_accounts.insert("42".to_owned());
    harness.host_mut().own_accounts.insert("43".to_owned());
    harness.set_setting("latency", SettingValue::Number(2.0));
    harness.set_setting("detectDiscordKotlin", SettingValue::Bool(true));
    harness.enable().expect("enable messageLatency");

    let sent = 1_750_000_000_000u64;
    let id = make_snowflake_for_ms(sent + 5_000);
    let nonce = make_snowflake_for_ms(sent);

    let own = json!({ "id": id, "nonce": nonce, "author": { "id": "43" }, "content": "x" });
    assert!(dispatch_json(&mut harness, own).is_none());

    let other = json!({ "id": id, "nonce": nonce, "author": { "id": "7" }, "content": "x" });
    let out = dispatch_json(&mut harness, other).expect("foreign message annotated");
    assert_eq!(out["content"], "x [⏱ 5s]");
}

#[test]
fn message_latency_ignores_random_nonces_bots_and_own_messages() {
    let mut harness = TestHarness::<MessageLatency>::new();
    harness.host_mut().current_user_id = Some("42".to_owned());
    harness.set_setting("latency", SettingValue::Number(2.0));
    harness.set_setting("detectDiscordKotlin", SettingValue::Bool(true));
    harness.enable().expect("enable messageLatency");

    let sent = 1_750_000_000_000u64;
    let id = make_snowflake_for_ms(sent + 5_000);
    for nonce in [
        json!("1311768467294899695"),
        json!("3f2a-uuid-nonce"),
        json!(987_654_321u64),
    ] {
        let m = json!({ "id": id, "nonce": nonce, "author": { "id": "7" }, "content": "x" });
        assert!(
            dispatch_json(&mut harness, m).is_none(),
            "nonce {nonce} is no send time"
        );
    }

    let real = make_snowflake_for_ms(sent);
    let bot =
        json!({ "id": id, "nonce": real, "author": { "id": "7", "bot": true }, "content": "x" });
    assert!(dispatch_json(&mut harness, bot).is_none());

    let call = json!({ "id": id, "nonce": real, "type": 3, "author": { "id": "7" }, "content": "x" });
    assert!(dispatch_json(&mut harness, call).is_none());

    let own = json!({ "id": id, "nonce": real, "author": { "id": "42" }, "content": "x" });
    assert!(dispatch_json(&mut harness, own).is_none());

    let slow = json!({ "id": id, "nonce": real, "author": { "id": "7" }, "content": "x" });
    let slow_out = dispatch_json(&mut harness, slow).expect("slow message");
    assert_eq!(slow_out["content"], "x [⏱ 5s]");

    let kotlin =
        json!({ "id": id, "nonce": (sent + 1_000).to_string(), "author": { "id": "7" }, "content": "k" });
    let kotlin_out = dispatch_json(&mut harness, kotlin).expect("kotlin message");
    assert_eq!(kotlin_out["content"], "k [⏱ 4s • Android Kotlin]");

    // Fast kotlin message still shows Android Kotlin badge.
    let fast_kotlin =
        json!({ "id": id, "nonce": (sent + 4_500).to_string(), "author": { "id": "7" }, "content": "" });
    let fast_kotlin_out = dispatch_json(&mut harness, fast_kotlin).expect("fast kotlin message");
    assert_eq!(fast_kotlin_out["content"], "[Android Kotlin]");

    // Disabling kotlin detection skips kotlin nonces.
    harness.set_setting("detectDiscordKotlin", SettingValue::Bool(false));
    let ignored_kotlin =
        json!({ "id": id, "nonce": (sent + 1_000).to_string(), "author": { "id": "7" }, "content": "k" });
    assert!(dispatch_json(&mut harness, ignored_kotlin).is_none());
}

#[test]
fn css_updates_duration_formatting_and_disable_behavior() {
    assert_eq!(format_latency_duration(450, true), "450ms");
    assert_eq!(format_latency_duration(3_450, true), "3.450s");
    assert_eq!(format_latency_duration(65_012, true), "1m 5s 12ms");
    assert_eq!(format_latency_duration(5_000, false), "5s");
    assert_eq!(format_latency_duration(125_000, false), "2m 5s");
    assert_eq!(format_latency_duration(3_720_000, false), "1h 2m");

    let mut harness = TestHarness::<MessageLatency>::new();
    let sent = 1_750_000_000_000u64;
    let slow = json!({
        "id": make_snowflake_for_ms(sent + 5_000),
        "nonce": make_snowflake_for_ms(sent),
        "author": { "id": "7" },
        "content": "x"
    });
    assert!(dispatch_json(&mut harness, slow.clone()).is_none());

    harness.enable().expect("enable messageLatency");
    assert!(harness
        .host()
        .css
        .as_deref()
        .is_some_and(|css| css.contains("--phencord-latency-threshold-s: 2;")));
    harness.set_setting("latency", SettingValue::Number(10.0));
    assert!(harness
        .host()
        .css
        .as_deref()
        .is_some_and(|css| css.contains("--phencord-latency-threshold-s: 10;")));
    assert!(dispatch_json(&mut harness, slow.clone()).is_none());

    harness.disable();
    assert!(harness.host().css.is_none());
    assert!(dispatch_json(&mut harness, slow).is_none());
}
