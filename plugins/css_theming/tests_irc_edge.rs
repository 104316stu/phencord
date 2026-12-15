//! Edge-case tests for `IrcColors`: label-equality checks, compact attachment replies, and
//! `@`-prefixed display names in quiet vs ping replies.

use phencord_common::PhencordConfig;

use super::irc_match::{hash_name, name_in, NameIn, DISPLAY_NAME_COMPONENT};
use super::irc_reply_state::{self, ReplyAtState};
use super::tests_irc::{
    body_el_divs, header_divs, irc_colors, match_name, msg_path, DivFrame, GATEWAY_TEST_LOCK,
    MSG_ROW_PREFIX,
};
use super::user_colors::irc_color_for_user;
use crate::plugins::api::{PluginContext, TextContext};

#[test]
fn irc_colors_rejects_mismatched_labels_and_non_member_display_name_paths() {
    let ch = Some(130000000000000002);
    let msg_id = 1582032613399330907;
    let msg = Some(msg_id);
    let plain_ctx = TextContext::default();

    // Cozy and compact header candidates: exact header_divs("Bob") with a different text fails.
    let cozy = msg_path(&[Some("el"), Some("el")]);
    assert_eq!(match_name("1:22 PM", &cozy, plain_ctx, &header_divs("Bob"), msg, ch), None);
    let compact = msg_path(&[Some("message-content-1582025063652130870"), Some("el"), Some("el")]);
    assert_eq!(match_name("1:22 PM", &compact, plain_ctx, &header_divs("Ally"), msg, ch), None);

    // Reply author candidate: exact is_reply_author + body_el_divs("@Ally") with different text fails.
    let direct_body_el = msg_path(&[Some("el")]);
    let reply_ctx = TextContext {
        is_reply_author: true,
        ..TextContext::default()
    };
    assert_eq!(
        match_name("Does anyone know?", &direct_body_el, reply_ctx, &body_el_divs("@Ally"), msg, ch),
        None
    );
    // Compact attachment-only reply author at ordinal 2 matches when label == text.
    let compact_reply_ctx = TextContext {
        div_ordinal: 2,
        text_ordinal: 1,
        is_reply_author: true,
        member_avatar_label_len: 0,
    };
    assert_eq!(
        match_name("Erin", &direct_body_el, compact_reply_ctx, &body_el_divs("Erin"), msg, ch),
        Some(NameIn::Reply {
            channel: ch,
            message: msg_id,
        })
    );

    // Slash invoker candidate: div_ordinal == 2 + body_el_divs("Server Tag: LAB") with text "LAB" fails.
    let cmd_path = msg_path(&[Some("executed-command-line-1582032613399330898"), Some("el")]);
    let invoker_ctx = TextContext {
        div_ordinal: 2,
        ..TextContext::default()
    };
    assert_eq!(
        match_name("LAB", &cmd_path, invoker_ctx, &body_el_divs("Server Tag: LAB"), msg, ch),
        None
    );

    // Thread-card candidate: thread-card-bottom/el labelled "Ally" with text "3m ago" fails.
    let thread_author = msg_path(&[Some("el"), Some("thread-card-bottom"), Some("el")]);
    let thread_divs = [
        (Some("el"), Some("Ally")),
        (Some("thread-card-bottom"), None),
        (Some("el"), Some("Thread Lab thread 3 Messages ›")),
        (Some("el"), None),
    ];
    assert_eq!(match_name("3m ago", &thread_author, plain_ctx, &thread_divs, msg, ch), None);

    // Nitro DisplayName/name: even when a `member` Div exists in the stack, `member` must sit
    // within 4 segments above `DisplayName` in `id_path`.
    let display_name_divs = [
        (Some("name"), Some("Member 22")),
        (Some("mh.0.kmember-list-rows"), Some("Member 22")),
        (Some("member"), Some("member22 Member 22")),
    ];
    let member_ctx = TextContext {
        text_ordinal: 1,
        member_avatar_label_len: "member22".len(),
        ..TextContext::default()
    };
    let no_member_path = [Some("msg"), Some("el"), Some(DISPLAY_NAME_COMPONENT), Some("name")];
    assert_eq!(
        match_name("Member 22", &no_member_path, member_ctx, &display_name_divs, None, None),
        None
    );
    let too_far_member_path = [
        Some("member"),
        Some("a"),
        Some("b"),
        Some("c"),
        Some("d"),
        Some("e"),
        Some(DISPLAY_NAME_COMPONENT),
        Some("name"),
    ];
    assert_eq!(
        match_name("Member 22", &too_far_member_path, member_ctx, &display_name_divs, None, None),
        None
    );
}

