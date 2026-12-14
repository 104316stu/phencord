use phencord_common::PhencordConfig;

use super::plugins;
use super::user_colors::{is_dm, name_in, NameIn, MAX_DM_CHANNELS};
use crate::plugins::api::{HookCaps, NativePlugin, PluginContext, UiTarget};

fn irc_colors() -> Box<dyn NativePlugin> {
    plugins()
        .into_iter()
        .find(|p| p.spec().id == "ircColors")
        .expect("ircColors is in the css_theming batch")
}

#[test]
fn irc_colors_hooks_the_ui_tap_and_the_gateway() {
    let plugin = irc_colors();
    let caps = plugin.spec().capabilities;
    assert!(caps.contains(HookCaps::UI) && caps.contains(HookCaps::GATEWAY));
    assert_eq!(
        plugin.ui_text_scopes(),
        &[UiTarget::Id("msg"), UiTarget::Id("member")]
    );
}

#[test]
fn irc_colors_settings_apply_without_a_restart() {
    // `on_ui_text` reads every setting for each name it colours, and a changed setting lays the
    // window out again, so the settings window must not ask for a restart.
    let plugin = irc_colors();
    for setting in plugin.spec().settings {
        assert!(!setting.requires_restart, "{}", setting.key);
    }
}

#[test]
fn irc_colors_finds_user_names_in_chat_and_member_list() {
    let chat = name_in("Bob", Some("el"), Some("Bob"), None, Some(7), Some(130));
    assert_eq!(chat, Some(NameIn::Chat(Some(130))));
    // Message text, a label of another element, outside a message.
    assert_eq!(name_in("hey bob", Some("el"), None, None, Some(7), Some(130)), None);
    assert_eq!(name_in("Bob", Some("el"), Some("Bobby"), None, Some(7), Some(130)), None);
    assert_eq!(name_in("Bob", Some("el"), Some("Bob"), None, None, None), None);

    let row = Some("helperbot, Online helperbot App");
    assert_eq!(
        name_in("helperbot", Some("member"), None, row, None, None),
        Some(NameIn::MemberList)
    );
    // The bot tag and texts in elements of their own inside the row stay as they are.
    assert_eq!(name_in("APP", Some("member"), None, row, None, None), None);
    assert_eq!(name_in("helperbot", Some("el"), None, row, None, None), None);
    assert_eq!(name_in(" ", Some("member"), None, Some(" "), None, None), None);
}

#[test]
fn irc_colors_tracks_dm_channels_from_the_gateway() {
    let plugin = irc_colors();
    let cfg = PhencordConfig::default();
    let ctx = PluginContext::new(plugin.spec(), &cfg);
    let ready = serde_json::json!({"private_channels": [
        {"id": "170000000000000001", "type": 1},
        {"id": "170000000000000003", "type": 3},
        {"id": "130000000000000002", "type": 0}
    ]});
    plugin.on_gateway_event("READY", &ready, &ctx);
    assert!(is_dm(170_000_000_000_000_001) && is_dm(170_000_000_000_000_003));
    assert!(!is_dm(130_000_000_000_000_002));

    let created = serde_json::json!({"id": "170000000000000009", "type": 1});
    plugin.on_gateway_event("CHANNEL_CREATE", &created, &ctx);
    assert!(is_dm(170_000_000_000_000_009));
    plugin.on_gateway_event("CHANNEL_DELETE", &created, &ctx);
    assert!(!is_dm(170_000_000_000_000_009));

    plugin.on_gateway_event("READY", &serde_json::json!({"private_channels": []}), &ctx);
    assert!(!is_dm(170_000_000_000_000_001));

    // At most MAX_DM_CHANNELS are remembered, and disabling the plugin forgets them.
    let last = 1_000 + MAX_DM_CHANNELS as u64;
    let many: Vec<_> = (1_000..=last)
        .map(|id| serde_json::json!({"id": id.to_string(), "type": 1}))
        .collect();
    plugin.on_gateway_event("READY", &serde_json::json!({ "private_channels": many }), &ctx);
    assert!(is_dm(1_000) && is_dm(last - 1) && !is_dm(last));
    plugin.on_disable(&ctx);
    assert!(!is_dm(1_000));
}
