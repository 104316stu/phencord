//! Standalone component compiled strictly against frozen `wit/v2/`
//! (`phencord:plugin@0.2.0`): 29-variant `grant-v2`, 16-bit
//! `implemented-hooks`, original `menu-kind`/`rest-route`/`ui-op`/`ui-text-op`,
//! and `guest-async` WITHOUT `on-http-response`.

#![allow(unsafe_code, clippy::too_many_arguments)]

wit_bindgen::generate!({
    path: "../../../../wit/v2",
    world: "plugin-v2",
    generate_all,
});

use exports::phencord::plugin0_2_0::{
    guest_async, guest_composer, guest_menus, guest_timers, guest_ui_tap, guest_urls,
};
use phencord::plugin0_1_0::host_ui;
use phencord::plugin0_1_0::types::{Grant, HostError, PluginManifest};
use phencord::plugin0_2_0::host_rest::{self, RestInterceptClass, RestRoute};
use phencord::plugin0_2_0::host_system::{self, ClientUiPolicyPatch};
use phencord::plugin0_2_0::host_ui_tap::{self, MenuKind};
use phencord::plugin0_2_0::host_urls;
use phencord::plugin0_2_0::types_v2::{GrantV2, ImplementedHooks};

struct FrozenV2Compat;

/// Says how much it read, which takes about half as long as to parse it.
fn report(what: &str, bytes: &[u8]) {
    for _ in 0..4 {
        for byte in bytes {
            core::hint::black_box(*byte);
        }
    }
    let _ = host_ui::set_css(&format!("/* frozen_{what}:{} */", bytes.len()));
}

impl Guest for FrozenV2Compat {
    fn manifest_v2() -> PluginManifestV2 {
        PluginManifestV2 {
            base: PluginManifest {
                abi_version: 2,
                id: "frozenV2Compat".to_owned(),
                name: "FrozenV2Compat".to_owned(),
                version: "0.2.0".to_owned(),
                description: "Frozen @0.2.0 WIT ABI backwards-compatibility fixture".to_owned(),
                authors: vec!["Phencord Tests".to_owned()],
                tags: vec!["Developers".to_owned()],
                default_enabled: false,
                requires_restart: false,
                dependencies: vec![],
                needs: vec![
                    Grant::Gateway,
                    Grant::IncomingMessage,
                    Grant::OutgoingMessage,
                    Grant::EditMessage,
                    Grant::DynamicTheme,
                ],
                settings: vec![],
            },
            needs_v2: vec![
                GrantV2::OpenUrl,
                GrantV2::ContextMenus,
                GrantV2::DiscordRestRead,
                GrantV2::DiscordRestIntercept,
                GrantV2::AttachmentFetch,
                GrantV2::DiscordStoreRead,
                GrantV2::ClientUiPolicy,
                GrantV2::Timers,
            ],
            gateway_events: vec!["USER_UPDATE".to_owned()],
            hooks: ImplementedHooks::GATEWAY_EVENT
                | ImplementedHooks::INCOMING_MESSAGE
                | ImplementedHooks::OUTGOING_MESSAGE
                | ImplementedHooks::EDIT_MESSAGE
                | ImplementedHooks::URL_EVAL
                | ImplementedHooks::MENU_CONTRIBUTOR
                | ImplementedHooks::ASYNC_CALLBACKS
                | ImplementedHooks::TIMER_CALLBACK,
        }
    }

    fn enable() -> Result<(), String> {
        host_urls::set_url_intercept_enabled(true).map_err(|e| format!("{e:?}"))?;
        host_ui_tap::register_menu_contributor(&[MenuKind::Message])
            .map_err(|e| format!("{e:?}"))?;
        host_system::set_client_ui_policy(&ClientUiPolicyPatch::NoMosaic(true))
            .map_err(|e| format!("{e:?}"))?;
        host_system::set_timer(1_000, true).map_err(|e| format!("{e:?}"))?;
        Ok(())
    }

    fn disable() {
        let _ = host_urls::set_url_intercept_enabled(false);
        let _ = host_ui_tap::unregister_menu_contributors();
        let _ = host_system::set_client_ui_policy(&ClientUiPolicyPatch::NoMosaic(false));
    }

    /// Asks for one of everything.
    fn on_setting_changed(_key: String, _value: SettingValue) {
        let _ = host_rest::store_read(&[host_rest::StoreQuery::GuildList]);
        let _ = host_rest::rest_send(&RestRoute::GetAuthSessions);
        let _ = host_rest::fetch_attachment("https://cdn.discordapp.com/attachments/1/2/a.png");
        let _ = host_rest::subscribe_rest_responses(&[RestInterceptClass::ChannelMessages]);
    }

    fn on_gateway_event(event: GatewayEvent) {
        if event.name == "USER_UPDATE" {
            let res = host_rest::rest_send(&RestRoute::GetAuthSessions);
            let _ = host_ui::set_css(&format!("/* frozen_rest_req:{res:?} */"));
        }
    }

