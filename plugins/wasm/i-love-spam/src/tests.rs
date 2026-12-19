//! Unit tests for `iLoveSpam`.

use phencord_sdk::testing::TestHarness;
use phencord_sdk::{Grant, Plugin, Verdict};
use serde_json::{json, Value};

use super::{ILoveSpam, MAX_REFERENCED_DEPTH, SPAM_CSS, USER_FLAG_SPAMMER};

const MSG_FLAG_SUPPRESS_EMBEDS: u64 = 1 << 2;
const MSG_FLAG_SPAM_COLLAPSE: u64 = 1 << 10;

#[test]
fn manifest_matches_native_spec_and_grants() {
    let manifest = <ILoveSpam as Plugin>::manifest();
    assert_eq!(manifest.id, "iLoveSpam");
    assert_eq!(manifest.name, "iLoveSpam");
    assert_eq!(
        manifest.description,
        "Do not hide messages from 'likely spammers'"
    );
    assert_eq!(manifest.authors, vec!["aerosstube"]);
    assert_eq!(manifest.tags, vec!["Utility", "Chat"]);
    assert!(!manifest.default_enabled);
    assert!(!manifest.requires_restart);
    assert!(manifest.dependencies.is_empty());
    assert_eq!(
        manifest.needs,
        vec![Grant::IncomingMessage, Grant::DynamicTheme]
    );
    assert!(manifest.settings.is_empty());
}

#[test]
fn ilove_spam_strips_spam_collapse_and_spammer_flags() {
    let mut harness = TestHarness::<ILoveSpam>::new();
    harness.enable().expect("enable iLoveSpam");
    assert_eq!(harness.host().css.as_deref(), Some(SPAM_CSS));

    let msg = json!({
        "id": "123456789012345678",
        "flags": MSG_FLAG_SPAM_COLLAPSE | MSG_FLAG_SUPPRESS_EMBEDS,
        "spam": true,
        "is_spam": true,
        "author": {
            "id": "500",
            "username": "suspect",
            "public_flags": USER_FLAG_SPAMMER,
            "flags": USER_FLAG_SPAMMER | 2
        }
    })
    .to_string();

    let Verdict::Modified(out_json) = harness.dispatch_incoming(&msg) else {
        panic!("expected Modified verdict");
    };
    let out: Value = serde_json::from_str(&out_json).expect("valid json");
    // 1 << 10 is SHOULD_SHOW_LINK_NOT_DISCORD_WARNING in Phoenix, not a spam mark: kept.
    assert_eq!(
        out["flags"].as_u64(),
        Some(MSG_FLAG_SPAM_COLLAPSE | MSG_FLAG_SUPPRESS_EMBEDS)
    );
    assert_eq!(out["spam"], Value::Bool(false));
    assert_eq!(out["is_spam"], Value::Bool(false));
    assert_eq!(out["author"]["public_flags"].as_u64(), Some(0));
    assert_eq!(out["author"]["flags"].as_u64(), Some(2));
}

#[test]
fn ilove_spam_clears_spammer_flag_in_mentions_and_keeps_link_warning_flag() {
    let mut harness = TestHarness::<ILoveSpam>::new();
    harness.enable().expect("enable iLoveSpam");

    let msg = json!({
        "id": "1",
        "flags": MSG_FLAG_SPAM_COLLAPSE,
        "author": { "id": "2", "public_flags": 0 },
        "mentions": [{ "id": "3", "public_flags": USER_FLAG_SPAMMER | 1 }],
        "referenced_message": {
            "id": "4",
            "mentions": [{ "id": "3", "public_flags": USER_FLAG_SPAMMER }]
        }
    })
    .to_string();

    let Verdict::Modified(out_json) = harness.dispatch_incoming(&msg) else {
        panic!("expected Modified verdict");
    };
    let out: Value = serde_json::from_str(&out_json).expect("valid json");
    assert_eq!(out["mentions"][0]["public_flags"], 1);
    assert_eq!(out["referenced_message"]["mentions"][0]["public_flags"], 0);
    assert_eq!(out["flags"], MSG_FLAG_SPAM_COLLAPSE);
}

#[test]
fn disable_clears_css_and_clean_messages_or_deep_nesting_pass() {
    let mut harness = TestHarness::<ILoveSpam>::new();
    let dirty = json!({ "id": "1", "spam": true }).to_string();
    assert_eq!(harness.dispatch_incoming(&dirty), Verdict::Pass);

    harness.enable().expect("enable iLoveSpam");
    let clean = json!({ "id": "1", "author": { "id": "2", "public_flags": 1 } }).to_string();
    assert_eq!(harness.dispatch_incoming(&clean), Verdict::Pass);
    assert_eq!(harness.dispatch_incoming("bad-json"), Verdict::Pass);

    let mut nested = json!({ "id": "leaf", "spam": true });
    for i in 0..MAX_REFERENCED_DEPTH {
        nested = json!({ "id": i.to_string(), "referenced_message": nested });
    }
    assert_eq!(
        harness.dispatch_incoming(&nested.to_string()),
        Verdict::Pass
    );

    harness.disable();
    assert!(harness.host().css.is_none());
    assert_eq!(harness.dispatch_incoming(&dirty), Verdict::Pass);
}
