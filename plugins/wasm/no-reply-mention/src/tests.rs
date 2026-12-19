//! Unit tests for `NoReplyMention` (`noReplyMention`).

use phencord_sdk::testing::{MockHost, TestHarness};
use phencord_sdk::{Grant, SettingValue, Verdict};
use serde_json::{json, Value};

use super::*;

#[test]
fn manifest_matches_native_spec_and_settings() {
    let manifest = NoReplyMention::manifest();
    assert_eq!(manifest.id, "noReplyMention");
    assert_eq!(manifest.name, "NoReplyMention");
    assert_eq!(manifest.description, "Disables reply pings by default");
    assert_eq!(manifest.authors, vec!["aerosstube"]);
    assert_eq!(manifest.tags, vec!["Chat", "Notifications"]);
    assert!(!manifest.default_enabled);
    assert!(!manifest.requires_restart);
    assert_eq!(
        manifest.needs,
        vec![Grant::OutgoingMessage, Grant::IncomingMessage]
    );
    let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, vec!["userList", "roleList", "shouldPingListed"]);
    assert!(manifest.settings.iter().all(|s| s.key != "inverseShiftReply"));
}

#[test]
fn no_reply_mention_keeps_text_mentions_and_uses_the_lists() {
    let all = json!(["users", "roles", "everyone"]);
    let off = json!({ "parse": ["users", "roles", "everyone"], "replied_user": false });
    let reply_on = |mid: &str| {
        json!({
            "content": "hi <@77>",
            "message_reference": { "channel_id": "1", "guild_id": "9", "message_id": mid }
        })
        .to_string()
    };

    let mut harness = TestHarness::<NoReplyMention>::new();
    harness.enable().expect("enable");

    let from_42 = json!({
        "id": "8800000000000000002",
        "channel_id": "1",
        "guild_id": "9",
        "author": { "id": "42" },
        "member": { "roles": ["500", null] },
        "mentions": [{ "id": "77", "member": { "roles": ["600"] } }]
    })
    .to_string();
    let from_88 = json!({
        "id": "8800000000000000003",
        "channel_id": "1",
        "author": { "id": "88" }
    })
    .to_string();
    assert_eq!(harness.dispatch_incoming(&from_42), Verdict::Pass);
    assert_eq!(harness.dispatch_incoming(&from_88), Verdict::Pass);

    let normal = json!({ "content": "hi" }).to_string();
    assert_eq!(harness.dispatch_outgoing(&normal), Verdict::Pass);

    // Default: author is not pinged, text mentions stay enabled.
    let Verdict::Modified(reply_out) = harness.dispatch_outgoing(&reply_on("8800000000000000002"))
    else {
        panic!("expected modified reply");
    };
    let reply_val: Value = serde_json::from_str(&reply_out).unwrap();
    assert_eq!(reply_val["allowed_mentions"], off);
    assert_eq!(reply_val["allowed_mentions"]["parse"], all);

    let mut reply_off = serde_json::from_str::<Value>(&reply_on("8800000000000000002")).unwrap();
    reply_off["allowed_mentions"] = off.clone();
    assert_eq!(
        harness.dispatch_outgoing(&reply_off.to_string()),
        Verdict::Pass
    );

    // "Only ping the listed": listed author or author role keeps Discord's ping.
    for (key, list) in [("userList", "42, 1234"), ("roleList", "500")] {
        let mut host = MockHost::for_plugin::<NoReplyMention>();
        host.set_string(key, list);
        host.set_string("shouldPingListed", "true");
        let mut h = TestHarness::<NoReplyMention>::with_host(host);
        h.enable().expect("enable");
        assert_eq!(h.dispatch_incoming(&from_42), Verdict::Pass);
        assert_eq!(h.dispatch_incoming(&from_88), Verdict::Pass);
        assert_eq!(
            h.dispatch_outgoing(&reply_on("8800000000000000002")),
            Verdict::Pass,
            "{key}"
        );
        let Verdict::Modified(other_out) = h.dispatch_outgoing(&reply_on("8800000000000000003"))
        else {
            panic!("expected modified reply for {key}");
        };
        assert_eq!(
            serde_json::from_str::<Value>(&other_out).unwrap()["allowed_mentions"],
            off,
            "{key}"
        );
    }

    // Role of someone mentioned in the message is not the author's role.
    let mut host_role = MockHost::for_plugin::<NoReplyMention>();
    host_role.set_string("roleList", "600");
    let mut h_role = TestHarness::<NoReplyMention>::with_host(host_role);
    h_role.enable().expect("enable");
    assert_eq!(h_role.dispatch_incoming(&from_42), Verdict::Pass);
    assert!(matches!(
        h_role.dispatch_outgoing(&reply_on("8800000000000000002")),
        Verdict::Modified(_)
    ));

    // "Do not ping the listed": listed author is silenced, everybody else is pinged.
    let mut host_exempt = MockHost::for_plugin::<NoReplyMention>();
    host_exempt.set_string("userList", "42");
    host_exempt.set_string("shouldPingListed", "false");
    let mut h_exempt = TestHarness::<NoReplyMention>::with_host(host_exempt);
    h_exempt.enable().expect("enable");
    assert_eq!(h_exempt.dispatch_incoming(&from_42), Verdict::Pass);
    assert_eq!(h_exempt.dispatch_incoming(&from_88), Verdict::Pass);

    let Verdict::Modified(to_42) = h_exempt.dispatch_outgoing(&reply_on("8800000000000000002"))
    else {
        panic!("expected muted ping for listed user");
    };
    assert_eq!(
        serde_json::from_str::<Value>(&to_42).unwrap()["allowed_mentions"],
        off
    );
    for mid in ["8800000000000000003", "8800000000000000009"] {
        assert_eq!(h_exempt.dispatch_outgoing(&reply_on(mid)), Verdict::Pass);
    }

    // Existing reply-bar OFF stays OFF even with legacy `inverseShiftReply` set.
    let mut off_listed = serde_json::from_str::<Value>(&reply_on("8800000000000000003")).unwrap();
    off_listed["allowed_mentions"] = off.clone();
    assert_eq!(
        h_exempt.dispatch_outgoing(&off_listed.to_string()),
        Verdict::Pass
    );
    h_exempt.set_setting("inverseShiftReply", SettingValue::Bool(true));
    let mut shift_reply = serde_json::from_str::<Value>(&reply_on("8800000000000000002")).unwrap();
    shift_reply["allowed_mentions"] = off;
    assert_eq!(
        h_exempt.dispatch_outgoing(&shift_reply.to_string()),
        Verdict::Pass
    );

    // Turning the plugin off forgets seen messages.
    h_exempt.disable();
    assert_eq!(
        h_exempt.dispatch_outgoing(&reply_on("8800000000000000002")),
        Verdict::Pass
    );
}