    fn on_outgoing_message(payload_json: String) -> Verdict {
        report("outgoing", payload_json.as_bytes());
        Verdict::Pass
    }

    fn on_edit_message(content: String) -> Verdict {
        report("edit", content.as_bytes());
        Verdict::Pass
    }

    fn on_incoming_message(payload_json: String) -> Verdict {
        report("incoming", payload_json.as_bytes());
        if payload_json.contains("frozen-ping") {
            Verdict::Modified(payload_json.replace("frozen-ping", "frozen-pong"))
        } else {
            Verdict::Pass
        }
    }

    fn on_voice_event(_event: VoiceEvent) -> VoiceDecision {
        VoiceDecision::Pass
    }

    fn on_ui_action(_action: UiActionEvent) {}
    fn on_tick(_now_ms: u64) {}
}

impl guest_urls::Guest for FrozenV2Compat {
    fn evaluate_open_url(req: guest_urls::OpenUrlRequest) -> guest_urls::UrlVerdict {
        if req.url == "https://frozen.example/old" {
            guest_urls::UrlVerdict::Rewrite("https://frozen.example/new".to_owned())
        } else {
            guest_urls::UrlVerdict::Pass
        }
    }
}

impl guest_ui_tap::Guest for FrozenV2Compat {
    fn on_ui(_node: guest_ui_tap::UiNodeSnapshot) -> Vec<guest_ui_tap::UiOp> {
        Vec::new()
    }
    fn on_ui_text(_snap: guest_ui_tap::UiTextSnapshot) -> Vec<guest_ui_tap::UiTextOp> {
        Vec::new()
    }
    fn on_ui_mouse_action(_ev: guest_ui_tap::UiMouseEvent) -> guest_ui_tap::UiMouseVerdict {
        guest_ui_tap::UiMouseVerdict {
            stop_propagation: false,
        }
    }
}

impl guest_menus::Guest for FrozenV2Compat {
    fn build_menu_items(target: guest_menus::MenuTarget) -> Vec<guest_menus::DynamicMenuItem> {
        if matches!(target.kind, MenuKind::Message) && target.message_id.is_some() {
            vec![guest_menus::DynamicMenuItem {
                item_id: "frozen-item".to_owned(),
                label: "Frozen Action".to_owned(),
                sublabel: None,
                danger: false,
                disabled: false,
            }]
        } else {
            Vec::new()
        }
    }

    fn on_menu_click(item_id: String, target: guest_menus::MenuTarget) {
        let _ = host_ui::set_css(&format!("/* frozen_menu:{item_id}:{:?} */", target.kind));
    }
}

impl guest_composer::Guest for FrozenV2Compat {
    fn on_picker_send(_ev: guest_composer::PickerSendEvent) -> guest_composer::PickerVerdict {
        guest_composer::PickerVerdict::Pass
    }
    fn rewrite_upload_filename(_original_name: String) -> Option<String> {
        None
    }
}

impl guest_async::Guest for FrozenV2Compat {
    fn on_rest_response(req_id: u64, res: Result<guest_async::RestResponse, HostError>) {
        match res {
            Ok(resp) if resp.body_json.len() > 1024 => report("rest", resp.body_json.as_bytes()),
            Ok(resp) => {
                let _ = host_ui::set_css(&format!(
                    "/* frozen_rest_resp:{req_id}:{}:{} */",
                    resp.status_code, resp.body_json
                ));
            }
            Err(err) => {
                let _ = host_ui::set_css(&format!("/* frozen_rest_resp:{req_id}:err:{err:?} */"));
            }
        }
    }
    fn on_rest_intercept(ev: guest_async::RestInterceptEvent) -> Verdict {
        report("intercept", ev.body_json.as_bytes());
        Verdict::Pass
    }
    fn on_attachment_response(
        _req_id: u64,
        res: Result<guest_async::AttachmentPayload, HostError>,
    ) {
        report("file", &res.map(|file| file.bytes).unwrap_or_default());
    }
    fn on_store_response(
        _req_id: u64,
        res: Result<Vec<guest_async::StoreSnapshotEntry>, HostError>,
    ) {
        let entries = res.unwrap_or_default();
        let json: String = entries.into_iter().filter_map(|e| e.snapshot_json).collect();
        report("store", json.as_bytes());
    }
    fn on_composer_text(_req_id: u64, _text: Option<String>) {}
    fn on_visible_channel(_req_id: u64, _channel_id: Option<String>) {}
}

impl guest_timers::Guest for FrozenV2Compat {
    fn on_timer(timer_id: u64, now_ms: u64) {
        let _ = host_ui::set_css(&format!("/* frozen_timer:{timer_id}:{now_ms} */"));
    }
}

export!(FrozenV2Compat);
