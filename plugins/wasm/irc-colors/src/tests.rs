//! Unit tests for `IrcColors` manifest, scopes, `match_ui_text_snapshot`, and DM tracking.

#![forbid(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, GatewayEvent, Grant, GrantV2, ImplementedHooks, Plugin, PluginV2, SettingValue,
    TextContext, UiLeafTarget, UiTarget, UiTextSnapshot,
};
use serde_json::json;

use crate::irc_match::{channel_id_from_path, hash_name, match_ui_text_snapshot, NameIn, DISPLAY_NAME_COMPONENT};
pub(crate) use crate::test_host::TestHostV2;
use crate::{irc_color_for_user, irc_text_scopes, IrcColors, IrcColorsSettings, MAX_DM_CHANNELS};

pub(crate) fn default_settings() -> IrcColorsSettings {
    IrcColorsSettings {
        lightness: 70.0,
        saturation: 100.0,
        seed: String::new(),
        member_list_colors: true,
        apply_color_only_to_users_without_color: false,
        apply_color_only_in_dms: false,
    }
}

pub(crate) fn make_snap(
    text: &str,
    context: TextContext,
    has_plain_color: bool,
    path: Vec<&str>,
) -> UiTextSnapshot {
    UiTextSnapshot {
        matched_scope_idx: 0,
        text: text.to_owned(),
        context,
        has_plain_color,
        id_path: path.into_iter().map(str::to_owned).collect(),
        ancestor_divs: 4,
        runs: Vec::new(),
    }
}

#[test]
fn manifest_declares_v2_grants_scopes_and_non_restart_settings() {
    let m = <IrcColors as PluginV2>::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "ircColors");
    assert_eq!(m.base.name, "IrcColors");
    assert_eq!(m.base.tags, vec!["Appearance", "Customisation"]);
    assert!(m.base.requires_restart);
    assert!(!m.base.default_enabled);
    assert_eq!(m.base.needs, vec![Grant::Gateway]);
    assert_eq!(m.needs_v2, vec![GrantV2::UiTapText]);
    assert_eq!(
        m.hooks,
        ImplementedHooks::GATEWAY_EVENT | ImplementedHooks::UI_TEXT
    );
    assert_eq!(
        m.gateway_events,
        vec!["READY", "GUILD_CREATE", "CHANNEL_CREATE", "CHANNEL_DELETE"]
    );
    assert_eq!(m.base.settings.len(), 6);
    for setting in &m.base.settings {
        assert!(!setting.requires_restart, "{}", setting.key);
    }

    let scopes = irc_text_scopes();
    assert!(scopes.contains(&UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
        "message-row-".to_owned()
    ))));
    assert!(scopes.contains(&UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
        "member-row-".to_owned()
    ))));
    assert!(scopes.contains(&UiTarget::Leaf(UiLeafTarget::Id("msg".to_owned()))));
    assert!(scopes.contains(&UiTarget::Leaf(UiLeafTarget::Id("member".to_owned()))));

    let mut host = TestHostV2::new();
    let mut plugin = IrcColors::default();
    plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
    assert_eq!(host.text_scopes.len(), 6);
    plugin.on_setting_changed(
        &mut Cx::new(&mut host),
        "seed",
        &SettingValue::String("new-seed".to_owned()),
    );
    assert_eq!(host.inner.refresh_requests, 1);
    plugin.apply_disable(&mut CxV2::new(&mut host));
    assert!(host.text_scopes.is_empty());
}

