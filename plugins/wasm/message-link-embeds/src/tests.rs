//! Unit tests for `MessageLinkEmbeds` (`messageLinkEmbeds`).

use phencord_sdk::testing::TestHarness;
use phencord_sdk::{Grant, Plugin, SettingValue, Verdict};
use serde_json::{json, Value};

use super::MessageLinkEmbeds;

fn dispatch_json(harness: &mut TestHarness<MessageLinkEmbeds>, msg: Value) -> Option<Value> {
    match harness.dispatch_incoming(&msg.to_string()) {
        Verdict::Modified(out) => Some(serde_json::from_str(&out).expect("valid json")),
        Verdict::Pass | Verdict::Block => None,
    }
}

#[test]
fn manifest_matches_native_spec_and_grants() {
    let manifest = <MessageLinkEmbeds as Plugin>::manifest();
    assert_eq!(manifest.id, "messageLinkEmbeds");
    assert_eq!(manifest.name, "MessageLinkEmbeds");
    assert_eq!(
        manifest.description,
        "Adds a preview to messages that link another message"
    );
    assert_eq!(manifest.authors, vec!["aerosstube"]);
    assert_eq!(manifest.tags, vec!["Chat", "Appearance"]);
    assert!(!manifest.default_enabled);
    assert!(!manifest.requires_restart);
    assert_eq!(
        manifest.dependencies,
        vec![
            "_api/messageAccessories",
            "_api/messageUpdater",
            "_api/userSettings"
        ]
    );
    assert_eq!(
        manifest.needs,
        vec![Grant::IncomingMessage, Grant::DynamicTheme]
    );
    let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "messageBackgroundColor",
            "listMode",
            "idList",
            "clearMessageCache"
        ]
    );
}

#[test]
fn message_link_embeds_renders_preview_and_clears_cache_on_token_change() {
    let mut harness = TestHarness::<MessageLinkEmbeds>::new();
    harness.set_setting("automodEmbeds", SettingValue::String("always".to_owned()));
    harness.set_setting("messageBackgroundColor", SettingValue::Bool(true));
    harness.enable().expect("enable messageLinkEmbeds");

    assert!(harness
        .host()
        .css
        .as_deref()
        .is_some_and(|css| css.contains("--phencord-mle-mode: \"always\"")));

    let target = json!({
        "id": "123456789012345678",
        "channel_id": "987654321098765432",
        "guild_id": "111111111111111111",
        "type": 0,
        "author": {
            "id": "420000000000000042",
            "username": "Bob",
            "discriminator": "0",
            "avatar": null
        },
        "content": "Pinned announcement",
        "timestamp": "2026-05-01T12:00:00.000Z",
        "embeds": []
    });
    assert!(dispatch_json(&mut harness, target).is_none());

    let linker = json!({
        "id": "123456789012345679",
        "channel_id": "987654321098765432",
        "guild_id": "111111111111111111",
        "author": { "id": "43", "username": "Carol" },
        "content": "See https://discord.com/channels/111111111111111111/987654321098765432/123456789012345678"
    });
    let out = dispatch_json(&mut harness, linker).expect("preview embed inserted");
    assert_eq!(out["embeds"][0]["type"], "rich");
    assert_eq!(out["embeds"][0]["description"], "Pinned announcement");
    assert_eq!(out["embeds"][0]["color"], 0x313338);

    // clearMessageCache clears ONCE on setting transition, not on every subsequent message.
    harness.set_setting(
        "clearMessageCache",
        SettingValue::String("clear-1".to_owned()),
    );
    let target_b = json!({
        "id": "123456789012345681",
        "channel_id": "987654321098765432",
        "guild_id": "111111111111111111",
        "author": { "id": "42", "username": "Bob" },
        "content": "Still cached while token unchanged"
    });
    assert!(dispatch_json(&mut harness, target_b).is_none());
    let linker_b = json!({
        "id": "123456789012345682",
        "channel_id": "987654321098765432",
        "guild_id": "111111111111111111",
        "author": { "id": "43", "username": "Carol" },
        "content": "See https://discord.com/channels/111111111111111111/987654321098765432/123456789012345681"
    });
    let out_b = dispatch_json(&mut harness, linker_b).expect("preview embed inserted");
    assert_eq!(
        out_b["embeds"][0]["description"],
        "Still cached while token unchanged"
    );

    // Link inside code span is ignored.
    let in_code = json!({
        "id": "123456789012345683",
        "channel_id": "987654321098765432",
        "guild_id": "111111111111111111",
        "content": "`https://discord.com/channels/111111111111111111/987654321098765432/123456789012345681`"
    });
    assert!(dispatch_json(&mut harness, in_code).is_none());

    harness.disable();
    assert!(harness.host().css.is_none());
}