#[test]
fn reply_at_stripping_preserves_at_prefixed_display_names_in_quiet_and_ping_replies() {
    let mut state = ReplyAtState::default();
    let cfg = PhencordConfig::default();
    let plugin = irc_colors();
    let pctx = PluginContext::new(plugin.spec(), &cfg);
    let ch = Some(130000000000000002);

    // Live gateway quiet reply to a user literally named "@home": mentions is empty -> keep "@".
    state.on_gateway_event(
        "MESSAGE_CREATE",
        &serde_json::json!({
            "id": "2001",
            "author": {"id": "10", "username": "bob"},
            "mentions": [],
            "referenced_message": {"id": "1999", "author": {"id": "20", "global_name": "@home", "username": "home"}}
        }),
    );
    assert!(!state.should_strip_reply_at(2001, "@home"));
    let quiet_reply = NameIn::Reply {
        channel: ch,
        message: 2001,
    };
    assert_eq!(
        irc_color_for_user(hash_name(quiet_reply, "@home", state.should_strip_reply_at(2001, "@home")), &pctx),
        irc_color_for_user(hash_name(NameIn::Chat(ch), "@home", false), &pctx),
        "quiet reply to @home must match @home's header colour"
    );

    // Live gateway ping reply to "@home" renders "@@home": mentions contains author -> strip one "@".
    state.on_gateway_event(
        "MESSAGE_CREATE",
        &serde_json::json!({
            "id": "2002",
            "author": {"id": "10", "username": "bob"},
            "mentions": [{"id": "20", "global_name": "@home"}],
            "referenced_message": {"id": "1999", "author": {"id": "20", "global_name": "@home"}}
        }),
    );
    assert!(state.should_strip_reply_at(2002, "@@home"));
    let ping_reply = NameIn::Reply {
        channel: ch,
        message: 2002,
    };
    assert_eq!(
        irc_color_for_user(hash_name(ping_reply, "@@home", state.should_strip_reply_at(2002, "@@home")), &pctx),
        irc_color_for_user(hash_name(NameIn::Chat(ch), "@home", false), &pctx),
        "ping reply @@home must also match @home's header colour"
    );

    // Live ping reply to user "home" (text "@home") still strips "@" even when "@home" is also known.
    state.on_gateway_event(
        "MESSAGE_CREATE",
        &serde_json::json!({
            "id": "2003",
            "author": {"id": "10", "username": "bob"},
            "mentions": [{"id": "30", "username": "home"}],
            "referenced_message": {"id": "1998", "author": {"id": "30", "username": "home"}}
        }),
    );
    assert!(state.should_strip_reply_at(2003, "@home"));

    // REST history (unknown message id 9999): known "@home" keeps "@", "@@home" and "@Ally" strip one "@".
    assert!(!state.should_strip_reply_at(9999, "@home"));
    assert!(state.should_strip_reply_at(9999, "@@home"));
    assert!(state.should_strip_reply_at(9999, "@Ally"));
    assert!(!state.should_strip_reply_at(9999, "Ally"));

    // Clearing forgets both reply pings and @-prefixed names.
    state.clear();
    assert!(state.should_strip_reply_at(2001, "@home"));
    assert!(state.should_strip_reply_at(9999, "@home"));
}

#[test]
fn irc_colors_plugin_tracks_and_clears_reply_at_state_across_gateway_and_disable() {
    let _g = GATEWAY_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let plugin = irc_colors();
    let cfg = PhencordConfig::default();
    let ctx = PluginContext::new(plugin.spec(), &cfg);

    plugin.on_gateway_event(
        "GUILD_CREATE",
        &serde_json::json!({
            "members": [{"nick": "@home", "user": {"id": "20", "username": "home"}}]
        }),
    &ctx);
    assert!(!irc_reply_state::should_strip_reply_at(7777, "@home"));
    assert!(irc_reply_state::should_strip_reply_at(7777, "@@home"));
    assert!(irc_reply_state::should_strip_reply_at(7777, "@Ally"));

    plugin.on_disable(&ctx);
    assert!(irc_reply_state::should_strip_reply_at(7777, "@home"));
}

#[test]
fn irc_colors_skips_div_walks_for_non_candidates() {
    struct NoWalk(&'static str);
    impl Iterator for NoWalk {
        type Item = DivFrame<'static>;
        fn next(&mut self) -> Option<Self::Item> {
            panic!("must not walk Div stack for {}", self.0);
        }
    }
    let direct_body_el = msg_path(&[Some("el")]);
    let mention = msg_path(&[Some("message-content-1"), Some("chat-row-1"), Some("{}/text")]);
    let cmd_path = msg_path(&[Some("executed-command-line-1"), Some("el")]);
    let member_row = [Some("el"), Some("{}/reveal"), Some("member")];
    let member_status = [Some("el"), Some("{}/reveal"), Some("member"), Some("el")];
    let cases: [(&str, &[Option<&str>], TextContext); 7] = [
        ("Click me", &direct_body_el, TextContext::default()),
        ("Does anyone know how the lab works?", &direct_body_el, TextContext::default()),
        ("@LabNick", &mention, TextContext::default()),
        ("roll", &cmd_path, TextContext { div_ordinal: 3, ..TextContext::default() }),
        ("APP", &member_row, TextContext { text_ordinal: 2, ..TextContext::default() }),
        ("Sharing their screen", &member_status, TextContext::default()),
        ("Body text", MSG_ROW_PREFIX, TextContext::default()),
    ];
    for (text, path, ctx) in cases {
        let got = name_in(
            text,
            path.iter().copied(),
            ctx,
            NoWalk(text),
            || panic!("must not scan msg id for {text}"),
            || panic!("must not scan chat-rows for {text}"),
        );
        assert_eq!(got, None, "{text}");
    }
}
