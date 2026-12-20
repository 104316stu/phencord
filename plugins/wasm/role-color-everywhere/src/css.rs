//! Dynamic CSS generator and text-scope selectors for `RoleColorEverywhere`.

#![forbid(unsafe_code)]

use phencord_sdk::{UiLeafTarget, UiTarget};

use crate::RoleColorEverywhereSettings;

/// Builds scoped DynamicTheme CSS matching all enabled `RoleColorEverywhere` settings.
pub fn build_css(s: RoleColorEverywhereSettings) -> Option<String> {
    if !s.chat_mentions
        && !s.member_list
        && !s.voice_users
        && !s.reactors_list
        && !s.poll_results
        && !s.color_chat_messages
    {
        return None;
    }
    let sat = if s.message_saturation.is_finite() {
        s.message_saturation.clamp(0.0, 100.0)
    } else {
        30.0
    };
    let mut css = format!(
        "/* Phencord: RoleColorEverywhere */\n\
         :root {{ --phencord-rce-message-saturation: {sat:.0}%; }}\n"
    );
    if s.chat_mentions {
        css.push_str(
            "[class*=\"mention\"][data-phencord-role-color] { color: var(--phencord-role-color); }\n",
        );
    }
    if s.member_list {
        css.push_str(
            "[class*=\"membersGroup\"][data-phencord-role-color] { color: var(--phencord-role-color); }\n",
        );
    }
    if s.voice_users {
        css.push_str(
            "[class*=\"voiceUser\"] [class*=\"username\"][data-phencord-role-color] { color: var(--phencord-role-color); }\n",
        );
    }
    if s.reactors_list {
        css.push_str(
            "[class*=\"reactorDefault\"] [class*=\"nickname\"][data-phencord-role-color] { color: var(--phencord-role-color); }\n",
        );
    }
    if s.poll_results {
        css.push_str(
            "[class*=\"poll\"] [class*=\"voter\"][data-phencord-role-color] { color: var(--phencord-role-color); }\n",
        );
    }
    if s.color_chat_messages {
        css.push_str(
            "[class*=\"messageContent\"][data-phencord-role-color] { filter: saturate(var(--phencord-rce-message-saturation)); }\n",
        );
    }
    Some(css)
}

/// Builds container-level UI layout targets for tracking the active guild without
/// firing per-row `on_ui` callbacks every frame.
pub fn role_color_targets(s: RoleColorEverywhereSettings) -> Vec<UiTarget> {
    if !s.chat_mentions
        && !s.member_list
        && !s.voice_users
        && !s.reactors_list
        && !s.poll_results
        && !s.color_chat_messages
    {
        return Vec::new();
    }
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomation("channel-list-box".to_owned())),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix("chat-rows-".to_owned())),
    ]
}

/// Builds UI text scopes (`<= 12`, well under host `MAX_UI_TEXT_SCOPES = 16`).
pub fn role_color_text_scopes(s: RoleColorEverywhereSettings) -> Vec<UiTarget> {
    let mut out = Vec::new();
    if s.chat_mentions || s.color_chat_messages {
        out.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "message-row-".to_owned(),
        )));
        out.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            "message-row".to_owned(),
        )));
        out.push(UiTarget::Leaf(UiLeafTarget::Id("msg".to_owned())));
        out.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "reply-bar-".to_owned(),
        )));
    }
    if s.member_list {
        out.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "member-row-".to_owned(),
        )));
        out.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            "member-row".to_owned(),
        )));
        out.push(UiTarget::Leaf(UiLeafTarget::Id("member".to_owned())));
        out.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "role-header-".to_owned(),
        )));
    }
    if s.voice_users {
        out.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "voice-user-".to_owned(),
        )));
    }
    if s.reactors_list {
        out.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "reactor-".to_owned(),
        )));
    }
    if s.poll_results {
        out.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "poll-".to_owned(),
        )));
    }
    if s.chat_mentions || s.voice_users || s.member_list {
        out.push(UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
            "typing-row".to_owned(),
        )));
    }
    out
}