#[test]
fn message_link_embeds_isolates_dms_and_untrusted_whitelist_guild_ids() {
    let mut harness = TestHarness::<MessageLinkEmbeds>::new();
    harness.set_setting("listMode", SettingValue::String("whitelist".to_owned()));
    harness.set_setting(
        "idList",
        SettingValue::String("111111111111111111".to_owned()),
    );
    harness.enable().expect("enable messageLinkEmbeds");

    // Cache a private DM (guild_id = None) and a guild message from guild 222.
    let dm = json!({
        "id": "900000000000000001",
        "channel_id": "800000000000000001",
        "content": "super secret DM password",
        "author": { "id": "700000000000000001", "username": "Alice" }
    });
    assert!(dispatch_json(&mut harness, dm).is_none());

    let other_guild = json!({
        "id": "900000000000000002",
        "channel_id": "800000000000000002",
        "guild_id": "222222222222222222",
        "content": "private guild B message",
        "author": { "id": "700000000000000002", "username": "Bob" }
    });
    assert!(dispatch_json(&mut harness, other_guild).is_none());

    // Guild message linking to the private DM must NEVER leak DM content.
    let guild_attacker = json!({
        "id": "900000000000000003",
        "channel_id": "800000000000000003",
        "guild_id": "111111111111111111",
        "content": "https://discord.com/channels/@me/800000000000000001/900000000000000001"
    });
    assert!(dispatch_json(&mut harness, guild_attacker).is_none());

    // Forging whitelisted guild_id 111 in the URL for a message cached in guild 222
    // must NEVER bypass guild isolation.
    let forged_link = json!({
        "id": "900000000000000004",
        "channel_id": "800000000000000003",
        "guild_id": "111111111111111111",
        "content": "https://discord.com/channels/111111111111111111/800000000000000002/900000000000000002"
    });
    assert!(dispatch_json(&mut harness, forged_link).is_none());

    let unverified_whitelist = json!({
        "id": "900000000000000005",
        "channel_id": "800000000000000099",
        "guild_id": "333333333333333333",
        "content": "https://discord.com/channels/111111111111111111/800000000000000098/900000000000000098"
    });
    assert!(dispatch_json(&mut harness, unverified_whitelist).is_none());

    // Deduplication + <=4 embeds cap when multiple cached messages in guild 111 are linked.
    for i in 1..=6u64 {
        let m = json!({
            "id": format!("91000000000000000{i}"),
            "channel_id": "810000000000000001",
            "guild_id": "111111111111111111",
            "content": format!("msg {i}"),
            "author": { "id": "700000000000000001", "username": "Alice" }
        });
        assert!(dispatch_json(&mut harness, m).is_none());
    }
    let multi = json!({
        "id": "920000000000000001",
        "channel_id": "810000000000000001",
        "guild_id": "111111111111111111",
        "content": concat!(
            "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000001 ",
            "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000001 ",
            "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000002 ",
            "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000003 ",
            "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000004 ",
            "https://discord.com/channels/111111111111111111/810000000000000001/910000000000000005"
        )
    });
    let out = dispatch_json(&mut harness, multi).expect("multi embeds inserted");
    assert_eq!(out["embeds"].as_array().map(Vec::len), Some(4));
}

