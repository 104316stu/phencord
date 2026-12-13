//! Unit tests for `message_pipeline` (part B: latency, spam, blocked, jump, link embeds, valid reply/user, click, quick reply, preview, who reacted).

use std::sync::PoisonError;

use phencord_common::PhencordConfig;
use serde_json::{json, Value};

use crate::plugins::api::{NativePlugin, PluginContext};

use super::blocked_and_preview::{
    build_direct_jump_url, NoBlockedMessagesPlugin, NoUnblockToJumpPlugin, PreviewMessagePlugin,
};
use super::helpers::{
    MSG_FLAG_EPHEMERAL, MSG_FLAG_SPAM_COLLAPSE, MSG_FLAG_SUPPRESS_EMBEDS, USER_FLAG_SPAMMER,
};
use super::message_link_embeds::MessageLinkEmbedsPlugin;
use super::quick_reply::QuickReplyPlugin;
use super::spam_click_latency::{
    resolve_message_click_action, ClickEventContext, ILoveSpamPlugin, MessageClickAction,
    MessageClickActionsPlugin, MessageLatencyPlugin,
};
use super::tests_a::make_snowflake_for_ms;
use super::valid_entities::{ValidReplyPlugin, ValidUserPlugin};
use super::who_reacted::WhoReactedPlugin;

#[test]
fn message_latency_annotates_slow_messages_and_respects_ignore_self() {
    let plugin = MessageLatencyPlugin;
    let mut cfg = PhencordConfig::default();
    cfg.set_plugin_setting("messageLatency", "latency", Value::from(2.0));
    cfg.set_plugin_setting("messageLatency", "showMillis", Value::Bool(true));
    cfg.set_plugin_setting("messageLatency", "ignoreSelf", Value::Bool(true));
    let ctx = PluginContext::new(plugin.spec(), &cfg);

    let sent_ms = 1_750_000_000_000u64;
    let nonce = make_snowflake_for_ms(sent_ms);
    let id = make_snowflake_for_ms(sent_ms + 3_450);

    // Self message ignored when ignoreSelf = true.
    let mut self_msg = json!({
        "id": id,
        "nonce": nonce,
        "is_self": true,
        "content": "my slow msg"
    });
    assert!(!plugin.on_incoming_message(&mut self_msg, &ctx));

    // Other user's slow message annotated with milliseconds.
    let mut slow_msg = json!({
        "id": id,
        "nonce": nonce,
        "content": "laggy"
    });
    assert!(plugin.on_incoming_message(&mut slow_msg, &ctx));
    assert_eq!(slow_msg["content"], "laggy [⏱ 3.450s]");
    assert!(slow_msg.get("_phencord_latency").is_none());

    // Message without `nonce` must NEVER be mutated with a wall-clock fallback badge.
    let mut no_nonce_msg = json!({
        "id": id,
        "content": "historical message"
    });
    assert!(!plugin.on_incoming_message(&mut no_nonce_msg, &ctx));
    assert_eq!(no_nonce_msg["content"], "historical message");

    // Fast message under threshold is untouched.
    let fast_id = make_snowflake_for_ms(sent_ms + 500);
    let mut fast_msg = json!({
        "id": fast_id,
        "nonce": nonce,
        "content": "fast"
    });
    assert!(!plugin.on_incoming_message(&mut fast_msg, &ctx));
}

#[test]
fn ilove_spam_strips_spam_collapse_and_spammer_flags() {
    let plugin = ILoveSpamPlugin;
    let cfg = PhencordConfig::default();
    let ctx = PluginContext::new(plugin.spec(), &cfg);

    let mut msg = json!({
        "id": "123456789012345678",
        "flags": MSG_FLAG_SPAM_COLLAPSE | MSG_FLAG_SUPPRESS_EMBEDS,
        "spam": true,
        "author": { "id": "500", "username": "suspect", "public_flags": USER_FLAG_SPAMMER }
    });
    assert!(plugin.on_incoming_message(&mut msg, &ctx));
    assert_eq!(msg["flags"].as_u64(), Some(MSG_FLAG_SUPPRESS_EMBEDS));
    assert_eq!(msg["spam"], Value::Bool(false));
    assert_eq!(msg["author"]["public_flags"].as_u64(), Some(0));
}