#[test]
fn role_cache_bounds_100_role_spam_and_live_setting_changes_apply() {
    use crate::state::{MAX_ROLES_PER_MEMBER, MAX_ROLE_CACHE_BYTES, MAX_ROLE_TARGETS};

    let mut harness = TestHarness::<NoReplyMention>::new();
    harness.enable().expect("enable");

    // 5000 distinct members each carrying 120 roles, plus one oversized 400-role member.
    let roles_120: Vec<String> = (1000..1120).map(|r| r.to_string()).collect();
    for i in 0..5000usize {
        let msg = json!({
            "id": format!("{}", 900_000 + i),
            "channel_id": "1",
            "guild_id": "777",
            "author": { "id": format!("{}", 10_000 + i) },
            "member": { "roles": roles_120 }
        })
        .to_string();
        assert_eq!(harness.dispatch_incoming(&msg), Verdict::Pass);
    }
    let roles_400: Vec<String> = (2000..2400).map(|r| r.to_string()).collect();
    let big_msg = json!({
        "id": "999999",
        "channel_id": "1",
        "guild_id": "777",
        "author": { "id": "55555" },
        "member": { "roles": roles_400 }
    })
    .to_string();
    assert_eq!(harness.dispatch_incoming(&big_msg), Verdict::Pass);

    let (count, bytes) = harness.plugin().targets.role_stats();
    assert!(count <= MAX_ROLE_TARGETS, "role entries exceeded cap: {count}");
    assert!(
        bytes <= MAX_ROLE_CACHE_BYTES,
        "role bytes exceeded 2 MiB cap: {bytes}"
    );
    let (_author, big_roles) = harness.plugin().targets.lookup("999999", Some("777"));
    assert_eq!(big_roles.len(), MAX_ROLES_PER_MEMBER);

    // Live setting changes via `set_setting` take effect immediately without re-enabling.
    let reply_big = json!({
        "content": "ping?",
        "message_reference": { "channel_id": "1", "guild_id": "777", "message_id": "999999" }
    })
    .to_string();
    assert!(matches!(
        harness.dispatch_outgoing(&reply_big),
        Verdict::Modified(_)
    ));
    harness.set_setting("userList", SettingValue::String("55555".to_owned()));
    assert_eq!(harness.dispatch_outgoing(&reply_big), Verdict::Pass);
    harness.set_setting(
        "shouldPingListed",
        SettingValue::String("false".to_owned()),
    );
    assert!(matches!(
        harness.dispatch_outgoing(&reply_big),
        Verdict::Modified(_)
    ));
    harness.disable();
}