#[test]
fn message_link_embeds_show_history_targets_and_keep_known_guild() {
    let mut harness = TestHarness::<MessageLinkEmbeds>::new();
    harness.enable().expect("enable messageLinkEmbeds");
    let link = |g: &str, c: &str, m: &str| format!("see https://discord.com/channels/{g}/{c}/{m}");
    let linker = |guild: &str, content: String| {
        json!({
            "id": "123456789012345690",
            "channel_id": "222222222222222222",
            "guild_id": guild,
            "author": { "id": "7", "username": "c" },
            "content": content
        })
    };

    // History page: no guild_id on the target.
    let history = json!({
        "id": "123456789012345601",
        "channel_id": "333333333333333333",
        "author": { "id": "8", "username": "b" },
        "content": "from history"
    });
    assert!(dispatch_json(&mut harness, history).is_none());
    let g = "111111111111111111";
    let same_guild = linker(g, link(g, "333333333333333333", "123456789012345601"));
    let out = dispatch_json(&mut harness, same_guild).expect("same-guild history preview");
    assert_eq!(out["embeds"][0]["description"], "from history");

    let other_guild = linker(
        "444444444444444444",
        link(g, "333333333333333333", "123456789012345601"),
    );
    assert!(dispatch_json(&mut harness, other_guild).is_none());

    // A live copy with guild_id, then a copy without it: the guild stays known.
    let mut live = json!({
        "id": "123456789012345602",
        "channel_id": "333333333333333333",
        "guild_id": g,
        "author": { "id": "8", "username": "b" },
        "content": "live text"
    });
    assert!(dispatch_json(&mut harness, live.clone()).is_none());
    live.as_object_mut().expect("object").remove("guild_id");
    assert!(dispatch_json(&mut harness, live).is_none());

    let cross = linker(
        "444444444444444444",
        link(g, "333333333333333333", "123456789012345602"),
    );
    let cross_out = dispatch_json(&mut harness, cross).expect("known guild preserved");
    assert_eq!(cross_out["embeds"][0]["description"], "live text");

    // Never loaded: no empty stub card.
    let unknown = linker(g, link(g, "333333333333333333", "123456789012345609"));
    assert!(dispatch_json(&mut harness, unknown).is_none());
}

#[test]
fn message_link_embeds_blacklist_and_existing_embeds_dedup() {
    let mut harness = TestHarness::<MessageLinkEmbeds>::new();
    harness.set_setting("listMode", SettingValue::String("blacklist".to_owned()));
    harness.set_setting(
        "idList",
        SettingValue::String("555555555555555555".to_owned()),
    );
    harness.enable().expect("enable messageLinkEmbeds");

    let target = json!({
        "id": "930000000000000001",
        "channel_id": "830000000000000001",
        "guild_id": "111111111111111111",
        "author": { "id": "555555555555555555", "username": "Blocked" },
        "content": "should not preview"
    });
    assert!(dispatch_json(&mut harness, target).is_none());
    let linker = json!({
        "id": "930000000000000002",
        "channel_id": "830000000000000001",
        "guild_id": "111111111111111111",
        "content": "https://discord.com/channels/111111111111111111/830000000000000001/930000000000000001"
    });
    assert!(dispatch_json(&mut harness, linker).is_none());

    let allowed = json!({
        "id": "930000000000000003",
        "channel_id": "830000000000000001",
        "guild_id": "111111111111111111",
        "author": { "id": "777", "username": "Allowed" },
        "content": "ok"
    });
    assert!(dispatch_json(&mut harness, allowed).is_none());
    let already_embedded = json!({
        "id": "930000000000000004",
        "channel_id": "830000000000000001",
        "guild_id": "111111111111111111",
        "embeds": [{
            "url": "https://ptb.discord.com/channels/111111111111111111/830000000000000001/930000000000000003"
        }],
        "content": "https://discord.com/channels/111111111111111111/830000000000000001/930000000000000003"
    });
    assert!(dispatch_json(&mut harness, already_embedded).is_none());
}

#[test]
fn message_link_embeds_rejects_oversized_ids() {
    let mut harness = TestHarness::<MessageLinkEmbeds>::new();
    harness.enable().expect("enable messageLinkEmbeds");

    let huge = "9".repeat(128);
    let oversized_target = json!({
        "id": huge,
        "channel_id": "830000000000000001",
        "guild_id": "111111111111111111",
        "author": { "id": "777", "username": "Alice" },
        "content": "should not be cached"
    });
    assert!(dispatch_json(&mut harness, oversized_target).is_none());
    assert!(harness.plugin().cache.get("830000000000000001", &huge).is_none());

    let oversized_meta = json!({
        "id": "930000000000000099",
        "channel_id": "830000000000000001",
        "guild_id": huge,
        "author": { "id": huge, "username": "Alice" },
        "content": "meta dropped"
    });
    assert!(dispatch_json(&mut harness, oversized_meta).is_none());
    let cached = harness
        .plugin()
        .cache
        .get("830000000000000001", "930000000000000099")
        .expect("valid id cached");
    assert!(cached.guild_id.is_none());
    assert!(cached.author_id.is_none());
}