#[test]
fn no_blocked_messages_and_no_unblock_to_jump_work_as_configured() {
    let blocker = NoBlockedMessagesPlugin::new();
    blocker.add_blocked_id("666");
    blocker.add_ignored_id("777");

    let mut cfg = PhencordConfig::default();
    cfg.set_plugin_setting("noBlockedMessages", "ignoreMessages", Value::Bool(true));
    cfg.set_plugin_setting("noBlockedMessages", "applyToIgnoredUsers", Value::Bool(false));
    let ctx = PluginContext::new(blocker.spec(), &cfg);

    // Blocked user message redacted completely.
    let mut blocked = json!({
        "id": "1",
        "author": { "id": "666", "username": "troll" },
        "content": "annoying spam",
        "embeds": [{ "title": "x" }]
    });
    assert!(blocker.on_incoming_message(&mut blocked, &ctx));
    assert_eq!(blocked["content"], "");
    assert_eq!(blocked["embeds"].as_array().map(Vec::len), Some(0));
    assert!(blocked.get("_phencord_blocked_hidden").is_none());

    // Ignored user passes when applyToIgnoredUsers = false.
    let mut ignored = json!({
        "id": "2",
        "author": { "id": "777", "username": "quiet" },
        "content": "hello"
    });
    assert!(!blocker.on_incoming_message(&mut ignored, &ctx));
    assert_eq!(ignored["content"], "hello");

    // Ignored user redacted when applyToIgnoredUsers = true.
    cfg.set_plugin_setting("noBlockedMessages", "applyToIgnoredUsers", Value::Bool(true));
    let ctx2 = PluginContext::new(blocker.spec(), &cfg);
    assert!(blocker.on_incoming_message(&mut ignored, &ctx2));
    assert_eq!(ignored["content"], "");

    // NoUnblockToJump clears jump gates and validates snowflakes in direct jump URLs.
    let jump = NoUnblockToJumpPlugin;
    let jump_ctx = PluginContext::new(jump.spec(), &cfg);
    let mut reply = json!({
        "id": "99",
        "message_reference": {
            "guild_id": "100000000000000010",
            "channel_id": "200000000000000020",
            "message_id": "300000000000000030"
        },
        "referenced_message": { "id": "300000000000000030", "blocked": true, "flags": MSG_FLAG_SPAM_COLLAPSE }
    });
    assert!(jump.on_incoming_message(&mut reply, &jump_ctx));
    assert_eq!(reply["referenced_message"]["flags"].as_u64(), Some(0));
    assert!(reply.get("_phencord_direct_jump").is_none());
    assert_eq!(
        build_direct_jump_url(reply["message_reference"].as_object().unwrap()).as_deref(),
        Some("https://discord.com/channels/100000000000000010/200000000000000020/300000000000000030")
    );
    // Rejects non-snowflake injection in message_reference.
    let bad_ref = json!({ "guild_id": "../evil", "channel_id": "200000000000000020", "message_id": "300000000000000030" });
    assert!(build_direct_jump_url(bad_ref.as_object().unwrap()).is_none());
}