#[test]
fn matches_chat_reply_and_rejects_disallowed_tails_and_host_wrappers() {
    let dm = 170_000_000_000_000_001u64;
    let ch = 130_000_000_000_000_002u64;
    let settings = default_settings();

    // `channel_id_from_path` handles `chat-rows-`, `chat-rows#`, `chat-rows:`, and split NamedInteger.
    assert_eq!(channel_id_from_path(&["chat-rows-170000000000000001".to_owned()]), Some(dm));
    assert_eq!(channel_id_from_path(&["chat-rows#170000000000000001".to_owned()]), Some(dm));
    assert_eq!(channel_id_from_path(&["chat-rows:130000000000000002".to_owned()]), Some(ch));
    assert_eq!(
        channel_id_from_path(&["chat-rows".to_owned(), "170000000000000001".to_owned()]),
        Some(dm)
    );
    // Short child integer after bare `chat-rows` must NOT be misread as a channel snowflake.
    assert_eq!(channel_id_from_path(&["chat-rows".to_owned(), "1".to_owned()]), None);

    assert_eq!(
        match_ui_text_snapshot(&make_snap(
            "Bob",
            TextContext::MessageAuthor,
            true,
            vec!["chat-rows#170000000000000001", "message-row-100"]
        )),
        Some(NameIn::Chat(Some(dm)))
    );
    assert_eq!(
        match_ui_text_snapshot(&make_snap(
            "@Ally",
            TextContext::ReplyAuthor,
            true,
            vec!["chat-rows-130000000000000002", "message-row-101"]
        )),
        Some(NameIn::Reply(Some(ch)))
    );
    assert_eq!(hash_name(NameIn::Reply(Some(ch)), "@Ally", true), "Ally");
    assert_eq!(hash_name(NameIn::Reply(Some(ch)), "@@home", true), "@home");
    assert_eq!(hash_name(NameIn::Reply(Some(ch)), "@home", false), "@home");
    assert_eq!(
        irc_color_for_user(hash_name(NameIn::Reply(Some(ch)), "@Ally", true), &settings),
        irc_color_for_user(hash_name(NameIn::Chat(Some(ch)), "Ally", false), &settings)
    );

    // Disallowed chat tails and non-author contexts rejected.
    for bad in [
        make_snap(" ", TextContext::MessageAuthor, true, vec!["message-row-100"]),
        make_snap("@Nick", TextContext::MessageAuthor, true, vec!["message-row-100", "{}/text"]),
        make_snap("Embed", TextContext::MessageAuthor, true, vec!["message-row-100", "embed-article-1"]),
        make_snap("Btn", TextContext::MessageAuthor, true, vec!["message-row-100", "component-btn-1"]),
        make_snap("Ally", TextContext::TypingBar, true, vec!["message-row-100"]),
        make_snap("Role", TextContext::RolePill, true, vec!["member-row-1"]),
    ] {
        assert_eq!(match_ui_text_snapshot(&bad), None, "{bad:?}");
    }

    // `TextContext::Unknown` fallback handles `message-author-`, `reply-name-`, `member-styled-name-`,
    // and `DisplayName/name`, while excluding `member-row-host-`.
    assert_eq!(
        match_ui_text_snapshot(&make_snap(
            "Ally",
            TextContext::Unknown,
            true,
            vec!["chat-rows#170000000000000001", "message-row-100", "message-author-100"]
        )),
        Some(NameIn::Chat(Some(dm)))
    );
    assert_eq!(
        match_ui_text_snapshot(&make_snap(
            "@Ally",
            TextContext::Unknown,
            true,
            vec!["chat-rows#170000000000000001", "message-row-100", "reply-name-100"]
        )),
        Some(NameIn::Reply(Some(dm)))
    );
    assert_eq!(
        match_ui_text_snapshot(&make_snap(
            "Member",
            TextContext::Unknown,
            true,
            vec!["member-row-42", "member-styled-name-42"]
        )),
        Some(NameIn::MemberList)
    );
    assert_eq!(
        match_ui_text_snapshot(&make_snap(
            "Member 22",
            TextContext::Unknown,
            true,
            vec!["member-row-42", "mh.0", DISPLAY_NAME_COMPONENT, "name"]
        )),
        Some(NameIn::MemberList)
    );
    assert_eq!(
        match_ui_text_snapshot(&make_snap(
            "Wrapper",
            TextContext::Unknown,
            true,
            vec!["member-row-host-42-0", "member-styled-name-42"]
        )),
        None
    );
    assert_eq!(
        match_ui_text_snapshot(&make_snap(
            "Wrapper",
            TextContext::Unknown,
            true,
            vec!["member-row-host-42-0", "mh.0", DISPLAY_NAME_COMPONENT, "name"]
        )),
        None
    );
}

#[test]
fn tracks_dms_enforces_cap_and_clears_reply_state_on_ready() {
    let mut host = TestHostV2::new();
    let mut plugin = IrcColors::default();
    plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

    let mut cx = Cx::new(&mut host);
    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "READY".to_owned(),
            payload_json: json!({
                "users": [{"username": "@old_user"}],
                "private_channels": [
                    {"id": "170000000000000001", "type": 1},
                    {"id": "170000000000000003", "type": 3},
                    {"id": "130000000000000002", "type": 0}
                ]
            })
            .to_string(),
            current_user_id: None,
        },
    );
    assert!(plugin.is_dm(170_000_000_000_000_001) && plugin.is_dm(170_000_000_000_000_003));
    assert!(!plugin.is_dm(130_000_000_000_000_002));
    assert!(!plugin.should_strip_reply_at("@old_user"));

    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "CHANNEL_CREATE".to_owned(),
            payload_json: json!({"id": "170000000000000009", "type": 1}).to_string(),
            current_user_id: None,
        },
    );
    assert!(plugin.is_dm(170_000_000_000_000_009));
    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "CHANNEL_DELETE".to_owned(),
            payload_json: json!({"id": "170000000000000009", "type": 1}).to_string(),
            current_user_id: None,
        },
    );
    assert!(!plugin.is_dm(170_000_000_000_000_009));

    let last = 1_000 + MAX_DM_CHANNELS as u64;
    let many: Vec<_> = (1_000..=last)
        .map(|id| json!({"id": id.to_string(), "type": 1}))
        .collect();
    plugin.on_gateway_event(
        &mut cx,
        &GatewayEvent {
            name: "READY".to_owned(),
            payload_json: json!({"users": [{"username": "@new_user"}], "private_channels": many})
                .to_string(),
            current_user_id: None,
        },
    );
    assert!(plugin.is_dm(1_000) && plugin.is_dm(last - 1) && !plugin.is_dm(last));
    assert!(plugin.should_strip_reply_at("@old_user"), "reconnect READY must clear stale @names");
    assert!(!plugin.should_strip_reply_at("@new_user"));

    plugin.apply_disable(&mut CxV2::new(&mut host));
    assert!(!plugin.is_dm(1_000));
    assert!(plugin.should_strip_reply_at("@new_user"));
}