#[test]
fn message_link_embeds_valid_reply_valid_user_and_helpers() {
    let _theme_guard = crate::plugins::api::THEME_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    // MessageLinkEmbeds
    let mle = MessageLinkEmbedsPlugin::new();
    let mut cfg = PhencordConfig::default();
    cfg.set_plugin_setting(
        "messageLinkEmbeds",
        "automodEmbeds",
        Value::String("always".to_owned()),
    );
    cfg.set_plugin_setting("messageLinkEmbeds", "messageBackgroundColor", Value::Bool(true));
    let mle_ctx = PluginContext::new(mle.spec(), &cfg);

    let mut target = json!({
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
        "tts": false,
        "mention_everyone": false,
        "pinned": true,
        "mentions": [],
        "mention_roles": [],
        "attachments": [],
        "embeds": []
    });
    mle.on_incoming_message(&mut target, &mle_ctx);

    let mut linker = json!({
        "id": "123456789012345679",
        "channel_id": "987654321098765432",
        "guild_id": "111111111111111111",
        "author": { "id": "43", "username": "Carol" },
        "content": "See https://discord.com/channels/111111111111111111/987654321098765432/123456789012345678"
    });
    assert!(mle.on_incoming_message(&mut linker, &mle_ctx));
    assert_eq!(linker["embeds"][0]["type"], "auto_moderation_message");
    assert_eq!(linker["embeds"][0]["description"], "Pinned announcement");
    assert_eq!(linker["embeds"][0]["color"], 0x313338);

    // clearMessageCache clears ONCE on setting transition, not on every subsequent message.
    cfg.set_plugin_setting(
        "messageLinkEmbeds",
        "clearMessageCache",
        Value::String("clear-1".to_owned()),
    );
    let mle_ctx_clear = PluginContext::new(mle.spec(), &cfg);
    mle.on_settings_changed(&mle_ctx_clear);
    let mut target_b = json!({
        "id": "123456789012345681",
        "channel_id": "987654321098765432",
        "guild_id": "111111111111111111",
        "author": { "id": "42", "username": "Bob" },
        "content": "Still cached while token unchanged"
    });
    mle.on_incoming_message(&mut target_b, &mle_ctx_clear);
    let mut linker_b = json!({
        "id": "123456789012345682",
        "channel_id": "987654321098765432",
        "guild_id": "111111111111111111",
        "author": { "id": "43", "username": "Carol" },
        "content": "See https://discord.com/channels/111111111111111111/987654321098765432/123456789012345681"
    });
    assert!(mle.on_incoming_message(&mut linker_b, &mle_ctx_clear));
    assert_eq!(
        linker_b["embeds"][0]["description"],
        "Still cached while token unchanged"
    );
    mle.on_disable(&mle_ctx_clear);

    // ValidReply: hydrates ONLY absent `referenced_message` from genuine cached messages,
    // never overwrites explicit `referenced_message: null` (deleted message), and never
    // fabricates fake stubs.
    let vr = ValidReplyPlugin::new();
    let vr_ctx = PluginContext::new(vr.spec(), &cfg);
    vr.on_incoming_message(&mut target, &vr_ctx);
    let mut orphan_reply = json!({
        "id": "123456789012345680",
        "channel_id": "987654321098765432",
        "author": { "id": "430000000000000043", "username": "Carol", "avatar": null },
        "content": "Agree!",
        "timestamp": "2026-05-01T12:01:00.000Z",
        "tts": false,
        "mention_everyone": false,
        "pinned": false,
        "message_reference": {
            "channel_id": "987654321098765432",
            "message_id": "123456789012345678"
        }
    });
    assert!(vr.on_incoming_message(&mut orphan_reply, &vr_ctx));
    assert_eq!(
        orphan_reply["referenced_message"]["content"],
        "Pinned announcement"
    );
    assert_eq!(orphan_reply["referenced_message"]["tts"], Value::Bool(false));
    assert_eq!(
        orphan_reply["referenced_message"]["mention_everyone"],
        Value::Bool(false)
    );
    assert_eq!(orphan_reply["referenced_message"]["pinned"], Value::Bool(true));

    // Explicit `referenced_message: null` (deleted original message) must NOT be overwritten.
    let mut deleted_ref_reply = json!({
        "id": "123456789012345684",
        "channel_id": "987654321098765432",
        "author": { "id": "430000000000000043", "username": "Carol", "avatar": null },
        "content": "Replied to deleted",
        "timestamp": "2026-05-01T12:01:30.000Z",
        "tts": false,
        "mention_everyone": false,
        "pinned": false,
        "message_reference": {
            "channel_id": "987654321098765432",
            "message_id": "123456789012345678"
        },
        "referenced_message": null
    });
    assert!(!vr.on_incoming_message(&mut deleted_ref_reply, &vr_ctx));
    assert!(deleted_ref_reply["referenced_message"].is_null());

    let mut uncached_orphan = json!({
        "id": "123456789012345683",
        "channel_id": "987654321098765432",
        "author": { "id": "430000000000000043", "username": "Carol", "avatar": null },
        "content": "Missing ref",
        "timestamp": "2026-05-01T12:02:00.000Z",
        "tts": false,
        "mention_everyone": false,
        "pinned": false,
        "message_reference": {
            "channel_id": "987654321098765432",
            "message_id": "999999999999999999"
        },
        "referenced_message": null
    });
    assert!(!vr.on_incoming_message(&mut uncached_orphan, &vr_ctx));
    assert!(uncached_orphan["referenced_message"].is_null());
    vr.on_disable(&vr_ctx);
    assert!(vr.cache.lock().unwrap_or_else(PoisonError::into_inner).messages.is_empty());

    // ValidUser: hydrates ONLY from genuine cached users, never fabricates incomplete fakes.
    let vu = ValidUserPlugin::new();
    let vu_ctx = PluginContext::new(vu.spec(), &cfg);
    let mut msg_uncached_mention = json!({
        "id": "200",
        "author": { "id": "111111111111111111", "username": "Alice", "avatar": null },
        "content": "Hey <@222222222222222222>!",
        "mentions": []
    });
    assert!(!vu.on_incoming_message(&mut msg_uncached_mention, &vu_ctx));
    assert_eq!(msg_uncached_mention["mentions"].as_array().map(Vec::len), Some(0));

    // Seed genuine user 222222222222222222 into ValidUser cache.
    let mut real_user_msg = json!({
        "id": "201",
        "author": {
            "id": "222222222222222222",
            "username": "BobReal",
            "discriminator": "0",
            "avatar": "hash_abc"
        },
        "content": "I am real"
    });
    assert!(!vu.on_incoming_message(&mut real_user_msg, &vu_ctx));

    let mut msg_with_mention = json!({
        "id": "202",
        "author": { "id": "111111111111111111", "username": "Alice", "avatar": null },
        "content": "Hey <@222222222222222222>!",
        "mentions": []
    });
    assert!(vu.on_incoming_message(&mut msg_with_mention, &vu_ctx));
    assert_eq!(msg_with_mention["mentions"][0]["id"], "222222222222222222");
    assert_eq!(msg_with_mention["mentions"][0]["username"], "BobReal");
    assert_eq!(msg_with_mention["mentions"][0]["avatar"], "hash_abc");
    vu.on_disable(&vu_ctx);
    assert!(vu.cache.lock().unwrap_or_else(PoisonError::into_inner).users.is_empty());

    // MessageClickActions
    let mca = MessageClickActionsPlugin;
    let mca_ctx = PluginContext::new(mca.spec(), &cfg);
    assert_eq!(
        resolve_message_click_action(
            ClickEventContext {
                click_count: 1,
                backspace_held: true,
                can_delete: true,
                ..Default::default()
            },
            &mca_ctx
        ),
        MessageClickAction::Delete
    );
    assert_eq!(
        resolve_message_click_action(
            ClickEventContext {
                click_count: 2,
                is_own_message: true,
                can_edit: true,
                ..Default::default()
            },
            &mca_ctx
        ),
        MessageClickAction::Edit
    );

    // QuickReply
    let qr = QuickReplyPlugin::new();
    cfg.set_plugin_setting("quickReply", "shouldMention", Value::String("0".to_owned()));
    let qr_ctx = PluginContext::new(qr.spec(), &cfg);
    let mut inc1 = json!({ "id": "1", "channel_id": "50", "author": { "id": "7" }, "content": "a" });
    let mut inc2 = json!({ "id": "2", "channel_id": "50", "author": { "id": "8" }, "content": "b" });
    qr.on_incoming_message(&mut inc1, &qr_ctx);
    qr.on_incoming_message(&mut inc2, &qr_ctx);
    assert_eq!(qr.navigate("50", None, true, false).as_deref(), Some("2"));
    assert_eq!(qr.navigate("50", Some("2"), true, false).as_deref(), Some("1"));
    // Discord's own replies keep the ping chosen in the reply bar (ping on = no allowed_mentions).
    let off = json!({ "parse": ["users", "roles", "everyone"], "replied_user": false });
    for body in [
        json!({ "content": "yo", "message_reference": { "message_id": "2" } }),
        json!({ "content": "yo", "message_reference": { "message_id": "2" }, "allowed_mentions": off }),
    ] {
        let mut out = body.clone();
        assert!(!qr.on_outgoing_message(&mut out, &qr_ctx));
        assert_eq!(out, body);
    }
    // `/reply` builds its own reply, so Should Mention decides its ping.
    let mut cmd = json!({ "channel_id": "50", "content": "/reply yo" });
    assert!(qr.on_outgoing_message(&mut cmd, &qr_ctx));
    assert_eq!(cmd["content"], "yo");
    assert_eq!(cmd["message_reference"], json!({ "channel_id": "50", "message_id": "2" }));
    assert_eq!(cmd["allowed_mentions"], off);

    // PreviewMessage: stores preview locally without stripping `/preview` or broadcasting drafts.
    let pm = PreviewMessagePlugin::new();
    let pm_ctx = PluginContext::new(pm.spec(), &cfg);
    let mut preview_out = json!({
        "content": "/preview Hello <@123456789012345678> <t:1700000000:R>",
        "flags": 0
    });
    assert!(!pm.on_outgoing_message(&mut preview_out, &pm_ctx));
    assert_eq!(
        preview_out["content"],
        "/preview Hello <@123456789012345678> <t:1700000000:R>"
    );
    assert_eq!(preview_out["flags"].as_u64().unwrap_or(0) & MSG_FLAG_EPHEMERAL, 0);
    assert_eq!(pm.latest_preview().map(|p| p.mention_count), Some(1));
    assert_eq!(pm.latest_preview().map(|p| p.timestamp_count), Some(1));

    // WhoReacted: caches validated reactors in RAM without injecting unread synthetic JSON keys.
    let wr = WhoReactedPlugin::new();
    let wr_ctx = PluginContext::new(wr.spec(), &cfg);
    let mut reacted = json!({
        "id": "555",
        "reactions": [{
            "count": 1,
            "emoji": { "name": "🔥" },
            "users": [{ "id": "123456789012345678", "username": "Dana", "avatar": "abc123" }]
        }]
    });
    assert!(!wr.on_incoming_message(&mut reacted, &wr_ctx));
    assert!(reacted["reactions"][0].get("_phencord_who_reacted").is_none());
    {
        let cache = wr.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let cached = cache.get("555", "🔥").expect("reactors cached");
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].username, "Dana");
        assert!(cached[0].avatar_url.contains("cdn.discordapp.com/avatars/123456789012345678/abc123.webp"));
    }
    assert!(wr.dynamic_css(&wr_ctx).unwrap_or_default().contains("cursor: pointer"));

    // Verify on_disable clears in-memory caches cleanly on remaining stateful plugins.
    qr.on_disable(&qr_ctx);
    assert!(qr.navigate("50", None, true, false).is_none());
    pm.on_disable(&pm_ctx);
    assert!(pm.latest_preview().is_none());
    wr.on_disable(&wr_ctx);
    assert!(wr.cache.lock().unwrap_or_else(PoisonError::into_inner).reactors.is_empty());

    let nb = NoBlockedMessagesPlugin::new();
    let nb_ctx = PluginContext::new(nb.spec(), &cfg);
    nb.add_blocked_id("666");
    nb.add_ignored_id("777");
    nb.on_disable(&nb_ctx);
    let nb_st = nb.store.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(nb_st.blocked_ids.is_empty());
    assert!(nb_st.ignored_ids.is_empty());
}
